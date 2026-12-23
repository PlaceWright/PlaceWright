//! How host functions are exposed to the glue: arguments, and failure as a value.

use std::cell::Cell;

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::InstanceId;

use crate::instance::InstanceRef;
use crate::values::script_type_name;

/// A failure with a message for the script.
pub(crate) fn fail<T>(message: impl Into<String>) -> mlua::Result<T> {
    Err(mlua::Error::RuntimeError(message.into()))
}

/// The message of an error, without the wrapping `mlua` adds.
pub(crate) fn error_message(error: &mlua::Error) -> String {
    match error {
        mlua::Error::RuntimeError(message) => message.clone(),
        mlua::Error::SyntaxError { message, .. } => message.clone(),
        mlua::Error::CallbackError { cause, .. } => error_message(cause),
        mlua::Error::WithContext { cause, .. } => error_message(cause),
        other => other.to_string(),
    }
}

/// The arguments of one call of the host function `name`.
pub(crate) struct Args {
    values: Vec<LuaValue>,
    name: &'static str,
    /// Set once the call is known to be a method call on an instance.
    method: Cell<bool>,
}

impl Args {
    /// The argument at `index`, counted from zero; nil if there is none.
    pub(crate) fn get(&self, index: usize) -> &LuaValue {
        self.values.get(index).unwrap_or(&LuaValue::Nil)
    }

    /// The arguments from `index` on.
    pub(crate) fn rest(&self, index: usize) -> Vec<LuaValue> {
        self.values.get(index..).unwrap_or_default().to_vec()
    }

    /// Every argument.
    pub(crate) fn all(&self) -> &[LuaValue] {
        &self.values
    }

    /// Fails because the argument at `index` is not what was expected.
    pub(crate) fn bad<T>(&self, index: usize, expected: &str) -> mlua::Result<T> {
        let value = self.get(index);
        if self.method.get() && value.is_nil() {
            // A method's arguments are counted without the instance.
            fail(format!("Argument {index} missing or nil"))
        } else if index >= self.values.len() {
            fail(format!(
                "missing argument #{} to '{}' ({expected} expected)",
                index + 1,
                self.name
            ))
        } else {
            fail(format!(
                "invalid argument #{} to '{}' ({expected} expected, got {})",
                index + 1,
                self.name,
                script_type_name(value)
            ))
        }
    }

    /// The instance a method was called on.
    pub(crate) fn this(&self) -> mlua::Result<InstanceId> {
        match instance_of(self.get(0)) {
            Some(id) => {
                self.method.set(true);
                Ok(id)
            }
            None => fail(format!(
                "Expected ':' not '.' calling member function {}",
                self.name
            )),
        }
    }

    /// An instance argument, or `None` for nil.
    pub(crate) fn optional_instance(&self, index: usize) -> mlua::Result<Option<InstanceId>> {
        let value = self.get(index);
        match instance_of(value) {
            Some(id) => Ok(Some(id)),
            None if value.is_nil() => Ok(None),
            None => self.bad(index, "Instance"),
        }
    }

    /// A string argument. A number is accepted as its text, as Luau does.
    pub(crate) fn string(&self, index: usize) -> mlua::Result<String> {
        match self.get(index) {
            LuaValue::String(text) => Ok(text.to_string_lossy()),
            LuaValue::Integer(n) => Ok(n.to_string()),
            LuaValue::Number(n) => Ok(n.to_string()),
            _ => self.bad(index, "string"),
        }
    }

    /// A number argument.
    pub(crate) fn number(&self, index: usize) -> mlua::Result<f64> {
        match self.get(index) {
            LuaValue::Integer(n) => Ok(*n as f64),
            LuaValue::Number(n) => Ok(*n),
            _ => self.bad(index, "number"),
        }
    }

    /// A number argument, or `default` for nil.
    pub(crate) fn number_or(&self, index: usize, default: f64) -> mlua::Result<f64> {
        if self.get(index).is_nil() {
            Ok(default)
        } else {
            self.number(index)
        }
    }

    /// A function argument.
    pub(crate) fn function(&self, index: usize) -> mlua::Result<Function> {
        match self.get(index) {
            LuaValue::Function(function) => Ok(function.clone()),
            _ => self.bad(index, "function"),
        }
    }

    /// A thread argument.
    pub(crate) fn thread(&self, index: usize) -> mlua::Result<Thread> {
        match self.get(index) {
            LuaValue::Thread(thread) => Ok(thread.clone()),
            _ => self.bad(index, "thread"),
        }
    }

    /// A thread, or a function to start in a new thread.
    pub(crate) fn thread_or_function(&self, lua: &Lua, index: usize) -> mlua::Result<Thread> {
        match self.get(index) {
            LuaValue::Thread(thread) => Ok(thread.clone()),
            LuaValue::Function(function) => lua.create_thread(function.clone()),
            _ => self.bad(index, "function or thread"),
        }
    }
}

/// The instance a script value refers to, if it is an instance.
pub(crate) fn instance_of(value: &LuaValue) -> Option<InstanceId> {
    match value {
        LuaValue::UserData(data) => data.borrow::<InstanceRef>().ok().map(|r| r.id),
        _ => None,
    }
}

/// Makes a host function for the glue. It returns `true` and its results, or `false`
/// and a message; it never raises.
pub(crate) fn guard<F, R>(lua: &Lua, name: &'static str, f: F) -> mlua::Result<Function>
where
    F: Fn(&Lua, Args) -> mlua::Result<R> + 'static,
    R: IntoLuaMulti,
{
    lua.create_function(move |lua, values: MultiValue| {
        let args = Args {
            values: values.into_vec(),
            name,
            method: Cell::new(false),
        };
        match f(lua, args).and_then(|results| results.into_lua_multi(lua)) {
            Ok(mut results) => {
                results.push_front(LuaValue::Boolean(true));
                Ok(results)
            }
            Err(error) => {
                // An error raised by script code the host called carries that code's
                // traceback; the script gets the message alone.
                let message = error_message(&error);
                let message = match message.split_once("\nstack traceback:\n") {
                    Some((message, _)) => message.to_owned(),
                    None => message,
                };
                (false, message).into_lua_multi(lua)
            }
        }
    })
}
