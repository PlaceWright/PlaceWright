//! The keys of curves as scripts hold them: `FloatCurveKey`, `RotationCurveKey` and
//! `ValueCurveKey`.

use std::rc::Rc;

use mlua::Value as LuaValue;
use placewright_core::value::{CFrame, OtherValue};
use placewright_core::Value;
use placewright_rig::curve::{CurveKey, Interpolation};

use crate::runtime::call::{cannot_cast, fail};
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::values::value_types::enum_number;

pub(super) const FLOAT_KEY: &str = "FloatCurveKey";
pub(super) const ROTATION_KEY: &str = "RotationCurveKey";
pub(super) const VALUE_KEY: &str = "ValueCurveKey";
pub(super) const MODE: &str = "KeyInterpolationMode";

/// A key as a script holds it.
pub(super) fn key_value<V: 'static>(name: &str, key: CurveKey<V>) -> Value {
    Value::Other(OtherValue {
        type_name: name.into(),
        payload: Rc::new(key),
    })
}

/// The key of this kind that a value holds.
pub(super) fn key_of<V: Clone + 'static>(value: &Value) -> Option<CurveKey<V>> {
    match value {
        Value::Other(other) => other.payload.downcast_ref::<CurveKey<V>>().cloned(),
        _ => None,
    }
}

/// A field that both kinds of key have.
fn shared_field<V>(key: &CurveKey<V>, field: &str) -> Option<Value> {
    let tangent = |slope: Option<f64>| slope.map_or(Value::Nil, Value::Number);
    Some(match field {
        "Time" => Value::Number(key.time),
        "Interpolation" => Value::enum_item(MODE, key.interpolation.number()),
        "LeftTangent" => tangent(key.left),
        "RightTangent" => tangent(key.right),
        _ => return None,
    })
}

/// A field of a curve's key, or `None` if the value is not one or has no such field.
pub(crate) fn key_field(value: &Value, field: &str) -> Option<Value> {
    if let Some(key) = key_of::<f64>(value) {
        return match field {
            "Value" => Some(Value::Number(key.value)),
            _ => shared_field(&key, field),
        };
    }
    if let Some(key) = key_of::<Value>(value) {
        return match field {
            "Value" => Some(key.value),
            _ => shared_field(&key, field),
        };
    }
    let key = key_of::<[f64; 4]>(value)?;
    match field {
        "Value" => Some(Value::CFrame(CFrame::from_quaternion([0.0; 3], key.value))),
        _ => shared_field(&key, field),
    }
}

/// A key with one of the fields both kinds have set. `None` for another field.
fn with_shared_field<V>(
    shared: &Shared,
    mut key: CurveKey<V>,
    field: &str,
    given: &LuaValue,
) -> mlua::Result<Option<CurveKey<V>>> {
    let number = |what: &str| match from_lua(given) {
        Ok(Value::Number(n)) => Ok(n),
        _ => cannot_cast(given, what),
    };
    match field {
        "Time" => key.time = number("float")?,
        "Interpolation" => {
            let mode = enum_number(shared, given, MODE).and_then(Interpolation::from_number);
            let Some(mode) = mode else {
                return cannot_cast(given, MODE);
            };
            key.interpolation = mode;
            if mode != Interpolation::Cubic {
                key.right = None;
            }
        }
        "LeftTangent" if given.is_nil() => key.left = None,
        "RightTangent" if given.is_nil() => key.right = None,
        "LeftTangent" => key.left = Some(number("float")?),
        "RightTangent" if key.interpolation != Interpolation::Cubic => {
            return fail("RightTangent can only be set on a key whose Interpolation is Cubic");
        }
        "RightTangent" => key.right = Some(number("float")?),
        _ => return Ok(None),
    }
    Ok(Some(key))
}

/// A curve's key with a field set, or `None` if the value is not one or has no such
/// field.
pub(crate) fn set_key_field(
    shared: &Shared,
    value: &Value,
    field: &str,
    given: &LuaValue,
) -> mlua::Result<Option<Value>> {
    if let Some(mut key) = key_of::<f64>(value) {
        if field == "Value" {
            match from_lua(given) {
                Ok(Value::Number(n)) => key.value = n,
                _ => return cannot_cast(given, "float"),
            }
            return Ok(Some(key_value(FLOAT_KEY, key)));
        }
        let changed = with_shared_field(shared, key, field, given)?;
        return Ok(changed.map(|key| key_value(FLOAT_KEY, key)));
    }
    if let Some(mut key) = key_of::<Value>(value) {
        if field == "Value" {
            key.value = any(given)?;
            return Ok(Some(key_value(VALUE_KEY, key)));
        }
        let changed = with_shared_field(shared, key, field, given)?;
        return Ok(changed.map(|key| key_value(VALUE_KEY, key)));
    }
    let Some(mut key) = key_of::<[f64; 4]>(value) else {
        return Ok(None);
    };
    if field == "Value" {
        match from_lua(given) {
            Ok(Value::CFrame(frame)) => key.value = frame.to_quaternion(),
            _ => return cannot_cast(given, "CoordinateFrame"),
        }
        return Ok(Some(key_value(ROTATION_KEY, key)));
    }
    let changed = with_shared_field(shared, key, field, given)?;
    Ok(changed.map(|key| key_value(ROTATION_KEY, key)))
}

/// A value of any type a key can hold.
pub(super) fn any(given: &LuaValue) -> mlua::Result<Value> {
    from_lua(given).or_else(|_| cannot_cast(given, "Variant"))
}
