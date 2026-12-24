//! Working out what an action says from what its bindings were told, and telling of it.

use placewright_core::value::vector::{dot, length};
use placewright_core::{InstanceId, Reader, Value};

use super::{bindings, key_of, Kind, ACTION, WAYS};
use crate::runtime::signal::fire;
use crate::runtime::Shared;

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
pub(super) fn settle(shared: &Shared, action: InstanceId) {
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
pub(super) fn say_state(shared: &Shared, action: InstanceId, kind: Kind, value: Value) {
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
