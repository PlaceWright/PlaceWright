//! How host functions are exposed to the glue: arguments, and failure as a value.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::value::CFrame;
use placewright_core::{InstanceId, Value};

use crate::instance::InstanceRef;
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

/// A failure with a message for the script.
pub(crate) fn fail<T>(message: impl Into<String>) -> mlua::Result<T> {
    Err(mlua::Error::RuntimeError(message.into()))
}

/// A result as the script gets it: an error is its message.
pub(crate) fn or_fail<T>(result: Result<T, impl std::fmt::Display>) -> mlua::Result<T> {
    result.or_else(|error| fail(error.to_string()))
}

/// Fails because the argument numbered `n` is needed. A method's arguments are counted
/// without the instance.
pub(crate) fn missing<T>(n: usize) -> mlua::Result<T> {
    fail(format!("Argument {n} missing or nil"))
}

/// Fails because an argument is not of the kind an engine method takes.
pub(crate) fn cannot_cast<T>(given: &LuaValue, to: &str) -> mlua::Result<T> {
    // The engine's own name of a number.
    let given = match script_type_name(given) {
        name if name == "number" => "double".to_owned(),
        name => name,
    };
    fail(format!("Unable to cast {given} to {to}"))
}

/// Fails because `method` was not called on something that has it.
pub(crate) fn not_its_method<T>(method: &str) -> mlua::Result<T> {
    fail(format!(
        "Expected ':' not '.' calling member function {method}"
    ))
}

/// A key a script indexes with, as text.
pub(crate) fn key_text(value: &LuaValue) -> String {
    match value {
        LuaValue::String(text) => text.to_string_lossy(),
        LuaValue::Integer(n) => n.to_string(),
        LuaValue::Number(n) => n.to_string(),
        other => other.type_name().to_owned(),
    }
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
    /// The name of the function that was called.
    pub(crate) fn name(&self) -> &'static str {
        self.name
    }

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
            missing(index)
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
            None => not_its_method(self.name),
        }
    }

    /// The instance a method was called on, which must be of `class`.
    pub(crate) fn this_of(&self, shared: &Shared, class: &str) -> mlua::Result<InstanceId> {
        self.this_of_any(shared, &[class])
    }

    /// The instance a method was called on, which must be of one of the classes.
    pub(crate) fn this_of_any(
        &self,
        shared: &Shared,
        classes: &[&str],
    ) -> mlua::Result<InstanceId> {
        let id = self.this()?;
        let model = shared.model.borrow();
        if classes
            .iter()
            .any(|class| model.is_a(id, class) == Ok(true))
        {
            Ok(id)
        } else {
            not_its_method(self.name)
        }
    }

    /// A `Vector3` an engine method takes.
    pub(crate) fn cast_vector3(&self, n: usize) -> mlua::Result<[f32; 3]> {
        let given = self.get(n);
        match from_lua(given) {
            Ok(Value::Nil) => missing(n),
            Ok(Value::Vector3(v)) => Ok(v),
            _ => cannot_cast(given, "Vector3"),
        }
    }

    /// A `CFrame` an engine method takes.
    pub(crate) fn cast_cframe(&self, n: usize) -> mlua::Result<CFrame> {
        let given = self.get(n);
        match from_lua(given) {
            Ok(Value::Nil) => missing(n),
            Ok(Value::CFrame(frame)) => Ok(frame),
            _ => cannot_cast(given, "CoordinateFrame"),
        }
    }

    /// A number an engine method takes.
    pub(crate) fn cast_number(&self, n: usize) -> mlua::Result<f64> {
        match self.get(n) {
            LuaValue::Integer(i) => Ok(*i as f64),
            LuaValue::Number(x) => Ok(*x),
            LuaValue::Nil => missing(n),
            other => cannot_cast(other, "float"),
        }
    }

    /// A text an engine method takes. A number is accepted as its text.
    pub(crate) fn cast_string(&self, n: usize) -> mlua::Result<String> {
        match self.get(n) {
            LuaValue::String(text) => Ok(text.to_string_lossy()),
            LuaValue::Integer(i) => Ok(i.to_string()),
            LuaValue::Number(x) => Ok(x.to_string()),
            LuaValue::Nil => missing(n),
            other => cannot_cast(other, "string"),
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
        match number_of(self.get(index)) {
            Some(number) => Ok(number),
            None => self.bad(index, "number"),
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

/// The number a script value is, if it is one.
pub(crate) fn number_of(value: &LuaValue) -> Option<f64> {
    match value {
        LuaValue::Integer(n) => Some(*n as f64),
        LuaValue::Number(n) => Some(*n),
        _ => None,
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

/// What a method of one class does, given the instance it was called on.
pub(crate) type Method = fn(&Lua, &Shared, InstanceId, &Args) -> mlua::Result<MultiValue>;

/// The methods of one class: each with what it does.
pub(crate) type Methods = (&'static str, &'static [(&'static str, Method)]);

/// Each method of some classes, with the class.
pub(crate) fn listed(
    all: &'static [Methods],
) -> impl Iterator<Item = (&'static str, &'static str)> {
    all.iter()
        .flat_map(|(class, list)| list.iter().map(|(name, _)| (*name, *class)))
}

/// Adds methods only instances of `class` have to the method table the glue wraps. One
/// another class has by the same name stays that class's.
pub(crate) fn add_methods(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    class: &'static str,
    list: &[(&'static str, Method)],
) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    for &(name, method) in list {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            method(lua, &s, args.this_of(&s, class)?, &args)
        })?;
        share_method(lua, shared, &methods, name, vec![class], function)?;
    }
    Ok(())
}

/// Puts a method that instances of `classes` have into the method table the glue wraps.
/// If the table has one of the same name already, that one keeps the rest. Both report
/// failure as the glue expects, so their results pass through as they are.
pub(crate) fn share_method(
    lua: &Lua,
    shared: &Rc<Shared>,
    methods: &Table,
    name: &str,
    classes: Vec<&'static str>,
    function: Function,
) -> mlua::Result<()> {
    let Some(others) = methods.raw_get::<Option<Function>>(name)? else {
        return methods.raw_set(name, function);
    };
    let s = Rc::downgrade(shared);
    let either = lua.create_function(move |_, args: MultiValue| {
        let ours = match (s.upgrade(), args.front().and_then(instance_of)) {
            (Some(shared), Some(id)) => {
                let model = shared.model.borrow();
                classes
                    .iter()
                    .any(|class| model.is_a(id, class) == Ok(true))
            }
            _ => false,
        };
        let method = if ours { &function } else { &others };
        method.call::<MultiValue>(args)
    })?;
    methods.raw_set(name, either)
}
