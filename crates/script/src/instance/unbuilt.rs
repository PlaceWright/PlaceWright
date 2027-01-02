//! What a script asks for and nothing here has: a member Roblox has and this engine does
//! not, one Roblox keeps from games, or a name that is nobody's. The table of the script
//! API tells them apart, and is asked only once every look-up has failed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use mlua::{Function, Lua, Value as LuaValue};
use placewright_classdata::api::{api, declared, withheld, Declared, Obtained};
use placewright_core::{Error as TreeError, InstanceId};

use super::not_a_member;
use crate::runtime::{OutputLevel, Shared, GLUE_NAME};

/// What was told of already, and the functions given for methods a game may not call.
#[derive(Default)]
pub(crate) struct Unbuilt {
    /// By the class and the member, which is empty for the class itself.
    told: RefCell<HashSet<(&'static str, &'static str)>>,
    /// By what each raises.
    refusals: RefCell<HashMap<String, Function>>,
}

fn lacks(does: &str, name: &str, capability: &str) -> mlua::Error {
    mlua::Error::RuntimeError(format!(
        "The current thread cannot {does} '{name}' (lacking capability {capability})"
    ))
}

/// What a read of `key` gives or raises, when the instance has nothing of the name.
pub(super) fn read(lua: &Lua, s: &Shared, id: InstanceId, key: &str) -> mlua::Result<LuaValue> {
    let Some((class, member)) = find(s, id, key) else {
        return Err(unknown(s, id, key));
    };
    let kind = match member {
        Declared::Property(property) => {
            // One no script sees is no member to a script, on Roblox too.
            if property.read.is_none() {
                return Err(unknown(s, id, key));
            }
            if let Some(capability) = withheld(property.read) {
                return Err(lacks("read", key, &capability));
            }
            "property"
        }
        Declared::Method(method) => {
            if let Some(capability) = withheld(method.call) {
                let why = lacks("call", key, &capability);
                return refusal(s, &crate::runtime::call::error_message(&why));
            }
            "method"
        }
        Declared::Event(event) => {
            if let Some(capability) = withheld(event.listen) {
                return Err(lacks("connect", key, &capability));
            }
            "event"
        }
        Declared::Callback(callback) => {
            // No callback can be read, whoever may set it.
            if withheld(callback.set).is_some() {
                return crate::runtime::call::fail(crate::remote::set_only(key, class));
            }
            "callback"
        }
    };
    Err(not_built(lua, s, class, member_name(member), kind))
}

/// Why `key` cannot be written, when the instance has nothing of the name a script may
/// write. A method or an event is no member to a write, on Roblox too.
pub(super) fn write(lua: &Lua, s: &Shared, id: InstanceId, key: &str) -> mlua::Error {
    let (class, member, kind) = match find(s, id, key) {
        Some((class, member @ Declared::Property(property))) if property.read.is_some() => {
            // A set of its own is kept only for what can be written at all.
            if let Some(capability) = property.write.and_then(|needs| withheld(Some(needs))) {
                return lacks("write", key, &capability);
            }
            if let Some(capability) = withheld(property.read) {
                return lacks("read", key, &capability);
            }
            (class, member, "property")
        }
        Some((class, member @ Declared::Callback(callback))) => {
            if let Some(capability) = withheld(callback.set) {
                return lacks("assign", key, &capability);
            }
            (class, member, "callback")
        }
        _ => return unknown(s, id, key),
    };
    not_built(lua, s, class, member_name(member), kind)
}

/// Why `name` is no property to a method that takes a property's name.
pub(crate) fn no_property(lua: &Lua, s: &Shared, id: InstanceId, name: &str) -> mlua::Error {
    if let Some((class, member @ Declared::Property(property))) = find(s, id, name) {
        if property.read.is_some() {
            return match withheld(property.read) {
                Some(capability) => lacks("read", name, &capability),
                None => not_built(lua, s, class, member_name(member), "property"),
            };
        }
    }
    mlua::Error::RuntimeError(format!("{name} is not a valid property name."))
}

/// Why `Instance.new` makes no instance of a class.
pub(super) fn no_class(lua: &Lua, s: &Shared, name: &str, error: TreeError) -> mlua::Error {
    let class = api().class(name);
    if let Some(class) = class.filter(|class| class.obtained == Obtained::New) {
        return match withheld(Some(class.needs)) {
            Some(capability) => lacks("create", name, &capability),
            None => not_built(lua, s, class.name, "", "class"),
        };
    }
    mlua::Error::RuntimeError(error.to_string())
}

/// Why `GetService` gives no service of a class.
pub(super) fn no_service(lua: &Lua, s: &Shared, name: &str, error: TreeError) -> mlua::Error {
    match api().class(name) {
        Some(class) if class.obtained == Obtained::Service => {
            not_built(lua, s, class.name, "", "service")
        }
        _ => mlua::Error::RuntimeError(error.to_string()),
    }
}

fn find(s: &Shared, id: InstanceId, key: &str) -> Option<(&'static str, Declared)> {
    let class = s.model.borrow().class_name(id).ok()?;
    declared(&class, key)
}

fn member_name(member: Declared) -> &'static str {
    match member {
        Declared::Property(property) => property.name,
        Declared::Method(method) => method.name,
        Declared::Event(event) => event.name,
        Declared::Callback(callback) => callback.name,
    }
}

fn unknown(s: &Shared, id: InstanceId, key: &str) -> mlua::Error {
    not_a_member(&s.model.borrow(), id, key)
}

/// The function that stands for a method a game may not call, which raises `why` when it
/// is called: reading such a method is no error.
fn refusal(s: &Shared, why: &str) -> mlua::Result<LuaValue> {
    if let Some(made) = s.unbuilt.refusals.borrow().get(why) {
        return Ok(LuaValue::Function(made.clone()));
    }
    let Some(make) = s.refuse.get() else {
        return crate::runtime::call::fail(why);
    };
    let made: Function = make.call(why)?;
    let mut refusals = s.unbuilt.refusals.borrow_mut();
    refusals.insert(why.to_owned(), made.clone());
    Ok(LuaValue::Function(made))
}

/// The error for what Roblox has and is not built here. The first time it also writes a
/// line for the developer, who may never see the error: a `pcall` can hide it. The line
/// goes to the host and not into `LogService`, whose listeners are the game's.
fn not_built(
    lua: &Lua,
    s: &Shared,
    class: &'static str,
    member: &'static str,
    kind: &str,
) -> mlua::Error {
    if s.unbuilt.told.borrow_mut().insert((class, member)) {
        let what = match member {
            "" => class.to_owned(),
            _ => format!("{class}.{member}"),
        };
        let user = match place(lua) {
            Some((script, line)) => format!("first used by {script}, line {line}"),
            None => "used by a script".to_owned(),
        };
        let text = format!("PlaceWright has not built {what} ({kind}), {user}");
        s.sink.output(OutputLevel::Warn, &text);
    }
    mlua::Error::RuntimeError(match member {
        "" => format!("{class} is a {kind} that PlaceWright has not built"),
        _ => {
            let article = if kind == "event" { "an" } else { "a" };
            format!("{member} is {article} {kind} of {class} that PlaceWright has not built")
        }
    })
}

/// The script whose code runs now, by the name its errors have, and the line.
pub(super) fn place(lua: &Lua) -> Option<(String, usize)> {
    (0..)
        .map_while(|level| {
            lua.inspect_stack(level, |frame| {
                let source = frame.source().source?;
                let source = source.trim_start_matches('=').to_owned();
                Some((source, frame.current_line()?))
            })
        })
        .flatten()
        .find(|(source, _)| source != GLUE_NAME && source != "[C]")
}
