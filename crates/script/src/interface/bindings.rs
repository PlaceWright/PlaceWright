//! The input action system: `InputContext`, `InputAction` and `InputBinding`. An input
//! reaches the bindings that name it; what an action says is worked out from its
//! bindings, and told when it changes.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

use mlua::{Lua, MultiValue};
use placewright_core::input::Motion;
use placewright_core::value::vector::{dot, length};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Reader, Value};

use super::report::{key_number, Report, Source};
use super::{nothing, one, Methods};
use crate::runtime::call::{fail, missing, Args};
use crate::runtime::signal::fire;
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

const CONTEXT: &str = "InputContext";
const ACTION: &str = "InputAction";
const BINDING: &str = "InputBinding";

pub(super) const ACTION_METHODS: Methods =
    (ACTION, &[("Fire", fire_action), ("GetState", get_state)]);
pub(super) const BINDING_METHODS: Methods = (
    BINDING,
    &[("Fire", fire_binding), ("Recalibrate", recalibrate)],
);
pub(super) const SIGNALS: &[&str] = &["Pressed", "Released", "StateChanged"];

/// The priority of the context of actions that are in none.
const USUAL: i64 = 1000;

/// The properties that name a key for a direction, and the way each goes.
const WAYS: [(&str, [f32; 3]); 6] = [
    ("Up", [0.0, 1.0, 0.0]),
    ("Down", [0.0, -1.0, 0.0]),
    ("Left", [-1.0, 0.0, 0.0]),
    ("Right", [1.0, 0.0, 0.0]),
    ("Forward", [0.0, 0.0, -1.0]),
    ("Backward", [0.0, 0.0, 1.0]),
];

/// What kind of state an action has, numbered as the `InputActionType` items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bool,
    One,
    Two,
    Three,
    Place,
    Frame,
}

impl Kind {
    fn of(model: &DataModel, action: InstanceId) -> Kind {
        match model.read(action).item("Type", 0) {
            0 => Kind::Bool,
            1 => Kind::One,
            2 => Kind::Two,
            3 => Kind::Three,
            4 => Kind::Place,
            _ => Kind::Frame,
        }
    }

    fn rest(self) -> Value {
        self.value([0.0; 3])
    }

    fn value(self, v: [f32; 3]) -> Value {
        match self {
            Kind::Bool => Value::Bool(v != [0.0; 3]),
            Kind::One => Value::Number(f64::from(v[0])),
            Kind::Two | Kind::Place => Value::Vector2([v[0], v[1]]),
            Kind::Three => Value::Vector3(v),
            Kind::Frame => Value::CFrame(CFrame::IDENTITY),
        }
    }

    /// The state a script fires, if it is of this kind.
    fn given(self, value: Value) -> Option<Value> {
        let value = match value {
            Value::Int(n) => Value::Number(n as f64),
            other => other,
        };
        let fits = matches!(
            (self, &value),
            (Kind::Bool, Value::Bool(_))
                | (Kind::One, Value::Number(_))
                | (Kind::Two | Kind::Place, Value::Vector2(_))
                | (Kind::Three, Value::Vector3(_))
                | (Kind::Frame, Value::CFrame(_))
        );
        fits.then_some(value)
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Bool => "boolean",
            Kind::One => "number",
            Kind::Two | Kind::Place => "Vector2",
            Kind::Three => "Vector3",
            Kind::Frame => "CFrame",
        }
    }
}

/// One key of what an input says to the bindings, by its `KeyCode` number.
#[derive(Clone, Copy, Debug)]
struct Said {
    key: u32,
    value: [f32; 3],
    /// Whether it is a movement, which is over when the frame is.
    passing: bool,
}

/// What the bindings hold.
#[derive(Default)]
pub(crate) struct BindingState {
    /// What each binding was told of each key it names, while that is not at rest.
    told: RefCell<HashMap<(InstanceId, u32), [f32; 3]>>,
    /// Those of them that are over when the frame is.
    passing: RefCell<Vec<(InstanceId, u32)>>,
    /// The bindings of yes or no that say yes.
    pressed: RefCell<HashMap<InstanceId, bool>>,
    /// What scripts fired bindings with.
    fired: RefCell<HashMap<InstanceId, Value>>,
    /// What each action last said.
    states: RefCell<HashMap<InstanceId, Value>>,
    /// The keys that are not at rest, whoever took them.
    held: RefCell<HashMap<u32, [f32; 3]>>,
    /// The buttons of the interface that are held.
    buttons: RefCell<Vec<InstanceId>>,
    /// How long the frame is, for what is told as a speed.
    seconds: Cell<f32>,
    /// Which finger is being told of, from 1.
    pointer: Cell<i64>,
    /// How the device is turned, for actions that say so.
    turned: Cell<Option<CFrame>>,
    /// The actions whose movement ended with the last frame.
    at_rest: RefCell<Vec<InstanceId>>,
}

/// The nearest ancestor that is a context.
fn context_of(model: &DataModel, action: InstanceId) -> Option<InstanceId> {
    let mut at = model.parent(action).ok().flatten();
    while let Some(id) = at {
        if model.is_a(id, CONTEXT) == Ok(true) {
            return Some(id);
        }
        at = model.parent(id).ok().flatten();
    }
    None
}

fn is_placed(model: &DataModel, id: InstanceId) -> bool {
    model.is_descendant_of(id, model.root()) == Ok(true)
}

fn is_enabled(model: &DataModel, action: InstanceId) -> bool {
    let on = |id: InstanceId| model.read(id).flag("Enabled", true);
    on(action) && context_of(model, action).is_none_or(on)
}

/// The actions there are.
fn actions(model: &DataModel) -> Vec<InstanceId> {
    let all = model.instances_of(ACTION);
    all.filter(|id| is_placed(model, *id)).collect()
}

fn bindings(model: &DataModel, action: InstanceId) -> Vec<InstanceId> {
    let mut children = model.children(action).unwrap_or_default();
    children.retain(|id| model.is_a(*id, BINDING) == Ok(true));
    children
}

/// The enabled actions by the priority of their context.
pub(super) fn contexts(shared: &Shared) -> BTreeMap<i64, Vec<InstanceId>> {
    let model = shared.model.borrow();
    let mut found: BTreeMap<i64, Vec<InstanceId>> = BTreeMap::new();
    for action in actions(&model) {
        if is_enabled(&model, action) {
            let context = context_of(&model, action);
            let priority = context.map_or(USUAL, |id| model.read(id).whole("Priority", USUAL));
            found.entry(priority).or_default().push(action);
        }
    }
    found
}

/// Says which finger, counted from 0, the next report is of.
pub(super) fn set_pointer(shared: &Shared, nth: usize) {
    shared.bindings.pointer.set(nth as i64 + 1);
}

/// What an input says to bindings, which name some keys that are no `KeyCode` of its
/// `InputObject`.
fn said(shared: &Shared, report: &Report) -> Vec<Said> {
    let key = |name: &str, value: [f32; 3], passing: bool| Said {
        key: key_number(shared, name),
        value,
        passing,
    };
    let seconds = shared.bindings.seconds.get().max(1.0 / 1000.0);
    let speed = |delta: [f32; 3]| delta.map(|n| n / seconds);
    let down = if report.is_over() { 0.0 } else { 1.0 };
    let [x, y, z] = report.position;
    let place = [x, y + placewright_gui::INSET];
    match report.source {
        Source::Key(_) => vec![Said {
            key: report.key_code,
            value: [down, 0.0, 0.0],
            passing: false,
        }],
        Source::Button(button) => vec![key(button.key_name(), [down, 0.0, 0.0], false)],
        Source::Movement => vec![
            key("MousePosition", [place[0], place[1], 1.0], false),
            key("MouseX", [place[0], 0.0, 0.0], false),
            key("MouseY", [place[1], 0.0, 0.0], false),
            key("MouseDelta", speed(report.delta), true),
        ],
        Source::Wheel => vec![key("MouseWheel", speed([z, 0.0, 0.0]), true)],
        Source::Touch(_) => vec![
            key("TouchPosition", [place[0], place[1], down], false),
            key("TouchDelta", speed(report.delta), true),
        ],
        Source::PadButton(..) => vec![Said {
            key: report.key_code,
            value: [z, 0.0, 0.0],
            passing: false,
        }],
        Source::Stick(_, stick) => {
            let name = stick.name();
            let way = |way: &str, value: f32| {
                key(&format!("{name}{way}"), [value.max(0.0), 0.0, 0.0], false)
            };
            vec![
                key(name, [x, y, 0.0], false),
                way("Up", y),
                way("Down", -y),
                way("Right", x),
                way("Left", -x),
            ]
        }
        _ => Vec::new(),
    }
}

/// Tells the bindings of `actions`, which are those of one priority, of an input. One
/// that is not `open` to them only ends what began before. Says whether a context keeps
/// it from those below.
pub(super) fn hear(shared: &Shared, report: &Report, actions: &[InstanceId], open: bool) -> bool {
    let all = said(shared, report);
    hear_said(shared, &all, actions, open)
}

fn hear_said(shared: &Shared, all: &[Said], actions: &[InstanceId], open: bool) -> bool {
    let mut sunk = false;
    for &action in actions {
        let mut changed = false;
        {
            let model = shared.model.borrow();
            for binding in bindings(&model, action) {
                let of = model.read(binding);
                if of.item("Type", 0) != 0 {
                    continue;
                }
                for said in all.iter().filter(|said| names(&of, said.key)) {
                    changed |= told(shared, &of, *said, open);
                    let context = context_of(&model, action);
                    sunk |= context.is_some_and(|id| model.read(id).flag("Sink", false));
                }
            }
        }
        if changed {
            settle(shared, action);
        }
    }
    sunk && open
}

/// Keeps what is held, whoever takes it: modifiers ask.
pub(super) fn note(shared: &Shared, report: &Report) {
    let mut held = shared.bindings.held.borrow_mut();
    for said in said(shared, report) {
        if said.value == [0.0; 3] {
            held.remove(&said.key);
        } else if !said.passing {
            held.insert(said.key, said.value);
        }
    }
}

fn key_of(of: &Reader<'_>, property: &str) -> u32 {
    of.item(property, 0)
}

/// Whether a binding names a key.
fn names(of: &Reader<'_>, key: u32) -> bool {
    key != 0 && (key_of(of, "KeyCode") == key || WAYS.iter().any(|(way, _)| key_of(of, way) == key))
}

/// Whether what a binding needs besides its key is held.
fn modified(shared: &Shared, of: &Reader<'_>) -> bool {
    let state = &shared.bindings;
    let held = state.held.borrow();
    ["PrimaryModifier", "SecondaryModifier"].iter().all(|name| {
        let key = key_of(of, name);
        key == 0 || held.contains_key(&key)
    }) && of
        .instance("UIModifier")
        .is_none_or(|button| state.buttons.borrow().contains(&button))
}

/// Tells one binding of a key it names. Says whether that changed what it was told.
fn told(shared: &Shared, of: &Reader<'_>, said: Said, open: bool) -> bool {
    let state = &shared.bindings;
    let key = (of.id, said.key);
    let mut told = state.told.borrow_mut();
    let there = told.contains_key(&key);
    if said.value == [0.0; 3] {
        return told.remove(&key).is_some();
    }
    let of_finger = matches!(said.key, 1034 | 1049);
    let index = of.whole("PointerIndex", 0);
    let other_finger = of_finger && index != 0 && index != state.pointer.get();
    // What began before its modifier does not count, and what began with it goes on.
    if !open || other_finger || (!there && !modified(shared, of)) {
        return false;
    }
    let value = match told.get(&key) {
        // Movements within one frame add up.
        Some(before) if said.passing => [0, 1, 2].map(|i| before[i] + said.value[i]),
        _ => said.value,
    };
    if said.passing {
        state.passing.borrow_mut().push(key);
    }
    told.insert(key, value) != Some(value)
}

/// A button of the interface went down or came up.
pub(super) fn button(shared: &Shared, button: InstanceId, down: bool) {
    let state = &shared.bindings;
    {
        let mut buttons = state.buttons.borrow_mut();
        buttons.retain(|own| *own != button);
        if down {
            buttons.push(button);
        }
    }
    let mut changed = Vec::new();
    {
        let model = shared.model.borrow();
        for action in actions(&model) {
            if !is_enabled(&model, action) && down {
                continue;
            }
            for binding in bindings(&model, action) {
                let of = model.read(binding);
                if of.instance("UIButton") != Some(button) || of.item("Type", 0) != 0 {
                    continue;
                }
                // Number 0 is no key: it stands for the button.
                let said = Said {
                    key: 0,
                    value: [f32::from(u8::from(down)), 0.0, 0.0],
                    passing: false,
                };
                if told(shared, &of, said, true) {
                    changed.push(action);
                }
            }
        }
    }
    for action in changed {
        settle(shared, action);
    }
}

/// A sensor spoke.
pub(super) fn sensed(shared: &Shared, motion: Motion) {
    let said = match motion {
        Motion::Acceleration(value) => vec![("LinearAcceleration", value)],
        Motion::Gravity(value) => vec![("Gravity", value)],
        Motion::Rotation { turned, at } => {
            shared.bindings.turned.set(Some(at));
            let seconds = shared.bindings.seconds.get().max(1.0 / 1000.0);
            let [pitch, yaw, roll] = turned.map(|n| n / seconds);
            let [tilt, _, lean] = at.to_euler_yxz_radians().map(|n| n as f32);
            vec![
                ("RotationRate", [pitch, yaw, roll]),
                ("PitchRate", [pitch, 0.0, 0.0]),
                ("YawRate", [yaw, 0.0, 0.0]),
                ("RollRate", [roll, 0.0, 0.0]),
                ("PitchTilt", [tilt, 0.0, 0.0]),
                ("RollTilt", [lean, 0.0, 0.0]),
                ("SpatialOrientation", [1.0; 3]),
            ]
        }
    };
    let passing = |name: &str| name.ends_with("Rate");
    say(shared, &said, passing);
}

/// Fingers or a trackpad pinched, or the trackpad was moved over: by how much.
pub(super) fn moved(shared: &Shared, said: &[(&str, [f32; 3])]) {
    let seconds = shared.bindings.seconds.get().max(1.0 / 1000.0);
    let speeds: Vec<_> = said
        .iter()
        .map(|(name, by)| (*name, by.map(|n| n / seconds)))
        .collect();
    say(shared, &speeds, |_| true);
}

fn say(shared: &Shared, said: &[(&str, [f32; 3])], passing: impl Fn(&str) -> bool) {
    let all: Vec<Said> = said
        .iter()
        .map(|(name, value)| Said {
            key: key_number(shared, name),
            value: *value,
            passing: passing(name),
        })
        .collect();
    let mut open = true;
    for (_, actions) in contexts(shared).into_iter().rev() {
        if hear_said(shared, &all, &actions, open) {
            open = false;
        }
    }
}

/// A frame begins: the movements of the last one are over.
pub(crate) fn begin_frame(shared: &Shared, seconds: f64) {
    let state = &shared.bindings;
    state.seconds.set(seconds as f32);
    let passing = std::mem::take(&mut *state.passing.borrow_mut());
    if passing.is_empty() {
        return;
    }
    let mut changed = Vec::new();
    for key in passing {
        state.told.borrow_mut().remove(&key);
        let action = shared.model.borrow().parent(key.0).ok().flatten();
        if let Some(action) = action.filter(|action| !changed.contains(action)) {
            changed.push(action);
        }
    }
    shared.bindings.at_rest.replace(changed);
}

/// The input of a frame is delivered: an action whose movement was not taken up again is
/// at rest.
pub(crate) fn end_input(shared: &Shared) {
    for action in shared.bindings.at_rest.take() {
        settle(shared, action);
    }
}

/// What a yes or no binding says of its keys.
fn is_pressed(shared: &Shared, of: &Reader<'_>, keys: &[(u32, [f32; 3])]) -> bool {
    let own = key_of(of, "KeyCode");
    let most = keys
        .iter()
        .filter(|(key, _)| *key == own || *key == 0)
        .map(|(key, v)| match key {
            // A place is pressed while something is there.
            1033 | 1034 => v[2],
            _ => length(*v),
        })
        .fold(0.0, f32::max);
    let released = of.number("ReleasedThreshold", 0.2);
    let pressed = of.number("PressedThreshold", 0.5).max(released);
    let mut was = shared.bindings.pressed.borrow_mut();
    let before = was.get(&of.id).copied().unwrap_or(false);
    let now = if before {
        most >= released && most > 0.0
    } else {
        most > 0.0 && most >= pressed
    };
    was.insert(of.id, now);
    now
}

/// What a binding says of the keys it was told of.
fn contribution(shared: &Shared, of: &Reader<'_>, kind: Kind) -> [f32; 3] {
    let told = shared.bindings.told.borrow();
    let keys: Vec<(u32, [f32; 3])> = told
        .iter()
        .filter(|((binding, _), _)| *binding == of.id)
        .map(|((_, key), value)| (*key, *value))
        .collect();
    drop(told);
    if kind == Kind::Bool {
        return [f32::from(u8::from(is_pressed(shared, of, &keys))), 0.0, 0.0];
    }
    let own = key_of(of, "KeyCode");
    let find = |key: u32| keys.iter().find(|(own, _)| *own == key).map(|(_, v)| *v);
    let mut whole = find(own).filter(|_| own != 0).unwrap_or_default();
    if kind == Kind::Place {
        return [whole[0], whole[1], 0.0];
    }
    if matches!(own, 1033 | 1034) {
        whole[2] = 0.0;
    }
    if matches!(own, 1016 | 1017) {
        whole = shaped(of, whole);
    }
    let mut ways = [0.0; 3];
    for (name, along) in WAYS {
        let key = key_of(of, name);
        if let Some(value) = find(key).filter(|_| key != 0) {
            let much = length(value);
            ways = [0, 1, 2].map(|i| ways[i] + along[i] * much);
        }
    }
    if kind == Kind::Two {
        ways[2] = 0.0;
    }
    if kind == Kind::One {
        ways = [ways[1], 0.0, 0.0];
    }
    let long = dot(ways, ways).sqrt();
    if of.flag("ClampMagnitudeToOne", true) && long > 1.0 {
        ways = ways.map(|n| n / long);
    }
    let scale = of.number("Scale", 1.0);
    let each = match kind {
        Kind::Two => {
            let [x, y] = of.pair("Vector2Scale").unwrap_or([1.0; 2]);
            [x, y, 1.0]
        }
        Kind::Three => of.vector("Vector3Scale").unwrap_or([1.0; 3]),
        _ => [1.0; 3],
    };
    [0, 1, 2].map(|i| (whole[i] + ways[i]) * scale * each[i])
}

/// What a stick says after its dead zone and its curve.
fn shaped(of: &Reader<'_>, stick: [f32; 3]) -> [f32; 3] {
    let [nearest, farthest] = of.range("Deadzone", [0.1, 1.0]);
    let long = length(stick);
    if long <= nearest || long <= 0.0 {
        return [0.0; 3];
    }
    let share = ((long - nearest) / (farthest - nearest).max(1e-3)).min(1.0);
    let curve = of.number("ResponseCurve", 1.0).clamp(1.0, 10.0);
    // Straight at 1, and the more bent the higher: a small push says less.
    let bent = share * (1.0 + (curve - 1.0) * share) / curve;
    stick.map(|n| n / long * bent)
}

/// Works out what an action says, and tells of it if it changed.
fn settle(shared: &Shared, action: InstanceId) {
    let (kind, value) = {
        let model = shared.model.borrow();
        if model.is_a(action, ACTION) != Ok(true) {
            return;
        }
        let kind = Kind::of(&model, action);
        let mut best = [0.0; 3];
        let mut whole = None;
        for binding in bindings(&model, action) {
            let of = model.read(binding);
            let said = contribution(shared, &of, kind);
            if length(said) > length(best) {
                best = said;
            }
            let fired = shared.bindings.fired.borrow().get(&binding).cloned();
            if fired.as_ref().is_some_and(|fired| *fired != kind.rest()) {
                whole = fired;
            }
            if kind == Kind::Frame && said != [0.0; 3] {
                whole = shared.bindings.turned.get().map(Value::CFrame);
            }
        }
        (kind, whole.unwrap_or_else(|| kind.value(best)))
    };
    say_state(shared, action, kind, value);
}

/// Gives an action a state, and tells of it if it is another.
fn say_state(shared: &Shared, action: InstanceId, kind: Kind, value: Value) {
    let before = {
        let mut states = shared.bindings.states.borrow_mut();
        states.insert(action, value.clone())
    };
    if before.unwrap_or_else(|| kind.rest()) == value {
        return;
    }
    let pressed = match value {
        Value::Bool(true) => Some("Pressed"),
        Value::Bool(false) => Some("Released"),
        _ => None,
    };
    if let Some(signal) = pressed {
        fire(shared, action, signal, &[]);
    }
    fire(shared, action, "StateChanged", &[value]);
}

/// Forgets what an action's bindings were told, and says that it is at rest.
fn reset(shared: &Shared, action: InstanceId) {
    let state = &shared.bindings;
    for binding in bindings(&shared.model.borrow(), action) {
        state
            .told
            .borrow_mut()
            .retain(|(own, _), _| *own != binding);
        state.pressed.borrow_mut().remove(&binding);
        state.fired.borrow_mut().remove(&binding);
    }
    settle(shared, action);
}

pub(super) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    let reset_all: Vec<InstanceId> = {
        let model = shared.model.borrow();
        let is = |class: &str| model.is_a(id, class) == Ok(true);
        if is(BINDING) {
            model.parent(id).ok().flatten().into_iter().collect()
        } else if property == "Type" && is(ACTION) {
            drop(model);
            shared.bindings.states.borrow_mut().remove(&id);
            vec![id]
        } else if property == "Enabled" && !model.read(id).flag(property, true) {
            if is(ACTION) {
                vec![id]
            } else if is(CONTEXT) {
                let mut of = actions(&model);
                of.retain(|action| context_of(&model, *action) == Some(id));
                of
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    };
    for action in reset_all {
        reset(shared, action);
    }
}

pub(super) fn worked_out(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> Option<Value> {
    if key != "PreferredBinding" || model.is_a(id, ACTION) != Ok(true) {
        return None;
    }
    let preferred = shared.devices.preferred();
    let found = bindings(model, id).into_iter().find(|binding| {
        let of = model.read(*binding);
        let mut keys = vec![key_of(&of, "KeyCode")];
        keys.extend(WAYS.iter().map(|(way, _)| key_of(&of, way)));
        keys.retain(|key| *key != 0);
        let touch = of.instance("UIButton").is_some()
            || keys.iter().any(|key| matches!(key, 1034 | 1049 | 1050));
        match preferred {
            2 => touch,
            1 => keys.iter().any(|key| (1000..=1025).contains(key)),
            _ => keys
                .iter()
                .any(|key| *key < 1000 || matches!(key, 1026..=1033 | 1035 | 1040 | 1045 | 1048)),
        }
    });
    Some(Value::Instance(found))
}

// ----- Methods -----

/// The state a script fires, which must be of the action's kind.
fn state_arg(args: &Args, kind: Kind) -> mlua::Result<Value> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let given = from_lua(args.get(1))
        .ok()
        .and_then(|value| kind.given(value));
    given.map_or_else(
        || {
            fail(format!(
                "Fire expected a {} for the action's Type, got {}",
                kind.name(),
                script_type_name(args.get(1))
            ))
        },
        Ok,
    )
}

fn fire_action(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let kind = Kind::of(&s.model.borrow(), id);
    let value = state_arg(args, kind)?;
    if is_enabled(&s.model.borrow(), id) {
        say_state(s, id, kind, value);
    }
    nothing()
}

fn get_state(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let state = s.bindings.states.borrow().get(&id).cloned();
    let state = state.unwrap_or_else(|| Kind::of(&s.model.borrow(), id).rest());
    one(lua, s, &state)
}

fn fire_binding(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let action = {
        let model = s.model.borrow();
        if model.read(id).item("Type", 0) != 1 {
            return fail("Fire can only be called on an InputBinding whose Type is Scriptable");
        }
        let action = model.parent(id).ok().flatten();
        action.filter(|action| model.is_a(*action, ACTION) == Ok(true))
    };
    let Some(action) = action else {
        return nothing();
    };
    let kind = Kind::of(&s.model.borrow(), action);
    let value = state_arg(args, kind)?;
    if is_enabled(&s.model.borrow(), action) {
        s.bindings.fired.borrow_mut().insert(id, value);
        settle(s, action);
    }
    nothing()
}

/// How the device is held is asked of it each time, so there is nothing to begin anew.
fn recalibrate(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    nothing()
}
