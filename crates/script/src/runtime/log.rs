//! What the output holds: `LogService` with its history and its loggers, and
//! `ScriptContext.Error`.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::{InstanceId, Signal, Value};

use crate::runtime::call::{fail, guard, instance_of, missing, or_fail, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::{OutputLevel, Shared};
use crate::values::{opaque_lua, script_type_name};

const SERVICE: &str = "LogService";
const LOGGER: &str = "Logger";
const MESSAGE_OUT: &str = "MessageOut";

/// The signals this module fires, by class.
pub(crate) const SIGNALS: [(&str, &[&str]); 3] = [
    (SERVICE, &[MESSAGE_OUT]),
    (LOGGER, &[MESSAGE_OUT]),
    ("ScriptContext", &["Error"]),
];

/// The methods only some classes have.
pub(crate) const METHODS: [(&str, &str); 15] = [
    ("ClearOutput", SERVICE),
    ("GetLogHistory", SERVICE),
    ("GetLogHistoryAsync", SERVICE),
    ("GetLogger", SERVICE),
    ("GetLogger", LOGGER),
    ("Output", SERVICE),
    ("Output", LOGGER),
    ("Info", SERVICE),
    ("Info", LOGGER),
    ("Warn", SERVICE),
    ("Warn", LOGGER),
    ("Error", SERVICE),
    ("Error", LOGGER),
    ("Log", SERVICE),
    ("Log", LOGGER),
];

/// The most messages the history holds. One more drops the oldest.
const HISTORY_LIMIT: usize = 512;
/// The most loggers there may be, and the longest path one may have, in bytes.
const LOGGER_LIMIT: usize = 1024;
const PATH_LIMIT: usize = 1024;
/// How deep a table inside a context is copied.
const CONTEXT_DEPTH: u32 = 8;

/// The numbers of `Enum.MessageType`.
const OUTPUT: u32 = 0;
const INFO: u32 = 1;
const WARNING: u32 = 2;
const ERROR: u32 = 3;

struct Entry {
    text: String,
    kind: u32,
    time: f64,
    context: Option<Table>,
}

/// The history, the loggers and what is still to be told.
#[derive(Default)]
pub(crate) struct LogState {
    history: RefCell<VecDeque<Entry>>,
    /// Each logger by its path, and its path by the logger.
    loggers: RefCell<HashMap<String, InstanceId>>,
    paths: RefCell<HashMap<InstanceId, String>>,
    /// Signals that came while the tree was in use.
    unsent: RefCell<Vec<(InstanceId, &'static str, Vec<Value>)>>,
    /// Set while a listener of `MessageOut` or `Error` runs: what it writes itself is not
    /// told again, or it would hear itself for ever.
    telling: Cell<bool>,
}

fn level_of(kind: u32) -> OutputLevel {
    match kind {
        ERROR => OutputLevel::Error,
        WARNING => OutputLevel::Warn,
        _ => OutputLevel::Print,
    }
}

impl Shared {
    /// Sends a message to the sink, the history and whoever listens.
    pub(crate) fn emit(&self, level: OutputLevel, text: &str) {
        let kind = match level {
            OutputLevel::Print => OUTPUT,
            OutputLevel::Warn => WARNING,
            OutputLevel::Error => ERROR,
        };
        self.log(kind, text, None, None);
    }

    fn log(&self, kind: u32, text: &str, context: Option<Table>, logger: Option<InstanceId>) {
        self.sink.output(level_of(kind), text);
        {
            let mut history = self.log.history.borrow_mut();
            if history.len() == HISTORY_LIMIT {
                history.pop_front();
            }
            history.push_back(Entry {
                text: text.to_owned(),
                kind,
                time: self.unix_time(),
                context: context.clone(),
            });
        }
        let args = || {
            let context = context
                .clone()
                .map_or(Value::Nil, |context| opaque_lua(LuaValue::Table(context)));
            vec![
                Value::string(text),
                Value::enum_item("MessageType", kind),
                context,
            ]
        };
        // A logger's message is told on it and on each logger it is under.
        let mut path = logger.and_then(|id| self.log.paths.borrow().get(&id).cloned());
        while let Some(at) = path {
            if let Some(&id) = self.log.loggers.borrow().get(&at) {
                self.log.unsent.borrow_mut().push((id, MESSAGE_OUT, args()));
            }
            path = at.rsplit_once('.').map(|(above, _)| above.to_owned());
        }
        self.tell(SERVICE, MESSAGE_OUT, args);
    }

    /// Tells the listeners of `ScriptContext.Error` of an error no script caught.
    pub(crate) fn tell_error(&self, message: &str, trace: &str) {
        let script = self.running.current_script();
        self.tell("ScriptContext", "Error", || {
            vec![
                Value::string(message),
                Value::string(trace),
                Value::Instance(script),
            ]
        });
    }

    /// Fires a signal of a service as soon as the tree is free.
    fn tell(&self, service: &str, signal: &'static str, args: impl FnOnce() -> Vec<Value>) {
        if self.log.telling.get() {
            self.log.unsent.borrow_mut().clear();
            return;
        }
        if let Ok(model) = self.model.try_borrow() {
            if let Some(service) = model.service(service) {
                self.log.unsent.borrow_mut().push((service, signal, args()));
            }
        }
        self.send_log();
    }

    /// Fires what could not be fired while the tree was in use.
    pub(crate) fn send_log(&self) {
        if self.log.unsent.borrow().is_empty() {
            return;
        }
        {
            let Ok(mut model) = self.model.try_borrow_mut() else {
                return;
            };
            for (id, signal, args) in self.log.unsent.take() {
                // Fails only for an instance that is gone.
                let _ = model.fire(id, &Signal::named(signal), &args);
            }
        }
        flush_if_immediate(self);
    }

    /// Runs a listener of `event`, which is `Class.Signal`.
    pub(crate) fn telling_of(&self, event: &str, run: impl FnOnce()) {
        let tells = matches!(
            event,
            "LogService.MessageOut" | "Logger.MessageOut" | "ScriptContext.Error"
        );
        let before = self.log.telling.replace(tells || self.log.telling.get());
        run();
        self.log.telling.set(before);
    }
}

/// A context as it is kept: the keys are texts, and what is not a plain value is its text.
fn kept_context(lua: &Lua, shared: &Shared, given: &Table, depth: u32) -> mlua::Result<Table> {
    let kept = lua.create_table()?;
    let mut numbered = Vec::new();
    for pair in given.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        let value = match value {
            LuaValue::Nil
            | LuaValue::Boolean(_)
            | LuaValue::Integer(_)
            | LuaValue::Number(_)
            | LuaValue::String(_) => value,
            LuaValue::Function(_) => LuaValue::String(lua.create_string("<function>")?),
            LuaValue::Table(inner) if depth > 0 => {
                LuaValue::Table(kept_context(lua, shared, &inner, depth - 1)?)
            }
            other => match instance_of(&other) {
                Some(id) => {
                    let path = or_fail(shared.model.borrow().full_name(id))?;
                    LuaValue::String(lua.create_string(path)?)
                }
                None => shared.tostring.call(other)?,
            },
        };
        if key.is_string() {
            kept.raw_set(key, value)?;
        } else {
            numbered.push((shared.tostring.call::<LuaValue>(key)?, value));
        }
    }
    // A key that is text already goes before a number that reads the same.
    for (key, value) in numbered {
        if kept.raw_get::<LuaValue>(&key)?.is_nil() {
            kept.raw_set(key, value)?;
        }
    }
    Ok(kept)
}

/// The template with each `{key}` replaced by the value the context has for it, and `{{`
/// and `}}` by one brace. A key the context does not have is left as it is written.
fn filled(shared: &Shared, template: &str, context: &Table) -> mlua::Result<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let brace = &from[..1];
        if from[1..].starts_with(brace) {
            out.push_str(brace);
            rest = &from[2..];
            continue;
        }
        let key = from.strip_prefix('{').and_then(|from| from.split_once('}'));
        let value = match key {
            Some((key, _)) => context.raw_get::<LuaValue>(key)?,
            None => LuaValue::Nil,
        };
        match (key, value.is_nil()) {
            (Some((_, after)), false) => {
                let text: LuaValue = shared.tostring.call(value)?;
                out.push_str(&crate::runtime::call::key_text(&text));
                rest = after;
            }
            _ => {
                out.push_str(brace);
                rest = &from[1..];
            }
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// The number of an item of `Enum.MessageType` a script gave: the item, its name or its
/// number.
fn kind_of(shared: &Shared, args: &Args, index: usize) -> mlua::Result<u32> {
    let model = shared.model.borrow();
    let classes = model.class_db();
    let found = match crate::values::from_lua(args.get(index)) {
        Ok(Value::Enum(item)) if &*item.enum_name == "MessageType" => Some(item.value),
        Ok(Value::Nil) => return missing(index),
        Ok(Value::String(name)) => classes.enum_item("MessageType", &*name).map(|i| i.value),
        Ok(Value::Number(n)) => classes
            .enum_item("MessageType", n as u32)
            .map(|item| item.value),
        _ => None,
    };
    match found {
        Some(kind) => Ok(kind),
        None => crate::runtime::call::cannot_cast(args.get(index), "MessageType"),
    }
}

/// Writes one structured message. Gives what `LogService` raises for an error: the
/// message, the template, the context and `true`; or nothing.
fn write(
    lua: &Lua,
    shared: &Shared,
    args: &Args,
    kind: u32,
    first: usize,
) -> mlua::Result<Vec<LuaValue>> {
    let id = args.this_of_any(shared, &[SERVICE, LOGGER])?;
    let template = args.cast_string(first)?;
    let context = match args.get(first + 1) {
        LuaValue::Nil => None,
        LuaValue::Table(given) => Some(kept_context(lua, shared, given, CONTEXT_DEPTH)?),
        other => {
            return fail(format!(
                "Unable to cast {} to Dictionary",
                script_type_name(other)
            ))
        }
    };
    let text = match &context {
        Some(context) => filled(shared, &template, context)?,
        None => template.clone(),
    };
    let is_logger = shared.model.borrow().is_a(id, LOGGER) == Ok(true);
    shared.log(kind, &text, context.clone(), is_logger.then_some(id));
    if kind != ERROR || is_logger {
        return Ok(Vec::new());
    }
    Ok(vec![
        LuaValue::String(lua.create_string(text)?),
        LuaValue::String(lua.create_string(template)?),
        context.map_or(LuaValue::Nil, LuaValue::Table),
    ])
}

/// The logger with a name under another, or at the top, made if there is none.
fn logger(shared: &Shared, args: &Args) -> mlua::Result<InstanceId> {
    let above = args.this_of_any(shared, &[SERVICE, LOGGER])?;
    let name = args.cast_string(1)?;
    if name.is_empty() {
        return fail("Logger name cannot be empty");
    }
    if name.contains('.') || name.chars().any(char::is_control) {
        return fail("Logger name cannot contain '.' or control characters");
    }
    let path = match shared.log.paths.borrow().get(&above) {
        Some(above) => format!("{above}.{name}"),
        None => name.clone(),
    };
    if let Some(&id) = shared.log.loggers.borrow().get(&path) {
        return Ok(id);
    }
    if path.len() > PATH_LIMIT {
        return fail("Logger path is too long");
    }
    if shared.log.loggers.borrow().len() >= LOGGER_LIMIT {
        return fail("Too many loggers");
    }
    let id = {
        let mut model = shared.model.borrow_mut();
        let id = or_fail(model.create_unchecked(LOGGER))?;
        or_fail(model.set(id, "Name", Value::string(name)))?;
        or_fail(model.set_unchecked(id, "FullPath", Value::string(path.clone())))?;
        id
    };
    shared.log.loggers.borrow_mut().insert(path.clone(), id);
    shared.log.paths.borrow_mut().insert(id, path);
    Ok(id)
}

/// Adds the methods to the method table the glue wraps. `raw.log_error` and `raw.log` are
/// for the glue, which raises what `LogService` throws.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    for (name, kind) in [("Output", OUTPUT), ("Info", INFO), ("Warn", WARNING)] {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            write(lua, &s, &args, kind, 1).map(|_| ())
        })?;
        methods.raw_set(name, function)?;
    }
    let s = shared.clone();
    let error = guard(lua, "Error", move |lua, args| {
        write(lua, &s, &args, ERROR, 1).map(mlua::MultiValue::from_vec)
    })?;
    let s = shared.clone();
    let log = guard(lua, "Log", move |lua, args| {
        let kind = kind_of(&s, &args, 1)?;
        write(lua, &s, &args, kind, 2).map(mlua::MultiValue::from_vec)
    })?;
    let throwing = lua.create_table()?;
    throwing.raw_set("Error", error)?;
    throwing.raw_set("Log", log)?;
    raw.raw_set("log_throwing", throwing)?;

    let s = shared.clone();
    methods.raw_set(
        "GetLogger",
        guard(lua, "GetLogger", move |lua, args| {
            let id = logger(&s, &args)?;
            s.instance(lua, id)
        })?,
    )?;
    let s = shared.clone();
    methods.raw_set(
        "ClearOutput",
        guard(lua, "ClearOutput", move |_, args| {
            args.this_of(&s, SERVICE)?;
            s.log.history.borrow_mut().clear();
            Ok(())
        })?,
    )?;
    methods.raw_set(
        "GetLogHistoryAsync",
        guard(lua, "GetLogHistoryAsync", |_, _| {
            fail::<()>("GetLogHistoryAsync is only available during a Team Test")
        })?,
    )?;
    let s = shared.clone();
    methods.raw_set(
        "GetLogHistory",
        guard(lua, "GetLogHistory", move |lua, args| {
            args.this_of(&s, SERVICE)?;
            let table = lua.create_table()?;
            for entry in &*s.log.history.borrow() {
                let row = lua.create_table()?;
                row.raw_set("message", entry.text.as_str())?;
                let kind = Value::enum_item("MessageType", entry.kind);
                row.raw_set("messageType", s.to_lua(lua, &kind)?)?;
                row.raw_set("timestamp", entry.time)?;
                row.raw_set("context", entry.context.clone())?;
                table.raw_push(row)?;
            }
            Ok(table)
        })?,
    )
}
