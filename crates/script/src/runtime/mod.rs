//! The runtime a host drives: one Luau state over one `DataModel`.

pub(crate) mod call;
pub(crate) mod clock;
pub(crate) mod closing;
pub(crate) mod log;
pub(crate) mod require;
pub(crate) mod running;
pub(crate) mod sandbox;
pub(crate) mod settings;
pub(crate) mod signal;
pub(crate) mod starting;
pub(crate) mod task;
pub(crate) mod unicode;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use mlua::chunk::ChunkMode;
use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, MultiValue, Table, Thread, Value as LuaValue};
use mlua::{Variadic, VmState, WeakLua};
use placewright_core::input::{InputEvent, MouseBehavior};
use placewright_core::scheduler::{run_resumption_point, run_step, Deferred, Due, DueKind};
use placewright_core::scheduler::{Scheduler, StepHost, StepReport, TaskHandle};
use placewright_core::{DataModel, InstanceId, Value};

use crate::instance::{self, InstanceRef};
use crate::interface::input::{self, InputState};
use crate::runtime::call::{error_message, fail, guard};
use crate::runtime::running::{RunId, Running};
use crate::runtime::task::{ResumeWith, Task};
use crate::values::{self, EnumRef};
use crate::world::camera::{self, CameraView};

/// What a script runs: source text, or Luau bytecode made by [`compile`].
#[derive(Clone, Debug)]
pub(crate) enum Code {
    Text(String),
    Bytecode(Rc<[u8]>),
}

/// Compiles Luau source to the bytecode this build's Luau runs, as the packager does
/// for every script it bakes. Bytecode is read only by a Luau whose bytecode
/// versions include the one it was written in, and Luau does not check bytecode for
/// safety, so it is only ever loaded from a pack of the same build. A syntax error
/// is returned in Luau's words.
pub fn compile(source: &str) -> Result<Vec<u8>, String> {
    mlua::chunk::Compiler::new()
        .compile(source)
        .map_err(|error| error.to_string())
}

/// The name the glue chunk has in tracebacks. Its lines are left out of reports.
pub(crate) const GLUE_NAME: &str = "[placewright]";

/// How deep the runtime may nest on the native stack: a thread that resumes a thread,
/// a module that requires a module, a listener that runs inside a property set. Each
/// level costs up to about 30 kB of stack in an unoptimised build, so the limit is
/// kept well under what a 1 MB stack holds.
const NATIVE_DEPTH_LIMIT: u32 = 24;

/// Seconds script code may run without yielding, unless the host sets another limit.
pub const DEFAULT_SCRIPT_TIMEOUT: f64 = 10.0;

/// What a thread that ran past the limit is stopped with.
const TIMEOUT_MESSAGE: &str = "Script timeout: exhausted allowed execution time";

/// How many interrupts pass between two readings of the host's clock.
const CLOCK_INTERVAL: u32 = 64;

/// Holds one level of native nesting; see [`Shared::enter`].
pub(crate) struct Nested<'a>(&'a Shared);

impl Drop for Nested<'_> {
    fn drop(&mut self) {
        let depth = self.0.native_depth.get().saturating_sub(1);
        self.0.native_depth.set(depth);
        if depth == 0 {
            self.0.watchdog.end();
        }
    }
}

/// Times one continuous run of script code: from the host resuming a thread until
/// control is back with the host. The clock is the host's; this crate has none.
struct Watchdog {
    clock: RefCell<Option<Rc<dyn Fn() -> f64>>>,
    limit: Cell<f64>,
    /// The clock's reading when the current run began, if one is being timed.
    started: Cell<Option<f64>>,
    /// Set once the current run is over the limit. From then on every check fails,
    /// so a script that catches the error is stopped again at once.
    expired: Cell<bool>,
    interrupts: Cell<u32>,
    /// The message and traceback of the latest stop, until it is reported.
    trace: RefCell<Option<String>>,
}

impl Watchdog {
    fn new() -> Self {
        Watchdog {
            clock: RefCell::new(None),
            limit: Cell::new(DEFAULT_SCRIPT_TIMEOUT),
            started: Cell::new(None),
            expired: Cell::new(false),
            interrupts: Cell::new(0),
            trace: RefCell::new(None),
        }
    }

    fn now(&self) -> Option<f64> {
        let clock = self.clock.borrow().clone()?;
        Some(clock())
    }

    fn begin(&self) {
        self.trace.take();
        self.expired.set(false);
        self.interrupts.set(0);
        let limited = self.limit.get() > 0.0;
        self.started.set(if limited { self.now() } else { None });
    }

    fn end(&self) {
        self.started.set(None);
        self.expired.set(false);
    }

    /// Whether the current run is over the limit. Luau calls this very often, so
    /// the clock is read only now and then.
    fn is_over(&self) -> bool {
        let Some(started) = self.started.get() else {
            return false;
        };
        if self.expired.get() {
            return true;
        }
        let count = self.interrupts.get().wrapping_add(1);
        self.interrupts.set(count);
        if !count.is_multiple_of(CLOCK_INTERVAL) {
            return false;
        }
        let over = self
            .now()
            .is_some_and(|now| now - started >= self.limit.get());
        self.expired.set(over);
        over
    }
}

/// Which kind of output a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputLevel {
    /// From `print`.
    Print,
    /// From `warn`, and warnings of the runtime itself.
    Warn,
    /// An uncaught error of a script or a listener, with its traceback.
    Error,
}

/// Where script output goes. Any `Fn(OutputLevel, &str)` is one.
pub trait OutputSink {
    /// Takes one message. It may span several lines.
    fn output(&self, level: OutputLevel, text: &str);
}

impl<F: Fn(OutputLevel, &str)> OutputSink for F {
    fn output(&self, level: OutputLevel, text: &str) {
        self(level, text)
    }
}

/// Script output for a program with a terminal: `print` goes to standard output,
/// warnings and errors to standard error. `failed` is called for each error.
pub fn terminal_output(failed: impl Fn() + 'static) -> impl Fn(OutputLevel, &str) + 'static {
    move |level: OutputLevel, text: &str| match level {
        OutputLevel::Print => println!("{text}"),
        OutputLevel::Warn => eprintln!("warning: {text}"),
        OutputLevel::Error => {
            failed();
            eprintln!("error: {text}");
        }
    }
}

/// The runtime could not be set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the script runtime could not start: {}", self.0)
    }
}

impl std::error::Error for Error {}

/// How a thread started by the host ended its first run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It ran to its end.
    Finished,
    /// It yielded, and resumes when what it waits for happens.
    Suspended,
    /// It did not compile or raised an error. The error went to the sink.
    Failed,
}

/// State shared by the runtime and every host function.
pub(crate) struct Shared {
    pub(crate) model: Rc<RefCell<DataModel>>,
    pub(crate) scheduler: RefCell<Scheduler<Task>>,
    sink: Box<dyn OutputSink>,
    pub(crate) lua: WeakLua,
    /// The global table scripts read through. Read-only once the state is sealed.
    pub(crate) base_env: Table,
    pub(crate) tostring: Function,
    pub(crate) close: Function,
    /// Luau's own `os` library, which scripts do not get.
    machine_os: Table,
    /// The instance methods made by the glue.
    pub(crate) methods: OnceCell<Table>,
    /// Instance userdata by number, held weakly.
    instance_cache: Table,
    /// The enum items scripts have named, by enum and number.
    pub(crate) enum_cache: Table,
    instance_keys: RefCell<HashMap<InstanceId, usize>>,
    pub(crate) modules: require::Modules,
    /// Scheduled threads by address, for `task.cancel`, each with the run it is of.
    scheduled: RefCell<HashMap<usize, (TaskHandle, Option<RunId>)>>,
    /// Which script each thread and function belongs to.
    pub(crate) running: Running,
    pub(crate) flush_depth: Cell<u32>,
    native_depth: Cell<u32>,
    /// Set while events are dropped at the re-entrancy limit: a listener that is a
    /// script function then reports the drop instead of running.
    pub(crate) refusing: Cell<bool>,
    watchdog: Watchdog,
    /// The keyboard and the mouse, and the functions bound to the render step.
    pub(crate) input: InputState,
    /// What the player has to play with.
    pub(crate) devices: crate::interface::devices::DeviceState,
    pub(crate) touch: crate::interface::touch::TouchState,
    /// The functions of `ContextActionService`, and the input action system.
    pub(crate) actions: crate::interface::actions::ActionState,
    pub(crate) bindings: crate::interface::bindings::BindingState,
    pub(crate) mouse: crate::interface::mouse::MouseState,
    /// The handles in the world, as they were last drawn.
    pub(crate) handles: crate::interface::handles::HandleState,
    /// What is selected in the interface.
    pub(crate) navigation: crate::interface::navigation::NavigationState,
    pub(crate) haptics: crate::interface::haptics::HapticState,
    pub(crate) camera: crate::camera::CameraState,
    /// The clips scripts can load and the tracks that play them.
    pub(crate) animation: crate::playback::animation::AnimationState,
    /// The host's simulation, run in each step between `Stepped` and
    /// `PostSimulation`.
    simulation: RefCell<Option<Simulation>>,
    /// The server's side of the players: joining, spawning, health and respawning.
    pub(crate) players: RefCell<placewright_players::Server>,
    /// The host's simulated world, behind what scripts ask of parts.
    pub(crate) world: crate::world::host::WorldState,
    /// Which scripts run here.
    pub(crate) scripts: starting::ScriptState,
    /// What the output holds and who listens to it.
    pub(crate) log: log::LogState,
    /// The player's settings.
    pub(crate) settings: settings::SettingsState,
    /// The glue's function that calls what `coroutine.finally` registered on a thread,
    /// and whether anything ever was.
    finish: OnceCell<Function>,
    has_finalizers: Cell<bool>,
    /// The data store, the memory store and messaging, if the host gave them.
    pub(crate) stores: crate::stores::StoreState,
    /// The teleports asked for and what players brought here.
    pub(crate) teleport: crate::teleport::TeleportState,
    /// Every `Sound` in the game and what the host's output was told of it.
    pub(crate) sound: crate::playback::sound::SoundState,
    /// What was asked of effects, and the explosions to set off.
    pub(crate) effects: crate::playback::effects::EffectState,
    pub(crate) lighting: crate::lighting::LightingState,
    /// The paths scripts hold and the searches under way.
    pub(crate) paths: crate::world::paths::PathState,
    /// What is drawn into each `WireframeHandleAdornment`.
    pub(crate) wires: crate::world::wires::WireState,
    /// Every tween and which of them move.
    pub(crate) tweens: crate::playback::tween::TweenState,
    /// The attributes, as last told, of the instances scripts listen to.
    pub(crate) attributes: crate::instance::attributes::AttributeState,
    /// The local player's interface.
    pub(crate) gui: crate::interface::gui::GuiState,
    /// What `Debris` is to destroy.
    pub(crate) debris: crate::instance::instance_methods::DebrisState,
    /// The remotes and bindables: what waits to be sent, heard or answered.
    pub(crate) remote: crate::remote::RemoteState,
    /// The groups of instances that follow a selector.
    pub(crate) collections: crate::instance::collections::CollectionState,
    /// The players each model was said to be persistent for.
    pub(crate) persistent: RefCell<HashMap<InstanceId, Vec<InstanceId>>>,
    /// The models a script gave a `PrimaryPart` since the last step.
    pub(crate) given_primary: RefCell<Vec<InstanceId>>,
    /// What runs when the game closes.
    pub(crate) closing: closing::ClosingState,
    /// How many frames were prepared.
    pub(crate) frames: Cell<i64>,
    /// The host's clock and time zone, if it gave them.
    pub(crate) clock: clock::Clock,
    /// What is drawn from when a script gives no seed.
    pub(crate) random: Cell<crate::values::random::Generator>,
}

/// What the host runs to simulate one step: the tree and the step's length.
type Simulation = Box<dyn FnMut(&Rc<RefCell<DataModel>>, f64)>;

impl Shared {
    /// Reports an uncaught error with its traceback.
    pub(crate) fn report(&self, error: &mlua::Error) {
        let mut message = error_message(error);
        let timed_out = message == TIMEOUT_MESSAGE;
        if timed_out {
            if let Some(trace) = self.watchdog.trace.take() {
                message = trace;
            }
        }
        let text = clean_traceback(&message);
        self.emit(OutputLevel::Error, &text);
        if !timed_out {
            let (message, trace) = text
                .split_once("\nstack traceback:\n")
                .unwrap_or((&text, ""));
            self.tell_error(message, &trace.replace("\n\t", "\n").replace('\t', ""));
        }
    }

    /// The userdata for an instance. One instance always gives the same userdata, so
    /// references compare equal and work as table keys.
    pub(crate) fn instance(&self, lua: &Lua, id: InstanceId) -> mlua::Result<LuaValue> {
        let key = {
            let mut keys = self.instance_keys.borrow_mut();
            let next = keys.len() + 1;
            *keys.entry(id).or_insert(next)
        };
        if let LuaValue::UserData(data) = self.instance_cache.raw_get(key)? {
            return Ok(LuaValue::UserData(data));
        }
        let data = lua.create_userdata(InstanceRef { id })?;
        self.instance_cache.raw_set(key, &data)?;
        Ok(LuaValue::UserData(data))
    }

    /// Whether a script may still hold a reference to the instance. One that no script
    /// holds may be reported as held until Luau has collected it.
    pub(crate) fn is_held(&self, id: InstanceId) -> bool {
        let key = self.instance_keys.borrow().get(&id).copied();
        key.is_some_and(|key| {
            let held = self.instance_cache.raw_get::<LuaValue>(key);
            held.is_ok_and(|held| !held.is_nil())
        })
    }

    /// A tree value as a script value.
    pub(crate) fn to_lua(&self, lua: &Lua, value: &Value) -> mlua::Result<LuaValue> {
        values::to_lua(self, lua, value)
    }

    /// Takes one level of native nesting before script code is run from host code,
    /// or gives `None` if that would go too deep. The level is given back when the
    /// result is dropped.
    pub(crate) fn enter(&self) -> Option<Nested<'_>> {
        let depth = self.native_depth.get();
        if depth >= NATIVE_DEPTH_LIMIT {
            return None;
        }
        if depth == 0 {
            self.watchdog.begin();
        }
        self.native_depth.set(depth + 1);
        Some(Nested(self))
    }

    /// Resumes a thread if it can be resumed, and reports an error it raises. A
    /// resume nested too deep on the native stack is put off to the next resumption
    /// point.
    pub(crate) fn resume(&self, thread: &Thread, args: Vec<LuaValue>) -> Outcome {
        if thread.status() != ThreadStatus::Resumable {
            return Outcome::Finished;
        }
        let Some(_nested) = self.enter() else {
            let task = Task::Thread {
                thread: thread.clone(),
                args,
                resume: ResumeWith::Args,
            };
            self.schedule(task, |scheduler, task| scheduler.defer(task));
            return Outcome::Suspended;
        };
        let ran = self.as_its_script(thread, || {
            // Only the listeners themselves are refused, not what a resumed thread does.
            let refusing = self.refusing.replace(false);
            let result = thread.resume::<MultiValue>(MultiValue::from_vec(args));
            self.refusing.set(refusing);
            if let Err(error) = &result {
                self.report(error);
            }
            result
        });
        let Some(result) = ran else {
            return Outcome::Finished;
        };
        if thread.status() == ThreadStatus::Resumable {
            return Outcome::Suspended;
        }
        self.finish_thread(thread, &result);
        let outcome = match &result {
            Ok(_) => Outcome::Finished,
            Err(_) => Outcome::Failed,
        };
        require::thread_ran(self, thread, result.ok());
        outcome
    }

    /// Calls what `coroutine.finally` registered on a thread that has ended, in a thread
    /// of its own.
    fn finish_thread(&self, thread: &Thread, result: &mlua::Result<MultiValue>) {
        if !self.has_finalizers.get() {
            return;
        }
        let mut args = vec![LuaValue::Thread(thread.clone())];
        match result {
            Ok(values) => {
                args.push(self.text("finished"));
                args.extend(values.iter().cloned());
            }
            Err(error) => {
                let message = error_message(error);
                let message = message
                    .split_once("\nstack traceback:\n")
                    .map_or(&*message, |(message, _)| message);
                args.push(self.text("error"));
                args.push(self.text(message));
            }
        }
        self.finish_with(args);
    }

    /// The same for one that was cancelled.
    pub(crate) fn finish_cancelled(&self, thread: &Thread) {
        if self.has_finalizers.get() {
            self.finish_with(vec![
                LuaValue::Thread(thread.clone()),
                self.text("cancelled"),
            ]);
        }
    }

    fn finish_with(&self, args: Vec<LuaValue>) {
        let (Some(finish), Some(lua)) = (self.finish.get(), self.lua.try_upgrade()) else {
            return;
        };
        // The thread that calls them is none that anything was registered on.
        self.has_finalizers.set(false);
        match lua.create_thread(finish.clone()) {
            Ok(thread) => {
                self.resume(&thread, args);
            }
            Err(error) => self.report(&error),
        }
        self.has_finalizers.set(true);
    }

    /// A text as a script value; nil if memory has run out.
    pub(crate) fn text(&self, text: &str) -> LuaValue {
        let made = self.lua.try_upgrade().map(|lua| lua.create_string(text));
        match made {
            Some(Ok(text)) => LuaValue::String(text),
            _ => LuaValue::Nil,
        }
    }

    /// Calls a function in a new thread, as a listener is called. A function of a script
    /// that was stopped is not called.
    pub(crate) fn call_in_thread(&self, lua: &Lua, function: &Function, args: &[Value]) {
        self.call_of_run(lua, self.running.of_function(function), function, args);
    }

    /// The same for a function that is known to belong to a run.
    pub(crate) fn call_of_run(
        &self,
        lua: &Lua,
        run: Option<RunId>,
        function: &Function,
        args: &[Value],
    ) {
        if run.is_some_and(|run| self.is_stopped(run)) {
            return;
        }
        let started = (|| {
            let args = crate::remote::carry::expand(self, lua, args)?;
            let thread = lua.create_thread(function.clone())?;
            self.running.own(&thread, run);
            Ok((thread, args))
        })();
        match started {
            Ok((thread, args)) => {
                self.resume(&thread, args);
            }
            Err(error) => self.report(&error),
        }
    }

    /// Hands a task to the scheduler and remembers its thread for `task.cancel`.
    pub(crate) fn schedule(
        &self,
        task: Task,
        place: impl FnOnce(&mut Scheduler<Task>, Task) -> TaskHandle,
    ) -> TaskHandle {
        let of = match &task {
            Task::Thread { thread, .. } => {
                // A coroutine that waits belongs to the script that runs it.
                self.running.adopt(thread);
                Some((thread.to_pointer() as usize, self.run_of_thread(thread)))
            }
            Task::Host(_) => None,
        };
        let handle = place(&mut self.scheduler.borrow_mut(), task);
        if let Some((address, run)) = of {
            // A thread is scheduled once: a newer entry replaces an older one.
            let old = self.scheduled.borrow_mut().insert(address, (handle, run));
            if let Some((old, _)) = old {
                self.scheduler.borrow_mut().cancel(old);
            }
        }
        handle
    }

    /// Takes a thread out of the scheduler, if it is in it.
    pub(crate) fn unschedule(&self, thread: &Thread) {
        let handle = self
            .scheduled
            .borrow_mut()
            .remove(&(thread.to_pointer() as usize));
        if let Some((handle, _)) = handle {
            self.scheduler.borrow_mut().cancel(handle);
        }
    }

    /// Takes every thread of a run out of the scheduler.
    fn unschedule_run(&self, run: RunId) {
        let mut scheduler = self.scheduler.borrow_mut();
        self.scheduled.borrow_mut().retain(|_, (handle, of)| {
            let stays = *of != Some(run);
            if !stays {
                scheduler.cancel(*handle);
            }
            stays
        });
    }

    /// Runs a task the scheduler handed back.
    fn run_task(self: &Rc<Self>, task: Task, waited: f64) {
        if let Some(address) = task.thread_address() {
            self.scheduled.borrow_mut().remove(&address);
        }
        match task {
            Task::Thread {
                thread,
                args,
                resume,
            } => {
                let args = match resume {
                    ResumeWith::Args => args,
                    ResumeWith::Waited => vec![LuaValue::Number(waited)],
                    ResumeWith::WaitedAndTime => {
                        let now = self.scheduler.borrow().time();
                        vec![LuaValue::Number(waited), LuaValue::Number(now)]
                    }
                };
                self.resume(&thread, args);
            }
            Task::Host(action) => action(self),
        }
    }

    /// A new environment for one chunk: its own globals over the shared ones, with
    /// `script` set if the chunk belongs to an instance.
    fn environment(&self, lua: &Lua, script: Option<InstanceId>) -> mlua::Result<Table> {
        let env = lua.create_table()?;
        if let Some(id) = script {
            env.raw_set("script", self.instance(lua, id)?)?;
        }
        let meta = lua.create_table()?;
        meta.raw_set("__index", &self.base_env)?;
        meta.raw_set("__metatable", "The metatable is locked")?;
        meta.set_readonly(true);
        env.set_metatable(Some(meta))?;
        Ok(env)
    }

    /// Compiles a chunk, or loads its bytecode, into a new thread. `stops` says that it
    /// is a script's, which ends with the script.
    pub(crate) fn load(
        &self,
        lua: &Lua,
        chunk_name: &str,
        code: &Code,
        script: Option<InstanceId>,
        stops: bool,
    ) -> mlua::Result<Thread> {
        let env = self.environment(lua, script)?;
        let run = self.running.begin(&env, script, stops)?;
        let chunk = match code {
            Code::Text(source) => lua.load(source.as_str()).set_mode(ChunkMode::Text),
            Code::Bytecode(bytes) => lua.load(&bytes[..]).set_mode(ChunkMode::Binary),
        };
        let function = chunk
            .set_name(format!("={chunk_name}"))
            .set_environment(env)
            .into_function()?;
        let thread = lua.create_thread(function)?;
        self.running.own(&thread, Some(run));
        Ok(thread)
    }

    pub(crate) fn start(
        &self,
        lua: &Lua,
        chunk_name: &str,
        code: &Code,
        script: Option<InstanceId>,
    ) -> Outcome {
        match self.load(lua, chunk_name, code, script, script.is_some()) {
            Ok(thread) => self.resume(&thread, Vec::new()),
            Err(error) => {
                self.report(&error);
                Outcome::Failed
            }
        }
    }
}

/// Drops the glue's own lines and host frames from an error's traceback.
fn clean_traceback(text: &str) -> String {
    let Some((message, trace)) = text.split_once("\nstack traceback:\n") else {
        return text.to_owned();
    };
    let mut out = String::from(message);
    let mut first = true;
    for line in trace.lines() {
        let frame = line.trim_start();
        if frame.starts_with(GLUE_NAME) || frame.starts_with("[C]") || frame.is_empty() {
            continue;
        }
        if first {
            out.push_str("\nstack traceback:");
            first = false;
        }
        out.push_str("\n\t");
        out.push_str(frame);
    }
    out
}

/// One Luau state bound to one `DataModel`, with its task scheduler.
///
/// The host must hold no borrow of the `DataModel` while it calls a method here.
pub struct Runtime {
    pub(crate) lua: Lua,
    pub(crate) shared: Rc<Shared>,
}

impl fmt::Debug for Runtime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runtime")
            .field("time", &self.time())
            .finish_non_exhaustive()
    }
}

impl Runtime {
    /// Binds a new Luau state to the tree. Output of scripts goes to `sink`. Creates
    /// the `Workspace` service if the class data knows it and the tree has none.
    pub fn new(
        model: Rc<RefCell<DataModel>>,
        sink: impl OutputSink + 'static,
    ) -> Result<Self, Error> {
        Self::build(model, Box::new(sink)).map_err(|error| Error(error.to_string()))
    }

    fn build(model: Rc<RefCell<DataModel>>, sink: Box<dyn OutputSink>) -> mlua::Result<Self> {
        let lua = sandbox::new_state()?;
        let globals = lua.globals();
        let cache = lua.create_table()?;
        let cache_meta = lua.create_table()?;
        cache_meta.raw_set("__mode", "v")?;
        cache.set_metatable(Some(cache_meta))?;
        let coroutine: Table = globals.raw_get("coroutine")?;

        let shared = Rc::new(Shared {
            model,
            scheduler: RefCell::new(Scheduler::new()),
            sink,
            lua: lua.weak(),
            base_env: globals.clone(),
            tostring: globals.raw_get("tostring")?,
            close: coroutine.raw_get("close")?,
            machine_os: globals.raw_get("os")?,
            methods: OnceCell::new(),
            instance_cache: cache,
            enum_cache: lua.create_table()?,
            instance_keys: RefCell::new(HashMap::new()),
            modules: require::Modules::default(),
            running: Running::new(&lua)?,
            scheduled: RefCell::new(HashMap::new()),
            flush_depth: Cell::new(0),
            native_depth: Cell::new(0),
            refusing: Cell::new(false),
            watchdog: Watchdog::new(),
            input: InputState::default(),
            devices: Default::default(),
            touch: Default::default(),
            actions: Default::default(),
            bindings: Default::default(),
            mouse: Default::default(),
            navigation: Default::default(),
            haptics: Default::default(),
            camera: Default::default(),
            animation: crate::playback::animation::AnimationState::new()?,
            simulation: RefCell::new(None),
            players: RefCell::new(placewright_players::Server::new()),
            world: crate::world::host::WorldState::default(),
            scripts: starting::ScriptState::default(),
            log: log::LogState::default(),
            settings: settings::SettingsState::default(),
            finish: OnceCell::new(),
            has_finalizers: Cell::new(false),
            stores: crate::stores::StoreState::default(),
            teleport: Default::default(),
            sound: crate::playback::sound::SoundState::default(),
            effects: crate::playback::effects::EffectState::default(),
            lighting: crate::lighting::LightingState::default(),
            paths: crate::world::paths::PathState::default(),
            wires: crate::world::wires::WireState::default(),
            tweens: crate::playback::tween::TweenState::default(),
            attributes: crate::instance::attributes::AttributeState::default(),
            debris: crate::instance::instance_methods::DebrisState::default(),
            collections: crate::instance::collections::CollectionState::default(),
            persistent: RefCell::default(),
            given_primary: RefCell::default(),
            closing: closing::ClosingState::default(),
            frames: Cell::new(0),
            gui: crate::interface::gui::GuiState::default(),
            handles: crate::interface::handles::HandleState::default(),
            remote: crate::remote::RemoteState::default(),
            clock: clock::Clock::default(),
            random: Cell::new(crate::values::random::Generator::new(0)),
        });
        lua.set_app_data(shared.clone());
        let s = shared.clone();
        lua.set_interrupt(move |lua| {
            if s.watchdog.is_over() {
                // The error itself is the bare message; the report adds where it hit.
                let trace = lua.traceback(Some(TIMEOUT_MESSAGE), 0);
                *s.watchdog.trace.borrow_mut() = trace.ok().map(|t| t.to_string_lossy());
                Err(mlua::Error::RuntimeError(TIMEOUT_MESSAGE.to_owned()))
            } else {
                Ok(VmState::Continue)
            }
        });

        // The host functions, for the glue to wrap.
        let raw = lua.create_table()?;
        let libraries = lua.create_table()?;
        instance::register(&lua, &shared, &raw, &libraries)?;
        input::register(&lua, &shared, &raw)?;
        crate::playback::animation::register(&lua, &shared, &raw, &libraries)?;
        crate::playback::sound::register(&lua, &shared, &raw)?;
        crate::playback::tween::register(&lua, &shared, &raw)?;
        crate::interface::gui::register(&lua, &shared, &raw)?;
        crate::instance::instance_methods::register(&lua, &shared, &raw)?;
        crate::instance::attributes::register(&lua, &shared, &raw)?;
        crate::world::params::register(&lua, &shared, &raw, &libraries)?;
        crate::world::terrain::register(&lua, &shared, &raw)?;
        crate::playback::effects::register(&lua, &shared, &raw)?;
        crate::world::materials::register(&lua, &shared, &raw)?;
        crate::lighting::register(&lua, &shared, &raw)?;
        crate::world::wires::register(&lua, &shared, &raw)?;
        crate::instance::collections::register(&lua, &shared, &raw)?;
        closing::register(&lua, &shared, &raw)?;
        crate::values::region::register(&lua, &shared, &libraries)?;
        crate::values::small_types::register(&lua, &shared, &libraries)?;
        crate::values::records::register(&lua, &shared, &libraries)?;
        crate::values::date_time::register(&lua, &shared, &libraries)?;
        crate::values::random::register(&lua, &shared, &raw, &libraries)?;
        crate::values::value_methods::register(&lua, &shared, &raw)?;
        signal::register(&lua, &shared, &raw)?;
        task::register(&lua, &shared, &raw)?;
        values::register(&lua, &shared, &raw, &libraries)?;
        crate::values::value_types::register(&lua, &shared, &libraries)?;
        crate::values::brick_color::register(&lua, &shared, &libraries)?;
        sandbox::register_os(&lua, &shared, &libraries)?;
        require::register(&lua, &shared, &raw)?;
        log::register(&lua, &shared, &raw)?;
        settings::register(&lua, &shared, &raw)?;
        unicode::register(&lua, &raw)?;
        sandbox::register_globals(&lua, &shared, &raw)?;
        crate::stores::register(&lua, &shared, &raw)?;
        crate::playback::animation::register_yielding(&lua, &shared, &raw)?;
        crate::solid::register(&lua, &shared, &raw)?;
        crate::teleport::register(&lua, &shared, &raw)?;
        crate::remote::register(&lua, &shared, &raw)?;
        crate::world::queries::register(&lua, &shared, &raw)?;
        crate::world::groups::register(&lua, &shared, &raw)?;
        crate::world::parts::register(&lua, &shared, &raw)?;
        crate::world::paths::register(&lua, &shared, &raw)?;
        crate::world::joining::register(&lua, &shared, &raw)?;
        crate::world::movers::register(&lua, &shared, &raw)?;
        crate::world::contacts::register(&lua, &shared, &raw)?;
        crate::instance::tree_methods::register(&lua, &shared, &raw, &libraries)?;
        let collections = lua
            .load(include_str!("collection.luau"))
            .set_name(format!("={GLUE_NAME}"))
            .set_mode(ChunkMode::Text)
            .into_function()?;
        raw.raw_set("collections", collections)?;
        // After the rest: a method of theirs stays for their classes.
        crate::characters::register(&lua, &shared, &raw)?;
        crate::interface::register(&lua, &shared, &raw)?;
        crate::camera::register(&lua, &shared, &raw)?;
        raw.raw_set(
            "print",
            output_function(&lua, &shared, "print", OutputLevel::Print)?,
        )?;
        raw.raw_set(
            "warn",
            output_function(&lua, &shared, "warn", OutputLevel::Warn)?,
        )?;
        raw.raw_set("libraries", libraries)?;

        let glue: Table = lua
            .load(include_str!("glue.luau"))
            .set_name(format!("={GLUE_NAME}"))
            .set_mode(ChunkMode::Text)
            .call(&raw)?;
        lua.set_named_registry_value(crate::META_KEY, glue.raw_get::<Table>("meta")?)?;
        let vector: Table = glue.raw_get::<Table>("meta")?.raw_get("vector")?;
        lua.set_type_metatable::<mlua::Vector>(Some(vector));
        let _ = shared.methods.set(glue.raw_get("methods")?);
        crate::instance::collections::set_update(&shared, glue.raw_get("update_collections")?);
        for pair in glue
            .raw_get::<Table>("globals")?
            .pairs::<LuaValue, LuaValue>()
        {
            let (name, value) = pair?;
            globals.raw_set(name, value)?;
        }
        values::add_constants(&lua, &globals)?;
        let finish: Function = lua
            .load(include_str!("library.luau"))
            .set_name(format!("={GLUE_NAME}"))
            .set_mode(ChunkMode::Text)
            .call((raw, glue.raw_get::<Function>("wrap_all")?))?;
        let _ = shared.finish.set(finish);

        let (root, workspace) = {
            let mut model = shared.model.borrow_mut();
            (model.root(), model.create_service("Workspace").ok())
        };
        glue.raw_get::<Function>("set_game")?
            .call::<()>(shared.instance(&lua, root)?)?;
        // Each has an older name with a capital too.
        for name in ["game", "Game"] {
            globals.raw_set(name, shared.instance(&lua, root)?)?;
        }
        if let Some(workspace) = workspace {
            for name in ["workspace", "Workspace"] {
                globals.raw_set(name, shared.instance(&lua, workspace)?)?;
            }
        }
        globals.raw_set("Enum", lua.create_userdata(EnumRef(None))?)?;
        crate::playback::sound::watch(&shared);
        crate::playback::effects::watch(&shared);
        crate::lighting::watch(&shared);

        sandbox::seal(&lua)?;
        Ok(Runtime { lua, shared })
    }

    /// Gives the runtime a clock, in seconds from any fixed moment, and so turns on
    /// the script timeout: script code that runs for longer than the limit without
    /// yielding is stopped with an error. Without a clock there is no limit. The
    /// limit is [`DEFAULT_SCRIPT_TIMEOUT`] until
    /// [`set_script_timeout`](Self::set_script_timeout) changes it.
    pub fn set_clock(&self, clock: impl Fn() -> f64 + 'static) {
        *self.shared.watchdog.clock.borrow_mut() = Some(Rc::new(clock));
    }

    /// Gives the runtime the time of day: seconds since the start of 1970, UTC. From
    /// then on `os.time`, `os.date`, `tick` and `DateTime.now` tell it, `os.clock` reads
    /// the clock of [`set_clock`](Self::set_clock), and local time is that of the
    /// machine's time zone. A runtime given none tells its simulated seconds, from zero,
    /// so that a run is the same each time.
    pub fn set_wall_clock(&self, now: impl Fn() -> f64 + 'static) {
        self.shared.clock.set(Rc::new(now));
        if let Ok(offset) = clock::machine_offset(&self.shared.machine_os) {
            self.shared.clock.set_offset(offset);
        }
    }

    /// Gives the runtime the player's time zone, where the machine's cannot be asked, as
    /// in a browser: how many seconds local time is ahead of UTC at a moment, given in
    /// seconds since 1970. Call it after [`set_wall_clock`](Self::set_wall_clock).
    pub fn set_local_offset(&self, offset: impl Fn(f64) -> f64 + 'static) {
        self.shared.clock.set_offset(Rc::new(offset));
    }

    /// Seeds what is random without a seed of the script's own: `math.random`,
    /// `Random.new()`, `BrickColor.random` and the choice of a spawn. Without it they
    /// follow a fixed sequence.
    pub fn set_random_seed(&self, seed: u64) {
        // Fails only if `math.randomseed` were gone, and scripts cannot remove it.
        let _ = crate::values::random::seed(&self.shared, seed);
    }

    /// Sets how many seconds script code may run without yielding. Zero, a negative
    /// number or NaN means no limit. The time is counted from the moment the host
    /// resumes a thread until control is back with the host, so a thread that
    /// another thread starts or resumes shares that thread's time.
    pub fn set_script_timeout(&self, seconds: f64) {
        self.shared.watchdog.limit.set(seconds);
    }

    /// The tree this runtime is bound to.
    pub fn model(&self) -> &Rc<RefCell<DataModel>> {
        &self.shared.model
    }

    /// Runs a chunk of source in a new thread, and then a resumption point: deferred
    /// threads and deferred signals run before this returns. `script` is not set. If
    /// the chunk yields, the scheduler resumes it in a later [`step`](Self::step).
    pub fn run_source(&self, chunk_name: &str, source: &str) -> Outcome {
        let code = Code::Text(source.to_owned());
        let outcome = self.shared.start(&self.lua, chunk_name, &code, None);
        self.resumption_point();
        outcome
    }

    /// Runs a file of source as [`run_source`](Self::run_source) does, with `script` set to
    /// a new instance of `class` that is named after the file and is not in the tree.
    pub fn run_file(&self, path: &str, source: &str, class: &str) -> Outcome {
        let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
        let name = file.rsplit_once('.').map_or(file, |(name, _)| name);
        let script = {
            let mut model = self.shared.model.borrow_mut();
            let made = model.create(class).ok();
            if let Some(id) = made {
                let _ = model.set(id, "Name", Value::string(name));
            }
            made
        };
        let code = Code::Text(source.to_owned());
        let outcome = self.shared.start(&self.lua, path, &code, script);
        self.resumption_point();
        outcome
    }

    /// Runs this place's server scripts: starts each enabled `Script` under `Workspace`
    /// and `ServerScriptService`, and those whose `RunContext` is Server under
    /// `ReplicatedStorage` too, each in its own thread with `script` set and its full name
    /// as chunk name. From then on a script that arrives there, or is enabled, starts when
    /// that is delivered, and one that is disabled or destroyed is stopped: its threads
    /// never run again and its connections end. Returns how many were started now. Client
    /// scripts start with [`start_client_scripts`](Self::start_client_scripts). A
    /// resumption point follows the last script.
    pub fn start_scripts(&self) -> usize {
        let started = starting::start_server(&self.shared, &self.lua);
        self.resumption_point();
        started
    }

    /// Makes `player` this runtime's local player and starts its client scripts: each
    /// enabled `LocalScript`, and each `Script` whose `RunContext` is Client, in the
    /// player's `PlayerScripts`, `PlayerGui` or `Backpack`, in its character, or in
    /// `ReplicatedFirst`. A `Script` whose `RunContext` is Client runs in `Workspace`,
    /// `ReplicatedStorage` and the starter containers of `StarterPlayer` too. Those of
    /// `ReplicatedFirst` start first, then `game.Loaded` fires, and then the others start.
    /// From then on each starts and stops as [`start_scripts`](Self::start_scripts) says.
    /// Returns how many started now. A resumption point follows.
    ///
    /// Whether a runtime has a local player is the host's decision at startup; a
    /// runtime that is never given one never runs a client script.
    pub fn start_client_scripts(&self, player: InstanceId) -> usize {
        crate::interface::gui::attach(&self.shared, player);
        let first = starting::start_first(&self.shared, &self.lua, player);
        self.resumption_point();
        crate::teleport::arrived(&self.shared);
        self.resumption_point();
        starting::loaded(&self.shared, player);
        self.resumption_point();
        let started = starting::start_client(&self.shared, &self.lua, player);
        self.resumption_point();
        first + started
    }

    /// Gives a game server's runtime the roles behind `DataStoreService`,
    /// `MemoryStoreService` and `MessagingService`. The host does it at startup,
    /// before the place's scripts start. Each [`step`](Self::step) then polls them
    /// and resumes the threads their answers are for. A runtime given none refuses
    /// the services' calls, in a client's words if it [follows a
    /// server](Self::follow_server).
    pub fn set_stores(&self, stores: crate::Stores) {
        self.shared.stores.set(stores);
    }

    /// Gives the runtime the host's simulated world, which answers what scripts ask of
    /// parts: `Workspace:Raycast` and the other queries, a part's assembly and its
    /// mass. Without one nothing is anywhere.
    pub fn set_world(&self, world: Rc<dyn placewright_core::world::PartWorld>) {
        self.shared.world.set(world);
    }

    /// The player this `DataModel` is played by joins: a `Player` under `Players`,
    /// which becomes `Players.LocalPlayer`, with its `PlayerGui`, `PlayerScripts` and
    /// `Backpack`. `PlayerAdded` fires and a resumption point follows; then the
    /// character spawns, if `Players.CharacterAutoLoads` is true, and another
    /// resumption point follows. So scripts that listen have run when this returns. From then on each [`step`](Self::step)
    /// respawns the character after it dies.
    ///
    /// The host calls it once the place's own scripts have started and before any
    /// client script runs. A runtime that is given no player has none.
    pub fn add_local_player(
        &self,
        user: &placewright_players::User,
    ) -> Result<InstanceId, placewright_players::Error> {
        self.join(user, true, |_, _| {})
    }

    /// A player joins a game server: as [`add_local_player`](Self::add_local_player),
    /// but `Players.LocalPlayer` is left alone, because a server has none. The
    /// player's own client is told which `Player` is its own.
    pub fn add_player(
        &self,
        user: &placewright_players::User,
    ) -> Result<InstanceId, placewright_players::Error> {
        self.join(user, false, |_, _| {})
    }

    /// `known` is called with the player before anybody hears of it.
    pub(crate) fn join(
        &self,
        user: &placewright_players::User,
        local: bool,
        known: impl FnOnce(&Shared, InstanceId),
    ) -> Result<InstanceId, placewright_players::Error> {
        let player = {
            let mut server = self.shared.players.borrow_mut();
            server.add_player(&mut self.shared.model.borrow_mut(), user, local)
        };
        if let Ok(player) = player {
            known(&self.shared, player);
            // The whole place goes to its client at once.
            crate::world::persistent_loaded(&self.shared, player);
        }
        // The listeners of `PlayerAdded` run before the character is loaded.
        self.resumption_point();
        let player = player?;
        let loaded = {
            let mut server = self.shared.players.borrow_mut();
            server.load_first_character(&mut self.shared.model.borrow_mut(), player)
        };
        crate::characters::looks::warn(&self.shared);
        self.resumption_point();
        loaded.map(|_| player)
    }

    /// Says how a user chose to look, before the user joins or while its player is here:
    /// each property of a `HumanoidDescription` that is not as usual, by name. Every
    /// character the user is given from then on looks so, until the user leaves.
    pub fn set_appearance(
        &self,
        user: i64,
        look: &[(String, Value)],
    ) -> Result<(), placewright_players::Error> {
        let mut server = self.shared.players.borrow_mut();
        server.set_look(&mut self.shared.model.borrow_mut(), user, look)
    }

    /// Gives the model that one of the game's own asset ids stands for: an instance out
    /// of the tree. A `HumanoidDescription` that names the id is dressed from it.
    pub fn add_model(&self, id: i64, template: InstanceId) {
        self.shared.players.borrow_mut().add_asset(id, template);
    }

    /// A player leaves: `PlayerRemoving` fires with the player and why, its character
    /// and its `Player` are destroyed, a script that waits for its client's answer gets
    /// an error, and a resumption point follows.
    pub fn remove_player(&self, player: InstanceId, reason: crate::ExitReason) {
        crate::remote::session::remove_player(&self.shared, player, reason);
        self.resumption_point();
    }

    /// Says this runtime's tree is a copy of a game server's, as a client holds it.
    /// The server decides who joins, when a character is loaded and when one that
    /// fell off the world loses its parts; here `Player:LoadCharacter` raises an
    /// error, and health is only watched, so `HealthChanged` and `Died` still fire.
    /// The host says so at startup, before the first step.
    pub fn follow_server(&self) {
        self.shared.players.borrow_mut().follow();
    }

    /// Begins the end of the game: `game.Close` fires and each function a script gave to
    /// `game:BindToClose` starts, all at once. The host goes on stepping until
    /// [`is_closed`](Self::is_closed), or for as long as it will wait.
    pub fn begin_close(&self) {
        closing::begin(&self.shared, &self.lua);
        self.resumption_point();
    }

    /// Whether every function that was to run at the end has ended.
    pub fn is_closed(&self) -> bool {
        closing::is_over(&self.shared)
    }

    /// Does what a player's client asks for its character, if it may.
    pub fn answer(&self, player: InstanceId, request: placewright_players::Request) {
        let mut server = self.shared.players.borrow_mut();
        server.answer(&mut self.shared.model.borrow_mut(), player, request);
    }

    /// On a side that follows a server: what the local player asked of that server since
    /// this was last called.
    pub fn take_requests(&self) -> Vec<placewright_players::Request> {
        self.shared.players.borrow_mut().take_requests()
    }

    /// Runs a resumption point: the deferred threads and the signals queued so far.
    /// A host calls it after it has changed the tree itself, as a client does when
    /// it has applied what its server sent.
    pub fn deliver(&self) {
        self.resumption_point();
    }

    /// Gives the server of the players the host's random numbers, which choose among
    /// several spawn locations. Without them the choices follow a fixed sequence.
    pub fn set_spawn_random(&self, random: impl FnMut() -> u32 + 'static) {
        self.shared.players.borrow_mut().set_random(random);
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
        // What the stores answered resumes its threads in this step.
        crate::stores::poll(&self.shared, &self.lua);
        crate::world::paths::step(&self.shared);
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

    /// Makes a clip loadable by scripts under a content name: an `Animation` whose
    /// `AnimationId` is that name gives it to `Animator:LoadAnimation`. The bundled
    /// clips are known from the start, under the names in `placewright_rig::bundled`.
    /// The documented ways of writing one asset id name one clip: a clip added as
    /// `rbxassetid://123` loads for `http://www.roblox.com/asset/?id=123` too.
    pub fn add_animation(&self, name: &str, clip: placewright_rig::Clip) {
        self.shared.animation.add_clip(name, clip);
    }

    /// Says the host answers for the animations scripts and places name that the
    /// runtime does not have: from now on [`take_wanted_animations`](Self::take_wanted_animations)
    /// gives their ids and the host gives each back with
    /// [`animation_loaded`](Self::animation_loaded). Without a host that does, an id
    /// nobody added names nothing. The host says so at startup.
    pub fn feed_animations(&self) {
        crate::playback::animation::feed(&self.shared);
    }

    /// The ids of the animations to load, asked for since this was last called.
    pub fn take_wanted_animations(&self) -> Vec<String> {
        crate::playback::animation::take_wanted(&self.shared)
    }

    /// Gives the runtime an animation it asked for, or says why there is none. The
    /// tracks loaded from it go on from there, and the threads that wait for it are
    /// resumed.
    pub fn animation_loaded(&self, id: &str, asset: Result<crate::AnimationAsset, String>) {
        crate::playback::animation::loaded(&self.shared, id, asset);
        self.resumption_point();
    }

    /// What each track of an `Animator` that plays or still fades out is doing: what
    /// a server tells the clients that do not play on it themselves.
    pub fn animator_tracks(&self, animator: InstanceId) -> Vec<crate::TrackMirror> {
        use crate::playback::animation::{tracks_of, Whose};
        tracks_of(&self.shared, animator, Whose::All)
    }

    /// As [`animator_tracks`](Self::animator_tracks), without the tracks that follow
    /// another side's: what a client tells its server of the `Animator` of its own
    /// character, and the server that client.
    pub fn own_animator_tracks(&self, animator: InstanceId) -> Vec<crate::TrackMirror> {
        use crate::playback::animation::{tracks_of, Whose};
        tracks_of(&self.shared, animator, Whose::Own)
    }

    /// Every `Animator` that has loaded a track and is still there.
    pub fn animators(&self) -> Vec<InstanceId> {
        self.shared.animation.animators()
    }

    /// Makes an `Animator` play what the other side's copy of it plays, as told by
    /// [`animator_tracks`](Self::animator_tracks) there: a server's copy of a
    /// character follows the client that owns it. See `TrackMirror`.
    pub fn mirror_tracks(&self, animator: InstanceId, tracks: &[crate::TrackMirror]) {
        crate::playback::animation::mirror(&self.shared, animator, tracks);
    }

    /// What scripts asked of effects since the last time, for whatever shows them. A
    /// runtime whose host never asks keeps none.
    pub fn take_effect_commands(&self) -> Vec<placewright_core::effects::EffectCommand> {
        crate::playback::effects::take(&self.shared)
    }

    /// What scripts have drawn into each `WireframeHandleAdornment`, for whatever shows
    /// them.
    pub fn wires(&self) -> std::cell::Ref<'_, placewright_core::adorn::Wires> {
        crate::world::wires::wires(&self.shared)
    }

    /// Says what is drawn of the adornments the pointer can take hold of, as whatever
    /// draws them does each frame. The pointer finds none until it has.
    pub fn set_handles(&self, handles: Vec<placewright_core::adorn::Handle>) {
        self.shared.handles.show(handles);
    }

    /// Sets off each `Explosion` that has entered `Workspace` since the last time and
    /// that `own` says is this side's to set off: one replicated from the other side
    /// has gone off there. A host calls it after each step, as the simulation crate's
    /// `step` does.
    pub fn set_off_explosions(&self, own: &dyn Fn(placewright_core::InstanceId) -> bool) {
        crate::playback::effects::explode(&self.shared, own);
    }

    /// Says the host plays this runtime's sounds: from now on
    /// [`take_sound_commands`](Self::take_sound_commands) gives what to play. A
    /// runtime whose host never says so keeps no commands, and its sounds still keep
    /// their state: `Playing`, `IsPlaying` and, once a clip's length is known, their
    /// time and `Ended`. The host says so at startup.
    pub fn hear_sounds(&self) {
        crate::playback::sound::hear(&self.shared);
    }

    /// What the host's output is to do since this was last called: load, play, change
    /// and stop sounds, in order. Every `Sound` is looked at first, so a change a
    /// script made in the render step is in it. The host calls it once a frame.
    pub fn take_sound_commands(&self) -> Vec<placewright_sound::Command> {
        crate::playback::sound::take_commands(&self.shared)
    }

    /// Says the clip `content` names has loaded and is `seconds` long. From then on a
    /// `Sound` that plays it keeps time and ends, and each that names it has its
    /// `TimeLength` and `IsLoaded` set and fires `Loaded`.
    pub fn sound_loaded(&self, content: &str, seconds: f64) {
        crate::playback::sound::loaded(&self.shared, content, seconds);
        self.resumption_point();
    }

    /// Reports something that happened to the keyboard, the mouse or the window.
    /// Scripts are told at the start of the next [`render_step`](Self::render_step),
    /// in the order the events were pushed.
    pub fn push_input(&self, event: InputEvent) {
        self.shared.input.push(event);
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
        crate::interface::gui::frame(&self.shared, dt);
        self.resumption_point();
        // What scripts did on hearing of it shows in this frame too.
        crate::interface::gui::refresh(&self.shared);
    }

    /// The local player's interface, for the host to draw as the last
    /// [`render_step`](Self::render_step) left it and to give fonts.
    pub fn gui(&self) -> std::cell::RefMut<'_, placewright_gui::Gui> {
        self.shared.gui.gui.borrow_mut()
    }

    /// Whether a finger that taps there, in the viewport's pixels, begins to type in a
    /// text box, for a host that must bring up its keyboard while it hears the tap.
    pub fn text_box_at(&self, pixel: [f32; 2]) -> bool {
        crate::interface::gui::text_box_at(&self.shared, pixel)
    }

    /// Whether the player is typing in a text box, so that the host keeps its on-screen
    /// keyboard up.
    pub fn is_typing(&self) -> bool {
        crate::interface::gui::is_typing(&self.shared)
    }

    /// What scripts asked the mouse to do: `UserInputService.MouseBehavior`. The host
    /// locks or frees the pointer to match.
    pub fn mouse_behavior(&self) -> MouseBehavior {
        input::mouse_behavior(&self.shared)
    }

    /// Whether scripts want the pointer shown: `UserInputService.MouseIconEnabled`.
    pub fn mouse_icon_enabled(&self) -> bool {
        input::mouse_icon_enabled(&self.shared)
    }

    /// The image scripts want as the mouse pointer: `UserInputService.MouseIcon`. Empty
    /// for the usual pointer.
    pub fn mouse_icon(&self) -> String {
        input::mouse_icon(&self.shared)
    }

    /// What changed of how hard the gamepads' motors are to run since this was last asked.
    pub fn take_rumble(&self) -> Vec<placewright_core::input::Rumble> {
        crate::interface::haptics::take(&self.shared)
    }

    /// Tells scripts the size of what the host draws into, in pixels: the current
    /// camera's `ViewportSize`. If the workspace has no current camera, its first
    /// `Camera` becomes the current one, or a new one is made. The property's change
    /// signals are delivered at the next resumption point.
    pub fn set_viewport_size(&self, size: [f32; 2]) {
        camera::set_viewport_size(&self.shared, size);
    }

    /// The current camera as the host draws it: `Workspace.CurrentCamera` with its
    /// `CFrame` and `FieldOfView`. `None` if the workspace has no current camera.
    pub fn camera(&self) -> Option<CameraView> {
        camera::view(&self.shared)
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

fn output_function(
    lua: &Lua,
    shared: &Rc<Shared>,
    name: &'static str,
    level: OutputLevel,
) -> mlua::Result<Function> {
    let shared = shared.clone();
    guard(lua, name, move |_, args| {
        // `tostring` may run a script's `__tostring`, which may print.
        let Some(_nested) = shared.enter() else {
            return fail(format!("{name} is nested too deeply"));
        };
        let mut line = String::new();
        for (index, value) in args.all().iter().enumerate() {
            if index > 0 {
                line.push(' ');
            }
            let text: Variadic<LuaValue> = shared.tostring.call(value)?;
            match text.first() {
                Some(LuaValue::String(text)) => line.push_str(&text.to_string_lossy()),
                _ => line.push_str(value.type_name()),
            }
        }
        shared.emit(level, &line);
        Ok(())
    })
}
