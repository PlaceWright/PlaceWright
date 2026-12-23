//! The data types a script makes that no property of the bundled class data has: dates,
//! waypoints and the keys of curves. The core has no variant for them, so each is a
//! `Value::Other` that keeps a [`Record`].

use placewright_core::value::{CFrame, OtherValue, UDim, UDim2};
use placewright_core::{InstanceId, Value};

use crate::wire::{floats, Fields};

/// One point of a curve over time: what `FloatCurveKey` and `RotationCurveKey` share.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurveKey<V> {
    /// When, in seconds.
    pub time: f32,
    /// What the curve is then.
    pub value: V,
    /// The number of the `Enum.KeyInterpolationMode` item for the way to the next key.
    pub interpolation: u32,
    /// The slope into this key, if it was given.
    pub left: Option<f32>,
    /// The slope out of this key, if it was given.
    pub right: Option<f32>,
}

/// A value of a data type of its own.
#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    /// `DateTime`: milliseconds since the start of 1970, UTC.
    DateTime(i64),
    /// `PathWaypoint`.
    PathWaypoint {
        /// Where.
        position: [f32; 3],
        /// The number of the `Enum.PathWaypointAction` item.
        action: u32,
        /// What the path crosses there.
        label: String,
    },
    /// `FloatCurveKey`.
    FloatCurveKey(CurveKey<f32>),
    /// `RotationCurveKey`.
    RotationCurveKey(CurveKey<CFrame>),
    /// `ValueCurveKey`.
    ValueCurveKey(CurveKey<Box<Value>>),
    /// `Path2DControlPoint`: a position and its two tangents.
    Path2DControlPoint([UDim2; 3]),
    /// A `Content` that is an object instead of a URI.
    ContentObject(InstanceId),
}

impl Record {
    /// The type name a script sees.
    pub fn type_name(&self) -> &'static str {
        match self {
            Record::DateTime(_) => "DateTime",
            Record::PathWaypoint { .. } => "PathWaypoint",
            Record::FloatCurveKey(_) => "FloatCurveKey",
            Record::RotationCurveKey(_) => "RotationCurveKey",
            Record::ValueCurveKey(_) => "ValueCurveKey",
            Record::Path2DControlPoint(_) => "Path2DControlPoint",
            Record::ContentObject(_) => "Content",
        }
    }

    /// The record a value keeps, if it is one.
    pub fn of(value: &Value) -> Option<&Record> {
        match value {
            Value::Other(other) => other.payload(),
            _ => None,
        }
    }

    /// The fields' bytes, for sending the value; see [`crate::wire`]. `None` for one
    /// that means something on this side alone.
    pub(crate) fn encode(&self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        match self {
            Record::DateTime(milliseconds) => out.extend(milliseconds.to_le_bytes()),
            Record::PathWaypoint {
                position,
                action,
                label,
            } => {
                floats(&mut out, position);
                out.extend(action.to_le_bytes());
                out.extend_from_slice(label.as_bytes());
            }
            Record::FloatCurveKey(key) => {
                curve(&mut out, key);
                floats(&mut out, &[key.value]);
            }
            Record::RotationCurveKey(key) => {
                curve(&mut out, key);
                floats(&mut out, &key.value.position);
                floats(&mut out, key.value.rotation.as_flattened());
            }
            Record::Path2DControlPoint(points) => {
                for axis in points.iter().flat_map(|point| [point.x, point.y]) {
                    floats(&mut out, &[axis.scale]);
                    out.extend(axis.offset.to_le_bytes());
                }
            }
            Record::ValueCurveKey(_) | Record::ContentObject(_) => return None,
        }
        Some(out)
    }

    /// The record of that type name from the bytes [`encode`](Self::encode) wrote.
    pub(crate) fn decode(type_name: &str, bytes: &[u8]) -> Option<Record> {
        let mut fields = Fields(bytes);
        Some(match type_name {
            "DateTime" => Record::DateTime(i64::from_le_bytes(fields.take()?)),
            "PathWaypoint" => Record::PathWaypoint {
                position: fields.floats()?,
                action: u32::from_le_bytes(fields.take()?),
                label: String::from_utf8(fields.0.to_vec()).ok()?,
            },
            "FloatCurveKey" => {
                let key = read_curve(&mut fields)?;
                let [value] = fields.floats()?;
                Record::FloatCurveKey(key.with(value))
            }
            "RotationCurveKey" => {
                let key = read_curve(&mut fields)?;
                let position = fields.floats()?;
                let rotation = [fields.floats()?, fields.floats()?, fields.floats()?];
                Record::RotationCurveKey(key.with(CFrame { position, rotation }))
            }
            "Path2DControlPoint" => {
                let mut points = [UDim2::default(); 3];
                for axis in points.iter_mut().flat_map(|p| [&mut p.x, &mut p.y]) {
                    let [scale] = fields.floats()?;
                    *axis = UDim {
                        scale,
                        offset: i32::from_le_bytes(fields.take()?),
                    };
                }
                Record::Path2DControlPoint(points)
            }
            _ => return None,
        })
    }
}

impl From<Record> for Value {
    fn from(record: Record) -> Value {
        Value::Other(OtherValue::new(record.type_name(), record))
    }
}

impl<V> CurveKey<V> {
    /// The same key with another value.
    fn with<T>(self, value: T) -> CurveKey<T> {
        CurveKey {
            time: self.time,
            value,
            interpolation: self.interpolation,
            left: self.left,
            right: self.right,
        }
    }
}

/// What keys share: the time, the interpolation, and each tangent with a flag before it.
fn curve<V>(out: &mut Vec<u8>, key: &CurveKey<V>) {
    floats(out, &[key.time]);
    out.extend(key.interpolation.to_le_bytes());
    for tangent in [key.left, key.right] {
        out.push(u8::from(tangent.is_some()));
        floats(out, &[tangent.unwrap_or(0.0)]);
    }
}

fn read_curve(fields: &mut Fields<'_>) -> Option<CurveKey<()>> {
    let [time] = fields.floats()?;
    let interpolation = u32::from_le_bytes(fields.take()?);
    let mut tangent = || {
        let given = fields.take::<1>()?[0] != 0;
        let [slope] = fields.floats()?;
        Some(given.then_some(slope))
    };
    Some(CurveKey {
        time,
        value: (),
        interpolation,
        left: tangent()?,
        right: tangent()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode_other, encode_other};

    #[test]
    fn records_cross_whole() {
        let key = CurveKey {
            time: 0.5,
            value: 2.0,
            interpolation: 2,
            left: None,
            right: Some(-1.0),
        };
        let axis = |scale, offset| UDim { scale, offset };
        let point = UDim2 {
            x: axis(0.5, -3),
            y: axis(0.25, 9),
        };
        for record in [
            Record::DateTime(-1_234_567_890_123),
            Record::PathWaypoint {
                position: [1.0, 2.0, 3.0],
                action: 1,
                label: "Jump".to_owned(),
            },
            Record::FloatCurveKey(key),
            Record::RotationCurveKey(key.with(CFrame::from_orientation([10.0, 20.0, 30.0]))),
            Record::Path2DControlPoint([point, UDim2::default(), point]),
        ] {
            let value = Value::from(record.clone());
            let Value::Other(other) = &value else {
                unreachable!()
            };
            let bytes = encode_other(other).unwrap();
            let back = decode_other(record.type_name(), &bytes).unwrap();
            assert_eq!(back, value);
            assert_eq!(Record::of(&back), Some(&record));
        }
        assert!(decode_other("DateTime", &[1, 2]).is_none());
    }
}
