//! `Chat`, the service of the older chat. Its text filter and its questions are those of
//! the newer one; what it says of bubbles is said of `BubbleChatConfiguration`; and its
//! callbacks are kept for the chat system a place brings itself.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_chat as chat;
use placewright_core::value::UDim;
use placewright_core::{InstanceId, Value};
use placewright_roles::{FilterRequest, TextContext, UserId};

use super::{can_both_chat, can_chat, instance_arg, part_or_character, SERVICE as NEWER};
use crate::remote::{decides, has_a_player, needs};
use crate::runtime::call::{cannot_cast, fail, missing, or_fail, Args};
use crate::runtime::services::{nothing, settle, Does, ServiceMethod};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::values::value_types::enum_arg;

const CLASS: &str = "Chat";

pub(crate) const METHODS: &[ServiceMethod] = &[
    (CLASS, "Chat", Does::Answers(say)),
    (CLASS, "CanUserChatAsync", Does::Waits(can_chat)),
    (CLASS, "CanUsersChatAsync", Does::Waits(can_both_chat)),
    (CLASS, "FilterStringAsync", Does::Waits(filter)),
    (
        CLASS,
        "FilterStringForBroadcast",
        Does::Waits(filter_for_all),
    ),
    (CLASS, "FilterStringForPlayerAsync", Does::Waits(filter_for)),
    (CLASS, "RegisterChatCallback", Does::Answers(register)),
    (CLASS, "InvokeChatCallback", Does::Answers(invoke)),
    (CLASS, "SetBubbleChatSettings", Does::Answers(set_bubbles)),
];

/// The functions a chat system asks, by the number of their `ChatCallbackType`.
pub(super) type Callbacks = RefCell<HashMap<u32, Function>>;

/// `ChatCallbackType.OnServerReceivingMessage`, the one of the server.
const OF_SERVER: u32 = 17;

/// The first item of `ChatColor`, blue.
const BLUE: u32 = 0;

type Answer = mlua::Result<MultiValue>;

fn say(_: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> Answer {
    let over = part_or_character(s, args)?;
    let says = args.cast_string(2)?;
    let color = enum_arg(s, args, 3, "ChatColor", BLUE)?;
    chat::speak(&s.model, over, &says, color);
    flush_if_immediate(s);
    nothing()
}

// ----- The filter -----

fn ask(
    (lua, s): (&Lua, &Rc<Shared>),
    args: &Args,
    (from, to): (InstanceId, Option<InstanceId>),
    thread: Thread,
) -> mlua::Result<()> {
    let user = |player| UserId(s.model.borrow().read(player).whole("UserId", 0));
    let request = FilterRequest {
        text: args.cast_string(1)?,
        from: user(from),
        to: to.map(user),
        context: match to {
            Some(_) => TextContext::Private,
            None => TextContext::Public,
        },
    };
    let then = move |s: &Rc<Shared>, lua: &Lua, shown: Result<String, String>| {
        let shown = match shown {
            Ok(shown) => lua.create_string(shown).map(LuaValue::String),
            Err(why) => fail(format!("The text could not be filtered: {why}")),
        };
        settle(s, lua, thread, shown.map(|shown| vec![shown]));
    };
    crate::services::ask_filter((s, lua), request, Box::new(then));
    Ok(())
}

type Waited = mlua::Result<()>;

fn filter(lua: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waited {
    needs(decides(s), "FilterStringAsync", "server")?;
    let from = instance_arg(s, args, 2, "Player")?;
    let to = instance_arg(s, args, 3, "Player")?;
    ask((lua, s), args, (from, Some(to)), thread)
}

fn filter_for_all(lua: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waited {
    needs(decides(s), "FilterStringForBroadcast", "server")?;
    let from = instance_arg(s, args, 2, "Player")?;
    ask((lua, s), args, (from, None), thread)
}

/// Nobody is named as having written it, so it is taken as the reader's own.
fn filter_for(lua: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args, thread: Thread) -> Waited {
    needs(decides(s), "FilterStringForPlayerAsync", "server")?;
    let to = instance_arg(s, args, 2, "Player")?;
    ask((lua, s), args, (to, Some(to)), thread)
}

// ----- What a chat system of the place's own asks -----

/// The `ChatCallbackType` a method was given.
fn kind(s: &Shared, args: &Args) -> mlua::Result<u32> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    enum_arg(s, args, 1, "ChatCallbackType", 0)
}

fn register(_: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> Answer {
    let kind = kind(s, args)?;
    let (is_there, side) = match kind {
        OF_SERVER => (decides(s), "server"),
        _ => (has_a_player(s), "client"),
    };
    if !is_there {
        return fail(format!(
            "This ChatCallbackType can only be registered on the {side}"
        ));
    }
    let mut all = s.chat.older.borrow_mut();
    match args.get(2) {
        LuaValue::Function(function) => all.insert(kind, function.clone()),
        LuaValue::Nil => all.remove(&kind),
        given => return cannot_cast(given, "Function"),
    };
    nothing()
}

fn invoke(_: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> Answer {
    let kind = kind(s, args)?;
    let function = s.chat.older.borrow().get(&kind).cloned();
    match function {
        Some(function) => function.call(MultiValue::from_vec(args.rest(2))),
        None => fail("No function is registered for this ChatCallbackType"),
    }
}

/// The settings that a `BubbleChatConfiguration` has under a name of its own.
const SETTINGS: [(&str, &str); 14] = [
    ("BubbleDuration", "BubbleDuration"),
    ("MaxBubbles", "MaxBubbles"),
    ("BackgroundColor3", "BackgroundColor3"),
    ("Transparency", "BackgroundTransparency"),
    ("TextColor3", "TextColor3"),
    ("TextSize", "TextSize"),
    ("Font", "Font"),
    ("TailVisible", "TailVisible"),
    ("BubblesSpacing", "BubblesSpacing"),
    ("VerticalStudsOffset", "VerticalStudsOffset"),
    ("LocalPlayerStudsOffset", "LocalPlayerStudsOffset"),
    ("AdorneeName", "AdorneeName"),
    ("MinimizeDistance", "MinimizeDistance"),
    ("MaxDistance", "MaxDistance"),
];

fn set_bubbles(_: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> Answer {
    needs(has_a_player(s), "SetBubbleChatSettings", "client")?;
    let given = match args.get(1) {
        LuaValue::Table(given) => given,
        LuaValue::Nil => return missing(1),
        other => return cannot_cast(other, "Dictionary"),
    };
    let config = {
        let model = s.model.borrow();
        let service = model.service(NEWER);
        service.and_then(|service| {
            let found = model.find_first_child_of_class(service, "BubbleChatConfiguration");
            found.ok()?
        })
    };
    let Some(config) = config else {
        return nothing();
    };
    for (name, property) in SETTINGS {
        let Some(value) = setting(given, name)? else {
            continue;
        };
        let mut model = s.model.borrow_mut();
        if model.set(config, property, value).is_err() {
            return fail(format!("{name} is not a setting of that type"));
        }
    }
    if let Some(Value::UDim(round)) = setting(given, "CornerRadius")? {
        dress(s, config, "UICorner", &["CornerRadius"], round)?;
    }
    if let Some(Value::Number(room)) = setting(given, "Padding")? {
        let room = UDim {
            scale: 0.0,
            offset: room as i32,
        };
        let sides = ["PaddingTop", "PaddingBottom", "PaddingLeft", "PaddingRight"];
        dress(s, config, "UIPadding", &sides, room)?;
    }
    flush_if_immediate(s);
    nothing()
}

fn setting(given: &Table, name: &str) -> mlua::Result<Option<Value>> {
    let value = from_lua(&given.get(name)?).ok();
    Ok(value.filter(|value| *value != Value::Nil))
}

/// Sets what a child of the configuration says of the bubbles, making it if it has none.
fn dress(s: &Shared, config: InstanceId, class: &str, sides: &[&str], to: UDim) -> Waited {
    let mut model = s.model.borrow_mut();
    let there = or_fail(model.find_first_child_of_class(config, class))?;
    let child = match there {
        Some(child) => child,
        None => {
            let made = or_fail(model.create(class))?;
            or_fail(model.set_parent(made, Some(config)))?;
            made
        }
    };
    for side in sides {
        or_fail(model.set(child, side, Value::UDim(to)))?;
    }
    Ok(())
}
