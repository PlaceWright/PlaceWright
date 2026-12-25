//! The core interface as scripts switch it: `StarterGui:SetCoreGuiEnabled`, `SetCore` and
//! `GetCore`, and the top bar's own members on `PlayerGui`.
//!
//! What a value does is done by who shows it: the default scripts read the switches and
//! take the notifications with [`NOTIFICATIONS`], and the host's menu asks the runtime
//! whether it may show its button and let the player reset.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use super::devices::local_character;
use super::{nothing, one, Methods};
use crate::runtime::call::{fail, instance_of, missing, or_fail, Args};
use crate::runtime::signal::fire;
use crate::runtime::Shared;

pub(super) const METHODS: Methods = (
    "StarterGui",
    &[
        ("SetCoreGuiEnabled", set_enabled),
        ("GetCoreGuiEnabled", get_enabled),
        ("SetCore", set_core),
        ("GetCore", get_core),
    ],
);

pub(super) const PLAYER_METHODS: Methods = (
    "PlayerGui",
    &[
        ("SetTopbarTransparency", set_bar),
        ("GetTopbarTransparency", get_bar),
    ],
);

/// `TopbarTransparencyChangedSignal` is the older bar's.
pub(super) const PLAYER_SIGNALS: &[&str] = &["TopbarTransparencyChangedSignal"];

/// The number of `CoreGuiType.All`.
const ALL: u32 = 4;

/// What `GetCore` gives the notifications under that no script has taken yet. It is ours:
/// the default script that shows them asks for it, and so may a place's own.
const NOTIFICATIONS: &str = "PlaceWrightNotifications";

/// The most notifications kept for a script to take. One more drops the oldest.
const MOST_WAITING: usize = 100;

/// The switches, and what each is until a script sets it.
const SWITCHES: [(&str, bool); 7] = [
    ("TopbarEnabled", true),
    ("ChatActive", false),
    ("PointsNotificationsActive", true),
    ("BadgesNotificationsActive", true),
    ("AvatarContextMenuEnabled", false),
    ("DevConsoleVisible", false),
    ("ChatBarDisabled", false),
];

/// What holds a value of any kind and is nil until a script sets it.
const HELD: [&str; 3] = [
    "ChatWindowSize",
    "ChatWindowPosition",
    "AvatarContextMenuTarget",
];

/// What may be set and does nothing here: there is no chat of the older kind, no friends
/// and no menu over an avatar.
const IGNORED: [&str; 9] = [
    "ChatMakeSystemMessage",
    "AddAvatarContextMenuOption",
    "RemoveAvatarContextMenuOption",
    "AvatarContextMenuTheme",
    "CoreGuiChatConnections",
    "PromptSendFriendRequest",
    "PromptUnfriend",
    "PromptBlockPlayer",
    "PromptUnblockPlayer",
];

/// The events of what a player does to another, which nobody can here.
const EVENTS: [&str; 6] = [
    "PlayerBlockedEvent",
    "PlayerUnblockedEvent",
    "PlayerMutedEvent",
    "PlayerUnmutedEvent",
    "PlayerFriendedEvent",
    "PlayerUnfriendedEvent",
];

/// What the reset button does.
#[derive(Clone, Copy)]
enum Reset {
    /// The character dies.
    Usual,
    /// There is no button.
    Off,
    /// A `BindableEvent` fires.
    Fires(InstanceId),
}

pub(crate) struct CoreState {
    /// The core interfaces scripts turned off, a bit for each `CoreGuiType`.
    off: Cell<u32>,
    values: RefCell<HashMap<&'static str, LuaValue>>,
    reset: Cell<Reset>,
    events: RefCell<HashMap<&'static str, InstanceId>>,
    notifications: RefCell<VecDeque<Table>>,
    bar: Cell<f64>,
}

impl Default for CoreState {
    fn default() -> Self {
        CoreState {
            off: Cell::new(0),
            values: RefCell::default(),
            reset: Cell::new(Reset::Usual),
            events: RefCell::default(),
            notifications: RefCell::default(),
            bar: Cell::new(0.5),
        }
    }
}

/// The bits of the `CoreGuiType` given.
fn bits(args: &Args) -> mlua::Result<u32> {
    let item = super::item(args, 1, "CoreGuiType")?;
    Ok(match item {
        ALL => u32::MAX,
        one => 1 << one.min(31),
    })
}

fn set_enabled(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let bits = bits(args)?;
    let off = s.core_gui.off.get();
    let on = matches!(args.get(2), LuaValue::Boolean(true));
    s.core_gui
        .off
        .set(if on { off & !bits } else { off | bits });
    nothing()
}

fn get_enabled(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let on = s.core_gui.off.get() & bits(args)? == 0;
    one(lua, s, &Value::Bool(on))
}

fn unknown<T>(method: &str, name: &str) -> mlua::Result<T> {
    fail(format!(
        "{method}: {name} has not been registered by the CoreScripts"
    ))
}

/// A value of the wrong kind is ignored, as Studio does.
fn set_core(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let name = args.string(1)?;
    let state = &s.core_gui;
    let value = args.get(2);
    if let Some((name, _)) = SWITCHES.iter().find(|(switch, _)| *switch == name) {
        if value.is_boolean() {
            state.values.borrow_mut().insert(name, value.clone());
        }
    } else if let Some(name) = HELD.iter().find(|held| **held == name) {
        state.values.borrow_mut().insert(name, value.clone());
    } else if name == "ResetButtonCallback" {
        let reset = match (value, instance_of(value)) {
            (LuaValue::Boolean(true), _) => Reset::Usual,
            (LuaValue::Boolean(false), _) => Reset::Off,
            (_, Some(event)) if s.model.borrow().is_a(event, "BindableEvent") == Ok(true) => {
                Reset::Fires(event)
            }
            _ => return nothing(),
        };
        state.reset.set(reset);
    } else if name == "SendNotification" {
        if let LuaValue::Table(note) = value {
            let mut waiting = state.notifications.borrow_mut();
            if waiting.len() == MOST_WAITING {
                waiting.pop_front();
            }
            waiting.push_back(note.clone());
        }
    } else if !IGNORED.contains(&name.as_str()) {
        return unknown("SetCore", &name);
    }
    nothing()
}

fn get_core(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let name = args.string(1)?;
    let state = &s.core_gui;
    let gives = |value: LuaValue| Ok(MultiValue::from_iter([value]));
    if let Some((name, first)) = SWITCHES.iter().find(|(switch, _)| *switch == name) {
        let set = state.values.borrow().get(name).cloned();
        return gives(set.unwrap_or(LuaValue::Boolean(*first)));
    }
    if HELD.contains(&name.as_str()) {
        let set = state.values.borrow().get(name.as_str()).cloned();
        return gives(set.unwrap_or(LuaValue::Nil));
    }
    if let Some(name) = EVENTS.iter().find(|event| **event == name) {
        let made = state.events.borrow().get(name).copied();
        let event = match made {
            Some(event) => event,
            None => {
                let event = or_fail(s.model.borrow_mut().create_unchecked("BindableEvent"))?;
                state.events.borrow_mut().insert(name, event);
                event
            }
        };
        return gives(s.instance(lua, event)?);
    }
    match name.as_str() {
        "GetBlockedUserIds" => gives(LuaValue::Table(lua.create_table()?)),
        "ResetButtonCallback" => gives(match state.reset.get() {
            Reset::Usual => LuaValue::Boolean(true),
            Reset::Off => LuaValue::Boolean(false),
            Reset::Fires(event) => s.instance(lua, event)?,
        }),
        NOTIFICATIONS => {
            let waiting = std::mem::take(&mut *state.notifications.borrow_mut());
            if waiting.is_empty() {
                return gives(LuaValue::Nil);
            }
            gives(LuaValue::Table(lua.create_sequence_from(waiting)?))
        }
        _ => unknown("GetCore", &name),
    }
}

fn set_bar(_: &Lua, s: &Shared, gui: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let transparency = args.number(1)?.clamp(0.0, 1.0);
    if s.core_gui.bar.replace(transparency) != transparency {
        let told = [Value::Number(transparency)];
        fire(s, gui, "TopbarTransparencyChangedSignal", &told);
    }
    nothing()
}

fn get_bar(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::Number(s.core_gui.bar.get()))
}

/// Whether the top bar is shown.
pub(crate) fn has_bar(s: &Shared) -> bool {
    let values = s.core_gui.values.borrow();
    !matches!(values.get("TopbarEnabled"), Some(LuaValue::Boolean(false)))
}

/// Whether the player may reset the character.
pub(crate) fn can_reset(s: &Shared) -> bool {
    match s.core_gui.reset.get() {
        Reset::Off => false,
        Reset::Usual => local_character(&s.model.borrow()).is_some(),
        Reset::Fires(_) => true,
    }
}

/// The player asked to reset the character.
pub(crate) fn reset(s: &Shared) {
    match s.core_gui.reset.get() {
        Reset::Off => {}
        Reset::Fires(event) => {
            if s.model.borrow().contains(event) {
                fire(s, event, "Event", &[]);
            }
        }
        Reset::Usual => {
            let mut model = s.model.borrow_mut();
            let character = local_character(&model);
            let humanoid = character.and_then(|character| {
                model
                    .find_first_child_of_class(character, "Humanoid")
                    .ok()?
            });
            if let Some(humanoid) = humanoid {
                let _ = model.set(humanoid, "Health", Value::Number(0.0));
            }
        }
    }
}
