//! The runtime a host drives: one Luau state over one `DataModel`.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use mlua::chunk::ChunkMode;
use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, MultiValue, Table, Thread, Value as LuaValue};
use mlua::{Variadic, VmState, WeakLua};
use placewright_core::scheduler::{run_resumption_point, run_step, Deferred, Due, DueKind};
use placewright_core::scheduler::{Scheduler, StepHost, StepReport, TaskHandle};
use placewright_core::{DataModel, InstanceId, Signal, Value};

use crate::call::{error_message, fail, guard};
use crate::instance::{self, InstanceRef};
use crate::require::Module;
use crate::task::{ResumeWith, Task};
use crate::values::{self, EnumRef};
use crate::{sandbox, signal, task};

/// The name the glue chunk has in tracebacks. Its lines are left out of reports.
const GLUE_NAME: &str = "[placewright]";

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
    base_env: Table,
    pub(crate) tostring: Function,
    pub(crate) close: Function,
    /// The instance methods made by the glue.
    pub(crate) methods: OnceCell<Table>,
    /// Instance userdata by number, held weakly.
    instance_cache: Table,
    instance_keys: RefCell<HashMap<InstanceId, usize>>,
    pub(crate) modules: RefCell<HashMap<InstanceId, Module>>,
    /// Scheduled threads by address, for `task.cancel`.
    scheduled: RefCell<HashMap<usize, TaskHandle>>,
    pub(crate) flush_depth: Cell<u32>,
    native_depth: Cell<u32>,
    /// Set while events are dropped at the re-entrancy limit: a listener that is a
    /// script function then reports the drop instead of running.
    pub(crate) refusing: Cell<bool>,
    watchdog: Watchdog,
}

impl Shared {
    /// Sends a message to the sink.
    pub(crate) fn emit(&self, level: OutputLevel, text: &str) {
        self.sink.output(level, text);
    }

    /// Reports an uncaught error with its traceback.
    pub(crate) fn report(&self, error: &mlua::Error) {
        let mut message = error_message(error);
        if message == TIMEOUT_MESSAGE {
            if let Some(trace) = self.watchdog.trace.take() {
                message = trace;
            }
        }
        self.emit(OutputLevel::Error, &clean_traceback(&message));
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
        // Only the listeners themselves are refused, not what a resumed thread does.
        let refusing = self.refusing.replace(false);
        let result = thread.resume::<MultiValue>(MultiValue::from_vec(args));
        self.refusing.set(refusing);
        match result {
            Ok(_) if thread.status() == ThreadStatus::Resumable => Outcome::Suspended,
            Ok(_) => Outcome::Finished,
            Err(error) => {
                self.report(&error);
                Outcome::Failed
            }
        }
    }

    /// Calls a function in a new thread, as a listener is called.
    pub(crate) fn call_in_thread(&self, lua: &Lua, function: &Function, args: &[Value]) {
        let started = (|| {
            let args = args
                .iter()
                .map(|value| self.to_lua(lua, value))
                .collect::<mlua::Result<Vec<_>>>()?;
            Ok((lua.create_thread(function.clone())?, args))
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
        let address = task.thread_address();
        let handle = place(&mut self.scheduler.borrow_mut(), task);
        if let Some(address) = address {
            // A thread is scheduled once: a newer entry replaces an older one.
            if let Some(old) = self.scheduled.borrow_mut().insert(address, handle) {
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
        if let Some(handle) = handle {
            self.scheduler.borrow_mut().cancel(handle);
        }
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

    /// Compiles a chunk into a new thread. Only source text is accepted.
    pub(crate) fn load(
        &self,
        lua: &Lua,
        chunk_name: &str,
        source: &str,
        script: Option<InstanceId>,
    ) -> mlua::Result<Thread> {
        let env = self.environment(lua, script)?;
        let function = lua
            .load(source)
            .set_name(format!("={chunk_name}"))
            .set_mode(ChunkMode::Text)
            .set_environment(env)
            .into_function()?;
        lua.create_thread(function)
    }

    fn start(
        &self,
        lua: &Lua,
        chunk_name: &str,
        source: &str,
        script: Option<InstanceId>,
    ) -> Outcome {
        match self.load(lua, chunk_name, source, script) {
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
    lua: Lua,
    shared: Rc<Shared>,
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
            methods: OnceCell::new(),
            instance_cache: cache,
            instance_keys: RefCell::new(HashMap::new()),
            modules: RefCell::new(HashMap::new()),
            scheduled: RefCell::new(HashMap::new()),
            flush_depth: Cell::new(0),
            native_depth: Cell::new(0),
            refusing: Cell::new(false),
            watchdog: Watchdog::new(),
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
        signal::register(&lua, &shared, &raw)?;
        task::register(&lua, &shared, &raw)?;
        values::register(&lua, &shared, &raw, &libraries)?;
        sandbox::register_os(&lua, &shared, &libraries)?;
        crate::require::register(&lua, &shared, &raw)?;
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
            .call(raw)?;
        lua.set_named_registry_value(crate::META_KEY, glue.raw_get::<Table>("meta")?)?;
        let _ = shared.methods.set(glue.raw_get("methods")?);
        for pair in glue
            .raw_get::<Table>("globals")?
            .pairs::<LuaValue, LuaValue>()
        {
            let (name, value) = pair?;
            globals.raw_set(name, value)?;
        }
        values::add_constants(&lua, &globals)?;

        let (root, workspace) = {
            let mut model = shared.model.borrow_mut();
            (model.root(), model.create_service("Workspace").ok())
        };
        globals.raw_set("game", shared.instance(&lua, root)?)?;
        if let Some(workspace) = workspace {
            globals.raw_set("workspace", shared.instance(&lua, workspace)?)?;
        }
        globals.raw_set("Enum", lua.create_userdata(EnumRef(None))?)?;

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
        let outcome = self.shared.start(&self.lua, chunk_name, source, None);
        self.resumption_point();
        outcome
    }

    /// Starts every enabled `Script` under `Workspace` and `ServerScriptService`, each
    /// in its own thread with `script` set and its full name as chunk name. Returns
    /// how many were started. `LocalScript`s, and scripts whose `RunContext` is the
    /// client or a plugin, do not run. A resumption point follows the last script.
    pub fn start_scripts(&self) -> usize {
        let scripts: Vec<(InstanceId, String, String)> = {
            let model = self.shared.model.borrow();
            ["Workspace", "ServerScriptService"]
                .into_iter()
                .filter_map(|service| model.service(service))
                .flat_map(|service| model.descendants(service).unwrap_or_default())
                .filter(|&id| instance::runs_on_start(&model, id))
                .map(|id| {
                    let name = model.full_name(id).unwrap_or_default();
                    (id, name, instance::source_of(&model, id))
                })
                .collect()
        };
        let mut started = 0;
        for (id, name, source) in &scripts {
            // An earlier script may have destroyed or moved this one.
            let still_there = {
                let model = self.shared.model.borrow();
                model.parent(*id).is_ok_and(|parent| parent.is_some())
            };
            if still_there {
                self.shared.start(&self.lua, name, source, Some(*id));
                started += 1;
            }
        }
        self.resumption_point();
        started
    }

    /// Runs deferred threads and deferred signals until none are left.
    fn resumption_point(&self) {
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

    /// Runs one scheduler step: advances time by `dt` seconds, resumes the threads
    /// that are due, runs deferred threads and signals, fires the per-step signals of
    /// `RunService`, and runs deferred threads and signals again.
    pub fn step(&self, dt: f64) -> StepReport {
        let mut host = StepDriver {
            shared: &self.shared,
        };
        let report = run_step(&self.shared.scheduler, &mut host, dt);
        self.report_limit(&report);
        report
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

    /// True when no task is scheduled and no signal is queued: further steps do
    /// nothing unless a per-step signal has a listener.
    pub fn is_idle(&self) -> bool {
        self.shared.scheduler.borrow().is_idle() && !self.shared.model.borrow().has_pending()
    }
}

struct StepDriver<'a> {
    shared: &'a Rc<Shared>,
}

impl StepHost<Task> for StepDriver<'_> {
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
        let Some(run_service) = run_service else {
            return;
        };
        let now = self.shared.scheduler.borrow().time();
        let dt = Value::Number(dt);
        let moments: [(&str, &[Value]); 4] = [
            ("PreSimulation", std::slice::from_ref(&dt)),
            ("Stepped", &[Value::Number(now), dt.clone()]),
            ("PostSimulation", std::slice::from_ref(&dt)),
            ("Heartbeat", std::slice::from_ref(&dt)),
        ];
        for (name, args) in moments {
            let fired =
                self.shared
                    .model
                    .borrow_mut()
                    .fire(run_service, &Signal::named(name), args);
            if fired.is_ok() {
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
