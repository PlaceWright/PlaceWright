//! The value objects: `IntValue`, `ObjectValue` and the others, each of which keeps one
//! value of its own, and the two older ones whose value stays between two others.

use crate::tree::datamodel::{DataModel, InstanceId};
use crate::value::Value;

/// The class every value object derives from.
pub const CLASS: &str = "ValueBase";

/// The property the value is in.
pub const VALUE: &str = "Value";

/// The two whose value stays between their `MinValue` and `MaxValue`.
pub const CONSTRAINED: [&str; 2] = ["IntConstrainedValue", "DoubleConstrainedValue"];

/// What a value set on a constrained value object becomes: the nearest one it allows.
/// `None` for any other property or class, whose value is set as it is.
pub fn constrained(
    model: &DataModel,
    id: InstanceId,
    property: &str,
    value: &Value,
) -> Option<Value> {
    if !matches!(property, "Value" | "ConstrainedValue") {
        return None;
    }
    let of = model.read(id);
    if !CONSTRAINED.iter().any(|class| of.is(class)) {
        return None;
    }
    let given = match value {
        Value::Number(n) => *n,
        Value::Int(n) => *n as f64,
        _ => return None,
    };
    let least = of.wide_number("MinValue", f64::NEG_INFINITY);
    let most = of.wide_number("MaxValue", f64::INFINITY);
    Some(Value::Number(given.min(most).max(least)))
}

/// Brings a constrained value object's value back between its limits, after one of them
/// was set.
pub fn limits_set(model: &mut DataModel, id: InstanceId, property: &str) {
    if !matches!(property, "MinValue" | "MaxValue") {
        return;
    }
    let Ok(now) = model.get(id, VALUE) else {
        return;
    };
    if let Some(kept) = constrained(model, id, VALUE, &now) {
        // Fails only for an instance already gone.
        let _ = model.set(id, VALUE, kept);
    }
}
