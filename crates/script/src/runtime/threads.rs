//! Threads: loading a chunk into one, resuming it, handing it to the scheduler and taking
//! it out, and what follows its end.

use std::rc::Rc;

use mlua::chunk::ChunkMode;
use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::scheduler::{Scheduler, TaskHandle};
use placewright_core::{InstanceId, Value};

use crate::direct::pace;
use crate::runtime::call::error_message;
use crate::runtime::running::RunId;
use crate::runtime::sandbox::SHARED_TABLES;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::turns::By;
use crate::runtime::{actors, compiler, require, Code, Optimised, Shared};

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
        let run = self.run_of_thread(thread);
        self.resume_for(thread, run, args, By::Host, &mut |_| {})
    }

    /// The same for the thread of a module that a script requires.
    pub(super) fn resume_module(&self, thread: &Thread) -> Outcome {
        let run = self.run_of_thread(thread);
        self.resume_for(thread, run, Vec::new(), By::Asker, &mut |_| {})
    }

    /// The same for a thread that a script spawns.
    pub(super) fn resume_spawned(&self, thread: &Thread, args: Vec<LuaValue>) -> Outcome {
        let run = self.run_of_thread(thread);
        self.resume_for(thread, run, args, By::Spawner, &mut |_| {})
    }

    /// Resumes a thread made just now for a function of a run. Most end in this one
    /// resume, so the thread is noted as the run's only if it does not.
    fn resume_new(
        &self,
        thread: &Thread,
        run: Option<RunId>,
        args: Vec<LuaValue>,
        by: By,
        returned: &mut dyn FnMut(&MultiValue),
    ) {
        if self.resume_for(thread, run, args, by, returned) == Outcome::Suspended {
            self.running.own(thread, run);
        }
    }

    /// Resumes a thread that belongs to `run`, and shows `returned` what it gives when it
    /// ends well.
    fn resume_for(
        &self,
        thread: &Thread,
        run: Option<RunId>,
        args: Vec<LuaValue>,
        by: By,
        returned: &mut dyn FnMut(&MultiValue),
    ) -> Outcome {
        if thread.status() != ThreadStatus::Resumable {
            return Outcome::Finished;
        }
        if by == By::Host && self.turn_is_over() {
            self.running.own(thread, run);
            let thread = thread.clone();
            self.turns.put_off(move |shared, _| {
                shared.resume(&thread, args);
            });
            return Outcome::Suspended;
        }
        let lua = self.lua.try_upgrade();
        let stops_at = lua.and_then(|lua| self.stops_at(&lua, by));
        if by == By::Asker && stops_at.is_some() && self.time_is_up() {
            self.turns.stop(thread, self.watchdog.ran());
            return Outcome::Suspended;
        }
        self.begins();
        let Some(nested) = self.enter() else {
            self.running.own(thread, run);
            let task = Task::Thread {
                thread: thread.clone(),
                args,
                resume: ResumeWith::Args,
                parallel: self.parallel.is_now(),
            };
            self.schedule(task, |scheduler, task| scheduler.defer(task));
            return Outcome::Suspended;
        };
        let ran = self.as_its_script(thread, run, || {
            // Only the listeners themselves are refused, not what a resumed thread does.
            let refusing = self.refusing.replace(false);
            let (result, stopped) = pace::stopping(thread, stops_at, || {
                thread.resume::<MultiValue>(MultiValue::from_vec(args))
            });
            if stopped {
                self.turns.stop(thread, self.watchdog.ran());
            } else if self.turns.is_behind() {
                pace::go_on();
            }
            if by == By::Spawner && stops_at.is_some() && self.turns.is_behind() {
                pace::hold();
            }
            self.refusing.set(refusing);
            if result.is_err() {
                self.keep_locals(thread);
            }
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
        self.ending(nested, || require::thread_ran(self, thread, result.ok()));
        outcome
    }

    /// Hands the locals of a thread that has failed to the functions made in it, which go
    /// on using them. `mlua` leaves the thread as if it had none, so the next collection
    /// of garbage would clear them. It has to come before anything else is made.
    fn keep_locals(&self, thread: &Thread) {
        if thread.status() == ThreadStatus::Error {
            let _ = self.close.call::<MultiValue>(thread);
        }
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
        self.call_by(lua, run, function, args, By::Host);
    }

    /// The same, up to the end of the function or where it waits, though the host's turn
    /// may be over by then: for who needs what it does at once.
    pub(crate) fn call_at_once(
        &self,
        lua: &Lua,
        run: Option<RunId>,
        function: &Function,
        args: &[Value],
    ) {
        self.call_by(lua, run, function, args, By::Caller);
    }

    fn call_by(&self, lua: &Lua, run: Option<RunId>, function: &Function, args: &[Value], by: By) {
        if run.is_some_and(|run| self.is_stopped(run)) {
            return;
        }
        let started = (|| {
            let to = self.running.actor_of(run);
            let args = crate::remote::carry::expand(self, lua, args, to)?;
            Ok((lua.create_thread(function.clone())?, args))
        })();
        match started {
            Ok((thread, args)) => self.resume_new(&thread, run, args, by, &mut |_| {}),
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
            let to = self.running.actor_of(run);
            let args = crate::remote::carry::expand(self, &lua, args, to)?;
            Ok((lua.create_thread(function.clone())?, args))
        })();
        match started {
            Ok((thread, args)) => {
                let mut given = None;
                self.resume_new(&thread, run, args, By::Caller, &mut |values| {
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
        self.parallel.forget(thread);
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
        if self.turn_is_over() {
            let later = move |shared: &Rc<Self>, _: &Lua| shared.run_task(task, waited);
            return self.turns.put_off(later);
        }
        if let Some(address) = task.thread_address() {
            self.scheduled.borrow_mut().remove(&address);
        }
        match task {
            Task::Thread {
                thread,
                args,
                resume,
                parallel,
            } => {
                let args = match resume {
                    ResumeWith::Args => args,
                    ResumeWith::Waited => vec![LuaValue::Number(waited)],
                    ResumeWith::WaitedAndTime => {
                        let now = self.scheduler.borrow().time();
                        vec![LuaValue::Number(waited), LuaValue::Number(now)]
                    }
                };
                if parallel {
                    self.parallel.resume_later(thread, args);
                } else {
                    self.resume(&thread, args);
                }
            }
            Task::Host(action) => action(self),
        }
    }

    /// A new environment for one chunk: its own globals over those of every script, with
    /// the tables its `Actor`'s scripts share and `script` set if the chunk belongs to an instance.
    fn environment(
        &self,
        lua: &Lua,
        script: Option<InstanceId>,
        actor: Option<InstanceId>,
    ) -> mlua::Result<Table> {
        let env = lua.create_table()?;
        if let Some(id) = script {
            env.raw_set("script", self.instance(lua, id)?)?;
        }
        for (name, table) in SHARED_TABLES.into_iter().zip(self.shared_by(lua, actor)?) {
            env.raw_set(name, table)?;
        }
        let meta = lua.create_table()?;
        meta.raw_set("__index", &self.base_env)?;
        meta.raw_set("__metatable", "The metatable is locked")?;
        meta.set_readonly(true);
        env.set_metatable(Some(meta))?;
        // Nothing but its own code writes to it, until a script takes hold of it with
        // `getfenv`: Luau then reads what the globals hold once, and calls its own
        // functions straight.
        env.set_safeenv(true);
        Ok(env)
    }

    /// Compiles a chunk, or loads its bytecode, into a function of the environment, or of the
    /// globals, and has it made into the processor's own code.
    pub(super) fn function_of(
        &self,
        lua: &Lua,
        chunk_name: &str,
        code: &Code,
        env: Option<Table>,
    ) -> mlua::Result<Function> {
        let (chunk, bytecode) = match code {
            Code::Bytecode(bytes) => (lua.load(&bytes[..]), Some(Rc::clone(bytes))),
            Code::Text(source) => {
                let named = self.debugs.get().is_some();
                match compiler(Optimised::ToDebug, named).compile(source) {
                    Ok(bytes) => (lua.load(bytes.clone()), Some(bytes.into())),
                    // Luau says what is wrong with it, and where, as it is loaded.
                    Err(_) => (lua.load(source.as_str()), None),
                }
            }
        };
        let mode = match bytecode {
            Some(_) => ChunkMode::Binary,
            None => ChunkMode::Text,
        };
        let mut chunk = chunk.set_mode(mode).set_name(format!("={chunk_name}"));
        if let Some(env) = env {
            chunk = chunk.set_environment(env);
        }
        let function = chunk.into_function()?;
        if let Some(bytecode) = bytecode {
            self.native.loaded(lua, &function, &bytecode);
        }
        if let (Some(debugs), Code::Text(source)) = (self.debugs.get(), code) {
            debugs.loaded(lua, chunk_name, source, &function);
        }
        Ok(function)
    }

    /// Compiles a chunk, or loads its bytecode, into a new thread. `stops` says that it
    /// is a script's, which ends with the script.
    pub(crate) fn load(
        &self,
        lua: &Lua,
        chunk_name: &str,
        code: &Code,
        script: Option<InstanceId>,
        actor: Option<InstanceId>,
        stops: bool,
    ) -> mlua::Result<Thread> {
        let env = self.environment(lua, script, actor)?;
        let run = self.running.begin(&env, script, actor, stops)?;
        let function = self.function_of(lua, chunk_name, code, Some(env))?;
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
        let actor = script.and_then(|script| actors::above(&self.model.borrow(), script));
        match self.load(lua, chunk_name, code, script, actor, script.is_some()) {
            Ok(thread) => self.resume(&thread, Vec::new()),
            Err(error) => {
                self.report(&error);
                Outcome::Failed
            }
        }
    }
}
