//! A function a script gave the engine to be asked something with, whenever the engine
//! wants to know: what a drag may do, how a message looks.

use std::rc::{Rc, Weak};

use mlua::{Function, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{cannot_cast, instance_of, missing, Args};
use crate::runtime::running::RunId;
use crate::runtime::Shared;

pub(crate) struct Given {
    shared: Weak<Shared>,
    function: Function,
    run: Option<RunId>,
}

impl Given {
    pub(crate) fn new(shared: &Rc<Shared>, function: Function) -> Given {
        Given {
            shared: Rc::downgrade(shared),
            run: shared.running.of_function(&function),
            function,
        }
    }

    /// The function that is the argument at `index` of a method.
    pub(crate) fn from_args(shared: &Rc<Shared>, args: &Args, index: usize) -> mlua::Result<Given> {
        match args.get(index) {
            LuaValue::Function(function) => Ok(Given::new(shared, function.clone())),
            LuaValue::Nil => missing(index),
            given => cannot_cast(given, "Function"),
        }
    }

    /// Whether the script that gave it was stopped, so that it says nothing any more.
    pub(crate) fn is_over(&self) -> bool {
        self.shared
            .upgrade()
            .is_none_or(|shared| self.run.is_some_and(|run| shared.is_stopped(run)))
    }

    /// The first thing it returns, nil for nothing. None if it failed, which is reported,
    /// if it waited, or if its script was stopped.
    pub(crate) fn ask(&self, args: &[Value]) -> Option<LuaValue> {
        let given = self
            .shared
            .upgrade()?
            .ask_of_run(self.run, &self.function, args)?;
        Some(given.into_iter().next().unwrap_or(LuaValue::Nil))
    }

    /// The instance it returns, if it returns one.
    pub(crate) fn ask_instance(&self, args: &[Value]) -> Option<InstanceId> {
        instance_of(&self.ask(args)?)
    }

    /// Whether what it returns counts as true.
    pub(crate) fn ask_whether(&self, args: &[Value]) -> bool {
        let given = self.ask(args);
        given.is_some_and(|given| !matches!(given, LuaValue::Nil | LuaValue::Boolean(false)))
    }
}
