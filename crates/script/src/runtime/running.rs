//! Which script a thread, a function or a connection belongs to, so that a script can
//! be stopped: its threads are never resumed again and its connections end.
//!
//! A function belongs to the script whose code it is in, known by its environment. A
//! thread belongs to the script of the function it was started with, or else to the
//! script that was running when it first waited. A `ModuleScript` owns what its own code
//! starts in the same way, but is never stopped: it is shared by whoever required it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, Table, Thread, Value as LuaValue, Variadic};
use placewright_core::{ConnectionId, InstanceId};

use crate::runtime::Shared;

/// One run of one script, from its start until it is stopped. Never reused.
pub(crate) type RunId = i64;

/// How many connections a run holds before those that have ended are looked for.
const FEW_CONNECTIONS: usize = 32;

struct Run {
    /// The script or module, or `None` for a chunk of source the host ran.
    script: Option<InstanceId>,
    /// Whether it ends with its script. A module's run never ends.
    stops: bool,
    connections: Vec<ConnectionId>,
    /// How many connections there may be before the ended ones are dropped.
    room: usize,
}

/// Every run that has not been stopped.
pub(crate) struct Running {
    runs: RefCell<HashMap<RunId, Run>>,
    /// The run of each script that is not a module.
    by_script: RefCell<HashMap<InstanceId, RunId>>,
    last: Cell<RunId>,
    /// The run of each thread and of each environment, keyed weakly by it.
    owners: Table,
    /// The run whose thread the host is resuming.
    current: Cell<Option<RunId>>,
}

impl Running {
    pub(crate) fn new(lua: &Lua) -> mlua::Result<Running> {
        let owners = lua.create_table()?;
        let meta = lua.create_table()?;
        meta.raw_set("__mode", "k")?;
        owners.set_metatable(Some(meta))?;
        Ok(Running {
            runs: RefCell::default(),
            by_script: RefCell::default(),
            last: Cell::new(0),
            owners,
            current: Cell::new(None),
        })
    }

    /// Whether the script runs now: it was started and has not been stopped since. One
    /// whose code has ended still counts.
    pub(crate) fn is_running(&self, script: InstanceId) -> bool {
        self.by_script.borrow().contains_key(&script)
    }

    /// Begins a run of code that has the environment `env`: of a script, which `stops`, of
    /// a module, or of a chunk of source that is no instance's.
    pub(crate) fn begin(
        &self,
        env: &Table,
        script: Option<InstanceId>,
        stops: bool,
    ) -> mlua::Result<RunId> {
        let run = self.last.get() + 1;
        self.last.set(run);
        self.runs.borrow_mut().insert(
            run,
            Run {
                script,
                stops,
                connections: Vec::new(),
                room: FEW_CONNECTIONS,
            },
        );
        if let Some(script) = script.filter(|_| stops) {
            self.by_script.borrow_mut().insert(script, run);
        }
        self.owners.raw_set(env, run)?;
        Ok(run)
    }

    /// The script or module whose code has the environment.
    pub(crate) fn script_in(&self, env: &Table) -> Option<InstanceId> {
        let run: RunId = self.owners.raw_get(env).ok().flatten()?;
        self.runs.borrow().get(&run)?.script
    }

    /// The script or module whose code runs now.
    pub(crate) fn current_script(&self) -> Option<InstanceId> {
        self.runs.borrow().get(&self.current.get()?)?.script
    }

    fn known(&self, thread: &Thread) -> Option<RunId> {
        self.owners.raw_get(thread).ok().flatten()
    }

    /// The run a function belongs to: that of the script its code is in, or for one that
    /// is no script's code, such as `print`, the one that runs now.
    pub(crate) fn of_function(&self, function: &Function) -> Option<RunId> {
        let own = function
            .environment()
            .and_then(|env| self.owners.raw_get(env).ok().flatten());
        own.or(self.current.get())
    }

    /// Makes a thread belong to a run.
    pub(crate) fn own(&self, thread: &Thread, run: Option<RunId>) {
        if let Some(run) = run {
            // Fails only when memory runs out.
            let _ = self.owners.raw_set(thread, run);
        }
    }

    /// Makes a thread that belongs to no run belong to the one that runs now.
    pub(crate) fn adopt(&self, thread: &Thread) {
        let current = self.current.get();
        if current.is_some() && self.known(thread).is_none() {
            self.own(thread, current);
        }
    }
}

impl Shared {
    /// Whether a run was stopped, or its script has been destroyed and is about to be.
    pub(crate) fn is_stopped(&self, run: RunId) -> bool {
        let runs = self.running.runs.borrow();
        let Some(run) = runs.get(&run) else {
            return true;
        };
        run.stops
            && run
                .script
                .is_some_and(|script| self.model.borrow().is_destroyed(script) != Ok(false))
    }

    /// Runs `resume` for a thread with its script as the one that runs now. If the
    /// script was stopped the thread is closed instead and `None` is given. A thread
    /// that yields after its script was stopped is closed too.
    pub(crate) fn as_its_script<R>(
        &self,
        thread: &Thread,
        resume: impl FnOnce() -> R,
    ) -> Option<R> {
        let running = &self.running;
        let run = running.known(thread).or(running.current.get());
        if run.is_some_and(|run| self.is_stopped(run)) {
            self.close_thread(thread);
            return None;
        }
        let before = running.current.replace(run);
        let result = resume();
        running.current.set(before);
        if thread.status() == ThreadStatus::Resumable && run.is_some_and(|run| self.is_stopped(run))
        {
            self.unschedule(thread);
            self.close_thread(thread);
        }
        Some(result)
    }

    fn close_thread(&self, thread: &Thread) {
        // Fails for a thread that is running, which is left to end by itself.
        let _ = self.close.call::<Variadic<LuaValue>>(thread);
    }

    /// Ends a connection with the run it was made for.
    pub(crate) fn own_connection(&self, run: Option<RunId>, connection: ConnectionId) {
        let mut runs = self.running.runs.borrow_mut();
        let Some(run) = run.and_then(|run| runs.get_mut(&run)) else {
            return;
        };
        run.connections.push(connection);
        if run.connections.len() > run.room {
            let model = self.model.borrow();
            run.connections.retain(|c| model.is_connected(*c));
            run.room = (run.connections.len() * 2).max(FEW_CONNECTIONS);
        }
    }

    /// Stops a script: ends its connections and takes its threads out of the scheduler.
    /// A thread that is running goes on until it yields. Returns whether it ran.
    pub(crate) fn stop_script(&self, script: InstanceId) -> bool {
        let Some(id) = self.running.by_script.borrow_mut().remove(&script) else {
            return false;
        };
        let run = self.running.runs.borrow_mut().remove(&id);
        for connection in run.into_iter().flat_map(|run| run.connections) {
            self.model.borrow_mut().disconnect(connection);
        }
        self.unschedule_run(id);
        true
    }

    /// The run a scheduled thread is counted to.
    pub(crate) fn run_of_thread(&self, thread: &Thread) -> Option<RunId> {
        self.running.known(thread)
    }

    /// The thread that runs now, about to wait: it is given an owner if it has none, as
    /// a coroutine a script made itself has not.
    pub(crate) fn waiting_thread(self: &Rc<Self>, lua: &Lua) -> Thread {
        let thread = lua.current_thread();
        self.running.adopt(&thread);
        thread
    }
}
