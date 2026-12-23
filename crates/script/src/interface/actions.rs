//! `ContextActionService`: functions bound to inputs, the one bound last first, and the
//! order in which they and the input contexts are asked.

use std::cell::{Cell, RefCell};

use mlua::{Function, Lua, MultiValue, Value as LuaValue};
use placewright_core::value::UDim2;
use placewright_core::{InstanceId, Value};

use super::answer::Answers;
use super::report::{number, Report, Source};
use super::{buttons, item, list, nothing, one, Methods};
use crate::runtime::call::{cannot_cast, missing, Args};
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const METHODS: Methods = (
    "ContextActionService",
    &[
        ("BindAction", bind),
        ("BindActionToInputTypes", bind),
        ("BindActionAtPriority", bind_at_priority),
        ("BindActivate", bind_activate),
        ("UnbindAction", unbind),
        ("UnbindActivate", unbind_activate),
        ("UnbindAllActions", unbind_all),
        ("GetBoundActionInfo", get_info),
        ("GetAllBoundActionInfo", get_all_info),
        ("GetCurrentLocalToolIcon", get_tool_icon),
        ("GetButton", get_button),
        ("SetTitle", set_title),
        ("SetImage", set_image),
        ("SetDescription", set_description),
        ("SetPosition", set_position),
    ],
);

/// `placewright_players` fires them as the local character takes a tool.
pub(super) const SIGNALS: &[&str] = &["LocalToolEquipped", "LocalToolUnequipped"];

/// The priority of an action bound without one.
const USUAL: i64 = 2000;

/// The number of `ContextActionResult.Pass`.
const PASS: u32 = 1;

/// The keys that stand for each `PlayerActions` item, by its number.
const PLAYER_ACTIONS: [&[&str]; 5] = [
    &["W", "Up"],
    &["S", "Down"],
    &["A"],
    &["D"],
    &["Space", "ButtonA"],
];

/// One bound function.
#[derive(Clone)]
pub(super) struct Action {
    pub name: String,
    function: Function,
    /// Each an item of an enum: its enum's name and its number.
    inputs: Vec<(String, u32)>,
    priority: i64,
    /// Rises with each that is bound.
    order: u64,
    pub wants_button: bool,
    pub title: Option<String>,
    pub image: Option<String>,
    description: Option<String>,
    pub position: Option<UDim2>,
}

/// What is bound.
#[derive(Default)]
pub(crate) struct ActionState {
    actions: RefCell<Vec<Action>>,
    next: Cell<u64>,
    /// The inputs that began for an action and have not ended.
    begun: RefCell<Vec<(u64, Source)>>,
    /// The `UserInputType` and the `KeyCode`s that use the tool in the hand.
    activate: RefCell<Vec<(u32, u32)>>,
    answers: Answers,
    pub(super) buttons: buttons::Buttons,
}

impl ActionState {
    pub(super) fn prepare(&self, lua: &Lua) -> mlua::Result<()> {
        self.answers.prepare(lua)
    }

    pub(super) fn named(&self, name: &str) -> Option<Action> {
        let actions = self.actions.borrow();
        actions.iter().find(|action| action.name == name).cloned()
    }

    /// The actions that want a button, in the order they were bound.
    pub(super) fn with_buttons(&self) -> Vec<Action> {
        let actions = self.actions.borrow();
        actions.iter().filter(|a| a.wants_button).cloned().collect()
    }

    fn change(&self, name: &str, change: impl FnOnce(&mut Action)) {
        let mut actions = self.actions.borrow_mut();
        if let Some(action) = actions.iter_mut().find(|action| action.name == name) {
            change(action);
        }
    }
}

fn hears(shared: &Shared, action: &Action, report: &Report) -> bool {
    let model = shared.model.borrow();
    action.inputs.iter().any(|(kind, value)| match &**kind {
        "KeyCode" => *value == report.key_code && *value != 0,
        "UserInputType" => number(&model, "UserInputType", report.kind) == Some(*value),
        "PlayerActions" => {
            let keys = PLAYER_ACTIONS.get(*value as usize).copied();
            report.key_code != 0
                && keys
                    .unwrap_or_default()
                    .iter()
                    .any(|key| number(&model, "KeyCode", key) == Some(report.key_code))
        }
        _ => false,
    })
}

/// Calls an action's function. Says whether it lets the input through.
fn call(shared: &Shared, action: &Action, state: &str, object: Option<InstanceId>) -> bool {
    let Some(lua) = shared.lua.try_upgrade() else {
        return true;
    };
    let state = number(&shared.model.borrow(), "UserInputState", state).unwrap_or(0);
    let args = [
        Value::string(action.name.as_str()),
        Value::enum_item("UserInputState", state),
        Value::Instance(object),
    ];
    let answer = shared
        .actions
        .answers
        .ask(shared, &lua, &action.function, &args);
    let answer = answer.as_ref().map(from_lua);
    matches!(answer, Some(Ok(Value::Enum(item)))
        if &*item.enum_name == "ContextActionResult" && item.value == PASS)
}

/// Tells an action that its input was taken away.
fn cancel(shared: &Shared, action: &Action) {
    let report = Report {
        source: Source::Cancelled,
        kind: "None",
        state: "Cancel",
        key_code: 0,
        position: [0.0; 3],
        delta: [0.0; 3],
    };
    let object = super::report::shown(shared, &report);
    call(shared, action, "Cancel", object);
}

/// Whoever may take an input.
enum Taker {
    Action(Box<Action>),
    /// The input contexts of one priority.
    Contexts(Vec<InstanceId>),
}

/// Offers an input to the actions and the input contexts, the highest priority first. The
/// contexts of a priority come before its actions. Says whether one took it. One the
/// interface `sunk` only ends what began before.
pub(super) fn offer(
    shared: &Shared,
    report: &Report,
    object: Option<InstanceId>,
    sunk: bool,
) -> bool {
    let mut takers: Vec<(i64, u64, Taker)> = Vec::new();
    for (priority, contexts) in super::bindings::contexts(shared) {
        takers.push((priority, u64::MAX, Taker::Contexts(contexts)));
    }
    for action in shared.actions.actions.borrow().iter() {
        let (priority, order) = (action.priority, action.order);
        takers.push((priority, order, Taker::Action(Box::new(action.clone()))));
    }
    takers.sort_by_key(|(priority, order, _)| std::cmp::Reverse((*priority, *order)));
    let mut open = !sunk;
    let mut taken = false;
    for (_, order, taker) in takers {
        match taker {
            Taker::Contexts(contexts) => {
                if super::bindings::hear(shared, report, &contexts, open) {
                    open = false;
                }
            }
            Taker::Action(action) => {
                let begun = &shared.actions.begun;
                let key = (order, report.source);
                let was_begun = begun.borrow().contains(&key);
                let own_end = report.is_over() && was_begun && !taken;
                if !(open || own_end) || !hears(shared, &action, report) {
                    continue;
                }
                // It may have been unbound by the one before it.
                let bound = shared
                    .actions
                    .actions
                    .borrow()
                    .iter()
                    .any(|a| a.order == order);
                if !bound {
                    continue;
                }
                if report.is_over() {
                    begun.borrow_mut().retain(|own| *own != key);
                } else if report.state == "Begin" && !was_begun {
                    begun.borrow_mut().push(key);
                }
                if !call(shared, &action, report.state, object) {
                    open = false;
                    taken = true;
                }
            }
        }
    }
    activated(shared, report, sunk || taken);
    taken
}

/// Uses the tool in the hand if the input is bound to that.
fn activated(shared: &Shared, report: &Report, taken: bool) {
    let kind = number(&shared.model.borrow(), "UserInputType", report.kind);
    let bound = kind.is_some_and(|kind| {
        let keys = shared.actions.activate.borrow();
        keys.contains(&(kind, report.key_code))
    });
    let begins = report.state == "Begin";
    if bound && (begins && !taken || report.is_over()) {
        super::mouse::activate(shared, begins);
    }
}

/// A button of an action was pressed or let go of.
pub(super) fn pressed(shared: &Shared, name: &str, state: &str, object: Option<InstanceId>) {
    if let Some(action) = shared.actions.named(name) {
        call(shared, &action, state, object);
    }
}

// ----- Methods -----

fn inputs(args: &Args, from: usize) -> mlua::Result<Vec<(String, u32)>> {
    let mut found = Vec::new();
    for (nth, given) in args.rest(from).iter().enumerate() {
        match from_lua(given) {
            Ok(Value::Enum(item))
                if ["KeyCode", "UserInputType", "PlayerActions"].contains(&&*item.enum_name) =>
            {
                found.push((item.enum_name.to_string(), item.value));
            }
            Ok(Value::Nil) => return missing(from + nth),
            _ => return cannot_cast(given, "KeyCode"),
        }
    }
    Ok(found)
}

fn add(shared: &Shared, args: &Args, priority: i64, from: usize) -> mlua::Result<MultiValue> {
    let name = args.string(1)?;
    let function = args.function(2)?;
    let wants_button = !matches!(args.get(3), LuaValue::Nil | LuaValue::Boolean(false));
    let inputs = inputs(args, from)?;
    remove(shared, &name);
    let order = shared.actions.next.get() + 1;
    shared.actions.next.set(order);
    let action = Action {
        name,
        function,
        inputs,
        priority,
        order,
        wants_button,
        title: None,
        image: None,
        description: None,
        position: None,
    };
    // An input in progress is taken from the actions below.
    let begun = shared.actions.begun.borrow().clone();
    for (other, source) in begun {
        let below = {
            let actions = shared.actions.actions.borrow();
            let found = actions.iter().find(|a| a.order == other).cloned();
            found.filter(|other| other.priority <= priority)
        };
        let held = shared.input.held_report(source);
        let (Some(below), Some(held)) = (below, held) else {
            continue;
        };
        if hears(shared, &action, &held) {
            let gone = (other, source);
            shared.actions.begun.borrow_mut().retain(|own| *own != gone);
            cancel(shared, &below);
        }
    }
    shared.actions.actions.borrow_mut().push(action);
    buttons::settle(shared);
    nothing()
}

fn bind(_: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    add(shared, args, USUAL, 4)
}

fn bind_at_priority(
    _: &Lua,
    shared: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let priority = match from_lua(args.get(4)) {
        Ok(Value::Enum(item)) if &*item.enum_name == "ContextActionPriority" => {
            i64::from(item.value)
        }
        _ => args.cast_number(4)? as i64,
    };
    add(shared, args, priority, 5)
}

/// Takes an action off the stack. One whose input is in progress is told so.
fn remove(shared: &Shared, name: &str) {
    let Some(action) = shared.actions.named(name) else {
        return;
    };
    let mut actions = shared.actions.actions.borrow_mut();
    actions.retain(|own| own.order != action.order);
    drop(actions);
    let mut begun = shared.actions.begun.borrow_mut();
    let before = begun.len();
    begun.retain(|(order, _)| *order != action.order);
    let running = begun.len() != before;
    drop(begun);
    if running {
        cancel(shared, &action);
    }
}

fn unbind(_: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    remove(shared, &args.string(1)?);
    buttons::settle(shared);
    nothing()
}

fn unbind_all(_: &Lua, shared: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let names: Vec<String> = {
        let actions = shared.actions.actions.borrow();
        actions.iter().map(|action| action.name.clone()).collect()
    };
    for name in names {
        remove(shared, &name);
    }
    buttons::settle(shared);
    nothing()
}

fn bind_activate(_: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let kind = item(args, 1, "UserInputType")?;
    // The keyboard, or a gamepad.
    if kind != 8 && !(12..20).contains(&kind) {
        return crate::runtime::call::fail(
            "userInputTypeForActivation must be Keyboard or Gamepad1 through Gamepad8",
        );
    }
    for n in 2..args.all().len() {
        let key = item(args, n, "KeyCode")?;
        let mut keys = shared.actions.activate.borrow_mut();
        if !keys.contains(&(kind, key)) {
            keys.push((kind, key));
        }
    }
    nothing()
}

fn unbind_activate(
    _: &Lua,
    shared: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let kind = item(args, 1, "UserInputType")?;
    let key = match args.get(2) {
        LuaValue::Nil => 0,
        _ => item(args, 2, "KeyCode")?,
    };
    let mut keys = shared.actions.activate.borrow_mut();
    keys.retain(|(own, own_key)| *own != kind || (key != 0 && *own_key != key));
    nothing()
}

fn info(lua: &Lua, shared: &Shared, action: &Action) -> mlua::Result<LuaValue> {
    let table = lua.create_table()?;
    table.raw_set("stackOrder", action.order as i64)?;
    table.raw_set("priorityLevel", action.priority)?;
    table.raw_set("createTouchButton", action.wants_button)?;
    let inputs = action.inputs.iter();
    let inputs: Vec<Value> = inputs
        .map(|(kind, value)| Value::enum_item(kind.as_str(), *value))
        .collect();
    table.raw_set("inputTypes", list(lua, shared, &inputs)?)?;
    table.raw_set("description", action.description.clone())?;
    table.raw_set("title", action.title.clone())?;
    table.raw_set("image", action.image.clone())?;
    Ok(LuaValue::Table(table))
}

fn get_info(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let table = match shared.actions.named(&args.string(1)?) {
        Some(action) => info(lua, shared, &action)?,
        None => LuaValue::Table(lua.create_table()?),
    };
    Ok(MultiValue::from_iter([table]))
}

fn get_all_info(lua: &Lua, shared: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let table = lua.create_table()?;
    for action in shared.actions.actions.borrow().iter() {
        table.raw_set(action.name.as_str(), info(lua, shared, action)?)?;
    }
    Ok(MultiValue::from_iter([LuaValue::Table(table)]))
}

fn get_tool_icon(lua: &Lua, shared: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let icon = {
        let model = shared.model.borrow();
        let tool = super::mouse::held_tool(&model);
        tool.map(|tool| model.read(tool).content_id("TextureId").to_string())
    };
    match icon.filter(|icon| !icon.is_empty()) {
        Some(icon) => one(lua, shared, &Value::string(icon)),
        None => one(lua, shared, &Value::Nil),
    }
}

fn get_button(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let button = shared.actions.buttons.of(&args.string(1)?);
    let button = match button {
        Some(button) => shared.instance(lua, button)?,
        None => LuaValue::Nil,
    };
    Ok(MultiValue::from_iter([button]))
}

fn set_title(_: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let title = args.string(2)?;
    let name = args.string(1)?;
    shared
        .actions
        .change(&name, |action| action.title = Some(title));
    buttons::settle(shared);
    nothing()
}

fn set_image(_: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let image = args.string(2)?;
    let name = args.string(1)?;
    shared
        .actions
        .change(&name, |action| action.image = Some(image));
    buttons::settle(shared);
    nothing()
}

fn set_description(
    _: &Lua,
    shared: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let text = args.string(2)?;
    let name = args.string(1)?;
    shared
        .actions
        .change(&name, |action| action.description = Some(text));
    nothing()
}

fn set_position(_: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let place = match from_lua(args.get(2)) {
        Ok(Value::UDim2(place)) => place,
        Ok(Value::Nil) => return missing(2),
        _ => return cannot_cast(args.get(2), "UDim2"),
    };
    let name = args.string(1)?;
    shared
        .actions
        .change(&name, |action| action.position = Some(place));
    buttons::settle(shared);
    nothing()
}
