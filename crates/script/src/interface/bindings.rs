//! The input action system: `InputContext`, `InputAction` and `InputBinding`. An input
//! reaches the bindings that name it; what an action says is worked out from its
//! bindings, and told when it changes.

mod hearing;
mod methods;
mod settling;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Reader, Value};

use super::Methods;
use crate::runtime::Shared;

pub(super) use hearing::{button, hear, moved, note, sensed};
use methods::{fire_action, fire_binding, get_state, recalibrate};
use settling::settle;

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

fn key_of(of: &Reader<'_>, property: &str) -> u32 {
    of.item(property, 0)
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
