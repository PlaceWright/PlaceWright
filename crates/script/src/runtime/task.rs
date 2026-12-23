//! The `task` library and the legacy `wait`, over the core's scheduler.

use std::rc::Rc;

use mlua::thread::ThreadStatus;
use mlua::{Lua, Table, Thread, Value as LuaValue, Variadic};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;

/// The shortest time the legacy `wait` waits, in seconds.
const LEGACY_WAIT_MINIMUM: f64 = 1.0 / 30.0;

/// What a scheduled thread is resumed with.
pub(crate) enum ResumeWith {
    /// The arguments stored with it.
    Args,
    /// The seconds it waited, as `task.wait` returns.
    Waited,
    /// The seconds it waited and the current time, as the legacy `wait` returns.
    WaitedAndTime,
}

/// Work of the runtime itself that the scheduler holds.
pub(crate) type HostAction = Box<dyn FnOnce(&Rc<Shared>)>;

/// One unit of work in the scheduler.
pub(crate) enum Task {
    /// A thread to resume.
    Thread {
        /// The thread.
        thread: Thread,
        /// What it is resumed with when `resume` is `Args`.
        args: Vec<LuaValue>,
        /// Which values to resume it with.
        resume: ResumeWith,
    },
    /// Work of the runtime itself, such as a timeout.
    Host(HostAction),
}

impl Task {
    /// The address of the task's thread, which identifies it while it is scheduled.
    pub(crate) fn thread_address(&self) -> Option<usize> {
        match self {
            Task::Thread { thread, .. } => Some(thread.to_pointer() as usize),
            Task::Host(_) => None,
        }
    }
}

impl Shared {
    /// The thread an argument names, or a new one for a function, with its script as its
    /// owner.
    fn thread_to_start(&self, lua: &Lua, args: &Args, index: usize) -> mlua::Result<Thread> {
        let thread = args.thread_or_function(lua, index)?;
        match args.get(index) {
            LuaValue::Function(function) => {
                self.running
                    .own(&thread, self.running.of_function(function));
            }
            _ => self.running.adopt(&thread),
        }
        Ok(thread)
    }
}

/// Adds the task functions to the table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    // The two waits schedule the calling thread; the glue then yields it.
    let wait = |name, resume: fn() -> ResumeWith, minimum: f64| {
        let s = shared.clone();
        guard(lua, name, move |lua, args| {
            let seconds = args.number_or(0, 0.0)?.max(minimum);
            let task = Task::Thread {
                thread: lua.current_thread(),
                args: Vec::new(),
                resume: resume(),
            };
            s.schedule(task, |scheduler, task| scheduler.wait(seconds, task));
            Ok(())
        })
    };
    raw.raw_set("task_wait", wait("wait", || ResumeWith::Waited, 0.0)?)?;
    raw.raw_set(
        "legacy_wait",
        wait("wait", || ResumeWith::WaitedAndTime, LEGACY_WAIT_MINIMUM)?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "spawn",
        guard(lua, "spawn", move |lua, args| {
            let thread = s.thread_to_start(lua, &args, 0)?;
            s.unschedule(&thread);
            s.resume(&thread, args.rest(1));
            Ok(thread)
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "defer",
        guard(lua, "defer", move |lua, args| {
            let thread = s.thread_to_start(lua, &args, 0)?;
            s.unschedule(&thread);
            let task = Task::Thread {
                thread: thread.clone(),
                args: args.rest(1),
                resume: ResumeWith::Args,
            };
            s.schedule(task, |scheduler, task| scheduler.defer(task));
            Ok(thread)
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "delay",
        guard(lua, "delay", move |lua, args| {
            let seconds = args.number_or(0, 0.0)?;
            let thread = s.thread_to_start(lua, &args, 1)?;
            s.unschedule(&thread);
            let task = Task::Thread {
                thread: thread.clone(),
                args: args.rest(2),
                resume: ResumeWith::Args,
            };
            s.schedule(task, |scheduler, task| scheduler.delay(seconds, task));
            Ok(thread)
        })?,
    )?;

    let s = shared.clone();
    raw.raw_set(
        "cancel",
        guard(lua, "cancel", move |_, args| {
            let thread = args.thread(0)?;
            s.unschedule(&thread);
            match thread.status() {
                ThreadStatus::Resumable => {
                    // Closing the thread also stops a later event from resuming it.
                    s.close.call::<Variadic<LuaValue>>(&thread)?;
                    s.finish_cancelled(&thread);
                    Ok(())
                }
                ThreadStatus::Running | ThreadStatus::Normal => {
                    fail("cannot cancel thread: it is running")
                }
                ThreadStatus::Finished | ThreadStatus::Error => Ok(()),
            }
        })?,
    )
}
