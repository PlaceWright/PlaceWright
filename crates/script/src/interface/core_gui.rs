//! The core interface as scripts switch it: `StarterGui:SetCoreGuiEnabled`, `SetCore` and
//! `GetCore`, and the top bar's own members on `PlayerGui`.
//!
//! What a value does is done by who shows it: the default scripts read the switches and
//! take the notifications with [`NOTIFICATIONS`], and the host's menu asks the runtime
//! whether it may show its button and let the player reset.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::players::local_player;
use placewright_core::{DataModel, Error, InstanceId, Value};

use super::devices::local_character;
use super::{nothing, one, Methods};
use crate::instance::set_if_changed;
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

/// The numbers of the `ScreenOrientation` items a screen can be seen in here, and of the
/// one that leaves it to how the device is held.
const LANDSCAPE: u32 = 0;
const PORTRAIT: u32 = 3;
const SENSOR: u32 = 4;
const ORIENTATION: &str = "ScreenOrientation";
const CURRENT: &str = "CurrentScreenOrientation";

/// How the screen is held, by which of its sides is the longer.
fn held(model: &DataModel) -> Value {
    let [wide, high] = super::navigation::screen(model);
    let way = if high > wide { PORTRAIT } else { LANDSCAPE };
    Value::enum_item(ORIENTATION, way)
}

/// How the player's screen is to be held: what a script set, and until one does what the
/// place says.
fn wanted(model: &DataModel, player: Option<InstanceId>) -> Value {
    let own = player.and_then(|gui| model.get(gui, ORIENTATION).ok());
    if let Some(own @ Value::Enum(_)) = own {
        return own;
    }
    let place = model.service("StarterGui");
    let place = place.and_then(|place| model.get(place, ORIENTATION).ok());
    match place {
        Some(place @ Value::Enum(_)) => place,
        _ => Value::enum_item(ORIENTATION, SENSOR),
    }
}

fn player_gui(model: &DataModel) -> Option<InstanceId> {
    let player = local_player(model)?;
    model
        .find_first_child_of_class(player, "PlayerGui")
        .ok()
        .flatten()
}

/// The number of the `ScreenOrientation` item the game wants the screen held in.
pub(crate) fn orientation(shared: &Shared) -> u32 {
    let model = shared.model.borrow();
    match wanted(&model, player_gui(&model)) {
        Value::Enum(item) => item.value,
        _ => SENSOR,
    }
}

/// Keeps `CurrentScreenOrientation` as the screen is held, so that a turn of it is told.
pub(super) fn begin_frame(shared: &Shared) {
    let mut model = shared.model.borrow_mut();
    if let Some(gui) = player_gui(&model) {
        let held = held(&model);
        set_if_changed(&mut model, gui, CURRENT, held);
    }
}

pub(super) fn worked_out(model: &DataModel, id: InstanceId, key: &str) -> Option<Value> {
    if !matches!(key, ORIENTATION | CURRENT) || model.is_a(id, "PlayerGui") != Ok(true) {
        return None;
    }
    Some(match key {
        CURRENT => held(model),
        _ => wanted(model, Some(id)),
    })
}

/// Gives `CoreGuiConfiguration` its children, one for each part of the core interface it
/// has settings for. Any other service, and one that has them, is left as it is.
pub(crate) fn furnish(model: &mut DataModel, service: InstanceId) -> Result<(), Error> {
    if !model.read(service).is("CoreGuiConfiguration") {
        return Ok(());
    }
    for class in [
        "PlayerListConfiguration",
        "CapturesViewConfiguration",
        "SelfViewConfiguration",
    ] {
        if model.find_first_child_of_class(service, class)?.is_none() {
            let part = model.create_unchecked(class)?;
            model.set_parent(part, Some(service))?;
            model.set_unchecked(service, class, Value::Instance(Some(part)))?;
        }
    }
    Ok(())
}

/// The number of `CoreGuiType.PlayerList`.
const PLAYER_LIST: u32 = 0;
/// The number of `CoreGuiType.Chat`.
const CHAT: u32 = 3;
/// The number of `CoreGuiType.All`.
const ALL: u32 = 4;

/// What `GetCore` gives the notifications under that no script has taken yet. It is ours:
/// the default script that shows them asks for it, and so may a place's own.
const NOTIFICATIONS: &str = "PlaceWrightNotifications";

/// The most notifications kept for a script to take. One more drops the oldest.
const MOST_WAITING: usize = 100;

/// Whether the chat's window is open, which the player says too.
const CHAT_ACTIVE: &str = "ChatActive";

/// The switches, and what each is until a script sets it.
const SWITCHES: [(&str, bool); 7] = [
    ("TopbarEnabled", true),
    (CHAT_ACTIVE, true),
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

/// What may be set and does nothing here: there are no friends and no menu
/// over an avatar.
const IGNORED: [&str; 8] = [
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
    /// Those the game's developer left out, which no script turns on.
    left_out: Cell<u32>,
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
            left_out: Cell::new(0),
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
    crate::chat::turn(s, s.core_gui.off.get() & (1 << CHAT) == 0);
    nothing()
}

fn get_enabled(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let off = s.core_gui.off.get() | s.core_gui.left_out.get();
    let on = off & bits(args)? == 0;
    one(lua, s, &Value::Bool(on))
}

/// The game's developer left the chat out of the game.
pub(crate) fn leave_out_chat(s: &Shared) {
    let left_out = &s.core_gui.left_out;
    left_out.set(left_out.get() | 1 << CHAT);
    crate::chat::leave_out(s);
}

/// The game's developer left the list of players out of the game.
pub(crate) fn leave_out_player_list(s: &Shared) {
    let left_out = &s.core_gui.left_out;
    left_out.set(left_out.get() | 1 << PLAYER_LIST);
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
            if *name == CHAT_ACTIVE {
                crate::chat::open(s, value.as_boolean() == Some(true));
            }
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
    } else if name == "ChatMakeSystemMessage" {
        if let LuaValue::Table(about) = value {
            crate::chat::make_system_message(s, about)?;
        }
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
    if name == CHAT_ACTIVE {
        return gives(LuaValue::Boolean(crate::chat::is_open(s)));
    }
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
