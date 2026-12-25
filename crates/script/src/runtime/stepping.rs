//! The runtime's steps and frames, and the resumption points in them.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::scheduler::{run_resumption_point, run_step, Deferred, Due, DueKind};
use placewright_core::scheduler::{StepHost, StepReport};
use placewright_core::{DataModel, Value};

use crate::interface::input;
use crate::runtime::simulating::{self, Phase};
use crate::runtime::task::Task;
use crate::runtime::{signal, OutputLevel, Runtime, Shared};

impl Runtime {
    /// Runs a resumption point: the deferred threads and the signals queued so far.
    /// A host calls it after it has changed the tree itself, as a client does when
    /// it has applied what its server sent.
    pub fn deliver(&self) {
        self.resumption_point();
    }

    /// Runs deferred threads and deferred signals until none are left.
    pub(crate) fn resumption_point(&self) {
        let mut host = StepDriver {
            shared: &self.shared,
        };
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
        self.shared.tweens.begin(dt);
        // What the stores answered resumes its threads in this step.
        crate::stores::poll(&self.shared, &self.lua);
        crate::services::poll(&self.shared, &self.lua);
        crate::localization::step(&self.shared);
        crate::chat::step(&self.shared, &self.lua);
        crate::runtime::services::sweep(&self.shared);
        crate::world::paths::step(&self.shared);
        crate::world::terrain::step(&self.shared);
        crate::world::streaming::poll(&self.shared, &self.lua);
        let mut host = StepDriver {
            shared: &self.shared,
        };
        let report = run_step(&self.shared.scheduler, &mut host, dt);
        self.report_limit(&report);
        report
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
        for event in self.shared.input.begin_frame() {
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
        scheduler.waiting_len() + scheduler.deferred_len()
    }

    /// True when no task is scheduled, no signal is queued and no tween plays: further
    /// steps do nothing unless a per-step signal has a listener.
    pub fn is_idle(&self) -> bool {
        self.shared.scheduler.borrow().is_idle()
            && !self.shared.model.borrow().has_pending()
            && !self.shared.tweens.is_active()
    }
}

struct StepDriver<'a> {
    shared: &'a Rc<Shared>,
}

impl StepDriver<'_> {
    /// Calls what scripts bound to this moment of a step.
    fn call_fixed(&self, phase: Phase, seconds: f64) {
        if let Some(lua) = self.shared.lua.try_upgrade() {
            simulating::step(self.shared, &lua, phase, seconds);
            signal::flush_if_immediate(self.shared);
        }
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
        signal::flush_round(self.shared)
    }

    fn drop_signals(&mut self) -> bool {
        signal::refuse_pending(self.shared)
    }

    fn fire_step_signals(&mut self, dt: f64) {
        let run_service = self.shared.model.borrow().service("RunService");
        let now = self.shared.scheduler.borrow().time();
        let seconds = dt;
        let given = self.shared.given_primary.take();
        placewright_core::model::forget_strays(&mut self.shared.model.borrow_mut(), given);
        // Animation comes before the simulation: the joints get their poses here and
        // the parts are placed once the simulation has moved their roots.
        if let Some(run_service) = run_service {
            signal::fire(
                self.shared,
                run_service,
                "PreAnimation",
                &[Value::Number(seconds)],
            );
        }
        self.call_fixed(Phase::Animation, seconds);
        crate::playback::animation::step(self.shared, seconds);
        crate::playback::sound::step(self.shared, seconds);
        let dt = Value::Number(dt);
        let moments: [(&str, &[Value]); 4] = [
            ("PreSimulation", std::slice::from_ref(&dt)),
            ("Stepped", &[Value::Number(now), dt.clone()]),
            ("PostSimulation", std::slice::from_ref(&dt)),
            ("Heartbeat", std::slice::from_ref(&dt)),
        ];
        for (name, args) in moments {
            // A tree with no `RunService` has nobody to tell, but is still simulated.
            if let Some(run_service) = run_service {
                signal::fire(self.shared, run_service, name, args);
            }
            if name == "Stepped" {
                self.call_fixed(Phase::Simulation, seconds);
                // Taken out while it runs, so it may not be replaced from inside.
                let simulation = self.shared.simulation.borrow_mut().take();
                if let Some(mut simulation) = simulation {
                    simulation(&self.shared.model, seconds);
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
                // The server's turn: health, death and respawning.
                crate::characters::players::step(self.shared, seconds);
                signal::flush_if_immediate(self.shared);
            }
        }
    }
}
