//! Threads: loading a chunk into one, resuming it, handing it to the scheduler and taking
//! it out, and what follows its end.

use std::rc::Rc;

use mlua::chunk::ChunkMode;
use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::scheduler::{Scheduler, TaskHandle};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::error_message;
use crate::runtime::running::RunId;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::{require, Code, Shared};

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

impl Shared {
    /// Resumes a thread if it can be resumed, and reports an error it raises. A
    /// resume nested too deep on the native stack is put off to the next resumption
    /// point.
    pub(crate) fn resume(&self, thread: &Thread, args: Vec<LuaValue>) -> Outcome {
        self.resume_for(thread, args, &mut |_| {})
    }

    /// The same, and shows `returned` what the thread gives when it ends well.
    fn resume_for(
        &self,
        thread: &Thread,
        args: Vec<LuaValue>,
        returned: &mut dyn FnMut(&MultiValue),
    ) -> Outcome {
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
        if let Ok(values) = &result {
            returned(values);
        }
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

    /// Calls a function a script gave the engine to ask something of, and gives what it
    /// returned. None if it failed, which is reported, if it waits, as nothing here waits
    /// for it, or if its script was stopped.
    pub(crate) fn ask_of_run(
        &self,
        run: Option<RunId>,
        function: &Function,
        args: &[Value],
    ) -> Option<Vec<LuaValue>> {
        let lua = self.lua.try_upgrade()?;
        if run.is_some_and(|run| self.is_stopped(run)) {
            return None;
        }
        let started = (|| {
            let args = crate::remote::carry::expand(self, &lua, args)?;
            let thread = lua.create_thread(function.clone())?;
            self.running.own(&thread, run);
            Ok((thread, args))
        })();
        match started {
            Ok((thread, args)) => {
                let mut given = None;
                self.resume_for(&thread, args, &mut |values| {
                    given = Some(values.iter().cloned().collect());
                });
                given
            }
            Err(error) => {
                self.report(&error);
                None
            }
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
    pub(super) fn unschedule_run(&self, run: RunId) {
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
    pub(super) fn run_task(self: &Rc<Self>, task: Task, waited: f64) {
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
