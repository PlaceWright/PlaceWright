//! The runtime's steps and frames, and the resumption points in them.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::scheduler::{open_step, run_resumption_point, Deferred, Due, DueKind};
use placewright_core::scheduler::{StepHost, StepReport};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::interface::input;
use crate::runtime::simulating::{self, Phase};
use crate::runtime::task::Task;
use crate::runtime::{actors, collecting, parallel, signal, OutputLevel, Runtime, Shared};

/// A step that [`Runtime::open_step`] began and [`Runtime::close_step`] ends.
#[must_use = "a step that is begun must be ended"]
pub struct OpenStep {
    report: StepReport,
    /// Its length in seconds, and how many parts of it are still to be simulated.
    seconds: f64,
    parts: u32,
    left: u32,
    /// How the animations posed the joints, for each part to begin from.
    poses: Vec<(InstanceId, CFrame)>,
}

impl Runtime {
    /// Runs a resumption point: the deferred threads and the signals queued so far.
    /// A host calls it after it has changed the tree itself, as a client does when
    /// it has applied what its server sent.
    pub fn deliver(&self) {
        self.resumption_point();
    }

    /// Runs the signals queued so far where `Workspace.SignalBehavior` has events heard
    /// at once, and nothing elsewhere. A host that makes several changes to the tree
    /// calls it after each, holding no borrow of the tree.
    pub fn deliver_if_immediate(&self) {
        super::signal::flush_if_immediate(&self.shared);
    }

    /// Makes a change to the tree that takes an instance from its parent. Where events are
    /// heard at once, scripts hear first what `foretell` tells of it, with everything still
    /// as it was: see [`DataModel::foretell_move`] and [`DataModel::foretell_destroy`]. The
    /// host holds no borrow of the tree.
    pub fn change_foretold<T>(
        &self,
        foretell: impl FnOnce(&mut DataModel),
        change: impl FnOnce() -> T,
    ) -> T {
        super::signal::change_foretold(&self.shared, foretell, change)
    }

    /// Runs deferred threads and deferred signals until none are left.
    pub(crate) fn resumption_point(&self) {
        let mut host = StepDriver::new(&self.shared);
        let mut report = StepReport::default();
        run_resumption_point(&self.shared.scheduler, &mut host, &mut report);
        self.report_limit(&report);
    }

    fn report_limit(&self, report: &StepReport) {
        // Signals dropped at the limit were reported one by one as they were
        // dropped, and leave nothing queued.
        if let Some(limit) = report.limit_exceeded.filter(|limit| limit.remaining > 0) {
            self.shared.emit(
                OutputLevel::Error,
                &format!(
                    "Maximum re-entrancy depth ({}) exceeded calling task.defer",
                    limit.limit
                ),
            );
        }
    }

    /// Runs one scheduler step: advances time by `dt` seconds, moves the tweens, resumes
    /// the threads that are due, runs deferred threads and signals, fires the per-step signals of
    /// `RunService`, and runs deferred threads and signals again.
    pub fn step(&self, dt: f64) -> StepReport {
        let mut step = self.open_step(dt, 1);
        self.simulate(&mut step);
        self.close_step(step)
    }

    /// Runs what a step of `dt` seconds has before the simulation, up to `PreSimulation`.
    /// The caller then runs [`simulate`](Self::simulate) `parts` times and ends with
    /// [`close_step`](Self::close_step), so that a frame which is owed several steps
    /// simulates each and has everything else once.
    pub fn open_step(&self, dt: f64, parts: u32) -> OpenStep {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        let shared = &self.shared;
        let given = shared.native.given();
        shared.native.take(&self.lua);
        if let Some(debugs) = shared
            .debugs
            .get()
            .filter(|_| shared.native.given() != given)
        {
            debugs.made(&self.lua);
        }
        collecting::catch_up(shared);
        self.shared.tweens.begin(dt);
        // What the stores answered resumes its threads in this step.
        crate::stores::poll(&self.shared, &self.lua);
        crate::services::poll(&self.shared, &self.lua);
        crate::market::step(&self.shared, &self.lua);
        crate::localization::step(&self.shared);
        crate::chat::step(&self.shared, &self.lua);
        crate::runtime::services::sweep(&self.shared);
        crate::world::paths::step(&self.shared);
        crate::world::terrain::step(&self.shared);
        crate::world::streaming::poll(&self.shared, &self.lua);
        crate::runtime::actors::sweep(&self.shared);
        let mut host = StepDriver::new(&self.shared);
        let report = open_step(&self.shared.scheduler, &mut host, dt, parts);
        host.animate(dt);
        let poses = if parts > 1 {
            crate::playback::animation::poses(&self.shared)
        } else {
            Vec::new()
        };
        OpenStep {
            report,
            seconds: dt,
            parts,
            left: parts,
            poses,
        }
    }

    /// Runs the next part of an open step: tells scripts that it is about to be simulated,
    /// which is when they set the forces it is simulated with, and simulates it. Once it
    /// has none left it does nothing.
    ///
    /// Each part gives scripts some time even where their [turn](Self::begin_turn) is over.
    /// Where that is too little, the parts that are left are let go, and the game runs
    /// slow: simulated with the forces of a moment long past, a car on springs that a script
    /// works out is thrown over.
    pub fn simulate(&self, step: &mut OpenStep) {
        if step.left == 0 {
            return;
        }
        if step.left < step.parts {
            if self.shared.turns.is_behind() {
                step.left = 0;
                return;
            }
            // A script that turns a joint from its pose does it once, not on top of what
            // it did for the part before.
            let mut model = self.shared.model.borrow_mut();
            for (joint, pose) in &step.poses {
                if model.place(*joint, "Transform") != Some(*pose) {
                    // Fails only for a joint that is gone.
                    let _ = model.place_quietly(*joint, "Transform", *pose);
                }
            }
        }
        step.left -= 1;
        let part = step.seconds / f64::from(step.parts);
        let now = self.shared.scheduler.borrow().time() - part * f64::from(step.left);
        let mut host = StepDriver::new(&self.shared);
        if step.parts > 1 {
            self.shared.lengthen_turn(PART_TURN);
        }
        host.before_simulation(now, part);
        let too_little = step.left > 0 && self.shared.time_is_up();
        host.run_simulation(now, part);
        if too_little {
            step.left = 0;
        }
        if step.left > 0 {
            host.tell("PostSimulation", &[Value::Number(part)]);
            // Where events are deferred, the forces for the next part are set here.
            run_resumption_point(&self.shared.scheduler, &mut host, &mut step.report);
        }
    }

    /// Runs what a step has after the simulation: the server's turn, `PostSimulation`,
    /// `Heartbeat` and the resumption point. Last, some of what was destroyed is let go.
    pub fn close_step(&self, mut step: OpenStep) -> StepReport {
        let mut host = StepDriver::new(&self.shared);
        host.after_simulation(step.seconds / f64::from(step.parts.max(1)), step.seconds);
        run_resumption_point(&self.shared.scheduler, &mut host, &mut step.report);
        self.report_limit(&step.report);
        collecting::step(&self.shared);
        step.report
    }

    /// Gives the runtime the host's simulation. Each step calls it with the tree and
    /// the step's length after `Stepped` has fired and before `PostSimulation`, which
    /// is where physics runs. It must not hold a borrow of the tree when it returns.
    pub fn set_simulation(&self, simulation: impl FnMut(&Rc<RefCell<DataModel>>, f64) + 'static) {
        *self.shared.simulation.borrow_mut() = Some(Box::new(simulation));
    }

    /// Runs the part of a frame that comes before it is drawn. `dt` is the seconds
    /// since the previous frame. In order:
    ///
    /// 1. Each event pushed since the last frame is delivered through
    ///    `UserInputService`, followed by a resumption point.
    /// 2. The functions bound with `BindToRenderStep` are called with `dt`, lowest
    ///    priority number first.
    /// 3. `PreRender(dt)` and then `RenderStepped(dt)` fire on `RunService`.
    /// 4. A resumption point.
    /// 5. The interface is laid out, what came under the pointer is told, and a last
    ///    resumption point follows.
    ///
    /// It does not advance time; [`step`](Self::step) does. The host calls it once a
    /// frame, before the steps of that frame, and draws with [`camera`](Self::camera)
    /// afterwards.
    pub fn render_step(&self, dt: f64) {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        self.shared.frames.set(self.shared.frames.get() + 1);
        self.shared.tweens.begin(dt);
        crate::interface::begin_frame(&self.shared, dt);
        for _ in 0..self.shared.input.begin_frame() {
            // An event is heard while what is held and where the pointer is are as it says,
            // so the others wait for the next frame if this one was too much for its turn.
            if self.is_behind() {
                break;
            }
            let Some(event) = self.shared.input.next() else {
                break;
            };
            input::deliver(&self.shared, event);
            self.resumption_point();
        }
        crate::interface::end_input(&self.shared, dt);
        self.resumption_point();
        crate::camera::advance(&self.shared, dt);
        input::run_render_bindings(&self.shared, &self.lua, dt);
        let run_service = self.shared.model.borrow().service("RunService");
        if let Some(run_service) = run_service {
            for name in ["PreRender", "RenderStepped"] {
                signal::fire(&self.shared, run_service, name, &[Value::Number(dt)]);
            }
        }
        self.resumption_point();
        crate::localization::follow_interface(&self.shared);
        crate::interface::gui::frame(&self.shared, dt);
        self.resumption_point();
        // What scripts did on hearing of it shows in this frame too.
        crate::interface::gui::refresh(&self.shared);
    }

    /// Simulated seconds since the runtime was made.
    pub fn time(&self) -> f64 {
        self.shared.scheduler.borrow().time()
    }

    /// How many steps have run.
    pub fn step_count(&self) -> u64 {
        self.shared.scheduler.borrow().step_count()
    }

    /// How many tasks wait for a deadline or for the next resumption point. A thread
    /// that waits only for a signal is not counted.
    pub fn scheduled_tasks(&self) -> usize {
        let scheduler = self.shared.scheduler.borrow();
        scheduler.waiting_len() + scheduler.deferred_len() + self.shared.parallel.waiting_len()
    }

    /// True when no task is scheduled, no signal is queued and no tween plays: further
    /// steps do nothing unless a per-step signal has a listener.
    pub fn is_idle(&self) -> bool {
        self.shared.scheduler.borrow().is_idle()
            && !self.shared.model.borrow().has_pending()
            && !self.shared.tweens.is_active()
            && self.shared.parallel.waiting_len() == 0
            && !self.shared.actors.has_mail()
    }
}

/// The least time scripts have before each part of a step of several, in seconds, where the
/// host gives them turns: enough for what works out forces, and half of what the part
/// stands for, so that a frame that is behind is not kept behind by it.
const PART_TURN: f64 = 0.008;

/// How many parallel phases one resumption point may have. It is well under the
/// scheduler's own limit of rounds, past which the events still queued would be dropped;
/// what is left waits for the next resumption point.
const PHASE_LIMIT: u32 = 16;

struct StepDriver<'a> {
    shared: &'a Rc<Shared>,
    /// The parallel phases this resumption point has had.
    phases: u32,
}

impl<'a> StepDriver<'a> {
    fn new(shared: &'a Rc<Shared>) -> Self {
        StepDriver { shared, phases: 0 }
    }

    /// What comes once the serial work is done: the messages sent to actors, and then a
    /// parallel phase. Returns whether anything ran.
    fn run_parallel(&mut self) -> bool {
        if self.phases >= PHASE_LIMIT || self.shared.scheduler.borrow().deferred_len() > 0 {
            return false;
        }
        let Some(lua) = self.shared.lua.try_upgrade() else {
            return false;
        };
        let ran = actors::deliver(self.shared, &lua) || parallel::run_phase(self.shared, &lua);
        self.phases += u32::from(ran);
        ran
    }

    /// Calls what scripts bound to this moment of a step.
    fn call_fixed(&self, phase: Phase, seconds: f64) {
        if let Some(lua) = self.shared.lua.try_upgrade() {
            simulating::step(self.shared, &lua, phase, seconds);
            signal::flush_if_immediate(self.shared);
        }
    }
}

impl StepDriver<'_> {
    /// Fires a signal of `RunService`. A tree with none has nobody to tell, but is still
    /// simulated.
    fn tell(&self, name: &str, args: &[Value]) {
        let run_service = self.shared.model.borrow().service("RunService");
        if let Some(run_service) = run_service {
            signal::fire(self.shared, run_service, name, args);
        }
    }

    /// What a step of `seconds` does once, before any of it is simulated.
    fn animate(&mut self, seconds: f64) {
        let given = self.shared.given_primary.take();
        placewright_core::model::forget_strays(&mut self.shared.model.borrow_mut(), given);
        let dt = Value::Number(seconds);
        // Animation comes before the simulation: the joints get their poses here and
        // the parts are placed once the simulation has moved their roots.
        self.tell("PreAnimation", std::slice::from_ref(&dt));
        self.call_fixed(Phase::Animation, seconds);
        crate::playback::animation::step(self.shared, seconds);
        crate::playback::sound::step(self.shared, seconds);
    }

    /// What comes before `seconds` are simulated, up to the time `now`.
    fn before_simulation(&mut self, now: f64, seconds: f64) {
        let dt = Value::Number(seconds);
        self.tell("PreSimulation", std::slice::from_ref(&dt));
        self.tell("Stepped", &[Value::Number(now), dt]);
        self.call_fixed(Phase::Simulation, seconds);
    }

    /// Simulates `seconds`, up to the time `now`.
    fn run_simulation(&mut self, now: f64, seconds: f64) {
        // Taken out while it runs, so it may not be replaced from inside.
        let simulation = self.shared.simulation.borrow_mut().take();
        if let Some(mut simulation) = simulation {
            self.shared
                .beside_the_turn(|| simulation(&self.shared.model, seconds));
            if let Some(lua) = self.shared.lua.try_upgrade() {
                crate::world::contacts::step(self.shared, &lua, now - seconds);
            }
            signal::flush_if_immediate(self.shared);
            self.shared
                .simulation
                .borrow_mut()
                .get_or_insert(simulation);
        }
        // Every part a joint holds follows the part it is held to.
        placewright_rig::assemble(&mut self.shared.model.borrow_mut());
    }

    /// What a step of `seconds` does once it has simulated them, the last `part` of them
    /// just now.
    fn after_simulation(&mut self, part: f64, seconds: f64) {
        // The server's turn: health, death and respawning.
        crate::characters::players::step(self.shared, seconds);
        signal::flush_if_immediate(self.shared);
        self.tell("PostSimulation", &[Value::Number(part)]);
        self.tell("Heartbeat", &[Value::Number(seconds)]);
    }
}

impl StepHost<Task> for StepDriver<'_> {
    fn time_advanced(&mut self) {
        crate::playback::tween::advance(self.shared);
    }

    fn resume_due(&mut self, due: Due<Task>) {
        debug_assert!(matches!(due.kind, DueKind::Wait | DueKind::Delay));
        self.shared.run_task(due.task, due.waited);
    }

    fn resume_deferred(&mut self, deferred: Deferred<Task>) {
        self.shared.run_task(deferred.task, 0.0);
    }

    fn flush_signals(&mut self) -> bool {
        // In turn: the threads that went back to serial, the events, and what is parallel.
        parallel::run_serial(self.shared) || signal::flush_round(self.shared) || self.run_parallel()
    }

    fn is_held(&mut self) -> bool {
        let held = self.shared.turns.is_behind();
        let phases = &self.shared.turns.phases;
        if held {
            phases.set(phases.get().max(self.phases));
        } else {
            self.phases = self.phases.max(phases.take());
        }
        held
    }

    fn drop_signals(&mut self) -> bool {
        signal::refuse_pending(self.shared)
    }

    fn fire_step_signals(&mut self, dt: f64) {
        let now = self.shared.scheduler.borrow().time();
        self.animate(dt);
        self.before_simulation(now, dt);
        self.run_simulation(now, dt);
        self.after_simulation(dt, dt);
    }
}
