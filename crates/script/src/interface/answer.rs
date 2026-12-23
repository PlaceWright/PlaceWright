//! Calling a script's function to hear what it says at once.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use mlua::{Function, Lua, Value as LuaValue};
use placewright_core::Value;

use crate::runtime::{Shared, GLUE_NAME};

/// What the function called last gave.
#[derive(Default)]
pub(super) struct Answers {
    given: Rc<RefCell<Option<LuaValue>>>,
    /// Makes a function that calls another and keeps what it gives.
    wrap: OnceCell<Function>,
}

impl Answers {
    pub(super) fn prepare(&self, lua: &Lua) -> mlua::Result<()> {
        let given = self.given.clone();
        let keep = lua.create_function(move |_, value: LuaValue| {
            *given.borrow_mut() = Some(value);
            Ok(())
        })?;
        let wrap = lua
            .load("local keep = ... return function(f) return function(...) keep((f(...))) end end")
            .set_name(format!("={GLUE_NAME}"))
            .call::<Function>(keep)?;
        let _ = self.wrap.set(wrap);
        Ok(())
    }

    /// Calls a script's function in a thread of its own, and returns what it gave: none
    /// if it waits, fails or was stopped.
    pub(super) fn ask(
        &self,
        shared: &Shared,
        lua: &Lua,
        function: &Function,
        args: &[Value],
    ) -> Option<LuaValue> {
        let run = shared.running.of_function(function);
        let wrapped = match self.wrap.get()?.call::<Function>(function) {
            Ok(wrapped) => wrapped,
            Err(error) => {
                shared.report(&error);
                return None;
            }
        };
        self.given.replace(None);
        shared.call_of_run(lua, run, &wrapped, args);
        self.given.take()
    }
}
