//! The keys of curves as scripts hold them, `FloatCurveKey`, `RotationCurveKey` and
//! `ValueCurveKey`, and as a curve works with them.

use placewright_classdata::{CurveKey as ScriptKey, Record};
use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_rig::curve::{CurveKey, Interpolation};

/// What a key of a curve holds, with the type a script has for such a key.
pub(super) trait KeyValue: Clone + 'static {
    /// The name of the script's type.
    const KEY: &'static str;
    /// The key as a script holds it.
    fn record(key: CurveKey<Self>) -> Record;
    /// The key a script holds, if it is of this type.
    fn key(record: &Record) -> Option<CurveKey<Self>>;
}

impl KeyValue for f64 {
    const KEY: &'static str = "FloatCurveKey";

    fn record(key: CurveKey<f64>) -> Record {
        Record::FloatCurveKey(to_script(key, |value| value as f32))
    }

    fn key(record: &Record) -> Option<CurveKey<f64>> {
        match record {
            Record::FloatCurveKey(key) => Some(from_script(key, |value| f64::from(*value))),
            _ => None,
        }
    }
}

impl KeyValue for [f64; 4] {
    const KEY: &'static str = "RotationCurveKey";

    fn record(key: CurveKey<[f64; 4]>) -> Record {
        let turn = |turn| CFrame::from_quaternion([0.0; 3], turn);
        Record::RotationCurveKey(to_script(key, turn))
    }

    fn key(record: &Record) -> Option<CurveKey<[f64; 4]>> {
        match record {
            Record::RotationCurveKey(key) => Some(from_script(key, CFrame::to_quaternion)),
            _ => None,
        }
    }
}

impl KeyValue for Value {
    const KEY: &'static str = "ValueCurveKey";

    fn record(key: CurveKey<Value>) -> Record {
        Record::ValueCurveKey(to_script(key, Box::new))
    }

    fn key(record: &Record) -> Option<CurveKey<Value>> {
        match record {
            Record::ValueCurveKey(key) => Some(from_script(key, |value| (**value).clone())),
            _ => None,
        }
    }
}

fn to_script<V, S>(key: CurveKey<V>, value: impl FnOnce(V) -> S) -> ScriptKey<S> {
    ScriptKey {
        time: key.time as f32,
        value: value(key.value),
        interpolation: key.interpolation.number(),
        left: key.left.map(|slope| slope as f32),
        right: key.right.map(|slope| slope as f32),
    }
}

fn from_script<V, S>(key: &ScriptKey<S>, value: impl FnOnce(&S) -> V) -> CurveKey<V> {
    CurveKey {
        time: f64::from(key.time),
        value: value(&key.value),
        interpolation: Interpolation::from_number(key.interpolation).unwrap_or_default(),
        left: key.left.map(f64::from),
        right: key.right.map(f64::from),
    }
}
