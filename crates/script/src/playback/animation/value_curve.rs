//! The `ValueCurve` and its `ValueCurveKey`: a curve of values of any one type.
//!
//! Its keys are kept as they are given. The bytes a file keeps them in are not
//! documented, so a curve that comes from a file has none.

use std::rc::Rc;

use placewright_core::tween::interpolate;
use placewright_core::value::vector::mix;
use placewright_core::value::{NumberRange, OtherValue};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::curve::{find, CurveKey, Interpolation, Place};
use placewright_rig::KEYS_PROPERTY;

use super::curves::Kept;
use crate::runtime::call::or_fail;
use crate::runtime::{OutputLevel, Shared};

/// A key of a `ValueCurve`.
pub(super) type ValueKey = CurveKey<Value>;

/// The name of the value a curve keeps its keys in.
const KEYS: &str = "ValueCurveKeys";

impl Kept for ValueKey {
    const CURVE: &'static str = "ValueCurve";

    fn read(_: &[u8]) -> Option<Vec<Self>> {
        None
    }

    fn write(_: &[Self]) -> Vec<u8> {
        Vec::new()
    }

    fn kept(model: &DataModel, curve: InstanceId) -> Rc<Vec<Self>> {
        let kept = match model.read(curve).stored(KEYS_PROPERTY) {
            Some(Value::Other(kept)) => kept.payload.clone().downcast().ok(),
            _ => None,
        };
        kept.unwrap_or_default()
    }

    fn set_keys(s: &Shared, curve: InstanceId, keys: Vec<Self>) -> mlua::Result<()> {
        let kept = Value::Other(OtherValue {
            type_name: KEYS.into(),
            payload: Rc::new(keys),
        });
        let mut model = s.model.borrow_mut();
        or_fail(model.set_unchecked(curve, KEYS_PROPERTY, kept))
    }

    fn agree(s: &Shared, there: &[Self], new: &[Self]) -> bool {
        let mut all = there.iter().chain(new).map(|key| key.value.type_name());
        let Some(first) = all.next() else {
            return true;
        };
        let other = all.find(|other| *other != first);
        if let Some(other) = other {
            let text = format!("ValueCurve: a key of type {other} cannot go with keys of {first}");
            s.emit(OutputLevel::Warn, &text);
        }
        other.is_none()
    }
}

/// The type of the values in a curve, as `typeof` names it, or `Nil` for one with no
/// keys.
pub(super) fn value_type(model: &DataModel, curve: InstanceId) -> Value {
    let keys = ValueKey::kept(model, curve);
    Value::string(keys.first().map_or("Nil", |key| key.value.type_name()))
}

/// The value of a curve at a time. A value of a type with nothing between two of its
/// values holds until the next key.
pub(super) fn value_at(keys: &[ValueKey], time: f64) -> Option<Value> {
    Some(match find(keys, time)? {
        Place::At(key) => key.value.clone(),
        Place::Between(a, _, _) if a.interpolation == Interpolation::Constant => a.value.clone(),
        Place::Between(a, b, t) => match (&a.value, &b.value) {
            (Value::Number(from), Value::Number(to)) => Value::Number(a.between(b, *from, *to, t)),
            // As with a turn: the spline gives how much of the way is done.
            (Value::NumberRange(from), Value::NumberRange(to)) => {
                let share = a.between(b, 0.0, 1.0, t) as f32;
                Value::NumberRange(NumberRange {
                    min: mix(from.min, to.min, share),
                    max: mix(from.max, to.max, share),
                })
            }
            _ if blends(&a.value) => {
                let share = a.between(b, 0.0, 1.0, t);
                interpolate(&a.value, &b.value, share).unwrap_or_else(|| a.value.clone())
            }
            _ => a.value.clone(),
        },
    })
}

/// Whether there is something between two values of this value's type.
fn blends(value: &Value) -> bool {
    matches!(
        value,
        Value::Vector2(_)
            | Value::Vector3(_)
            | Value::CFrame(_)
            | Value::Color3(_)
            | Value::UDim(_)
            | Value::UDim2(_)
            | Value::Rect(_)
    )
}
