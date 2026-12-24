//! The types the class data keeps as records: `PathWaypoint`, the keys of curves and
//! `Path2DControlPoint`, with the two that are values of the core and only scripts take
//! apart: `Content` and `PhysicalProperties`. `DateTime` is in [`super::date_time`].

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_classdata::{CurveKey, Record};
use placewright_core::value::{CFrame, CustomPhysicalProperties, UDim2};
use placewright_core::{made, EnumKey, Value};

use crate::runtime::call::{fail, guard, instance_of, Args};
use crate::runtime::Shared;
use crate::values::script_type_name;
use crate::values::value_types::{enum_arg, enum_number};
use crate::values::{date_time, float, from_lua, join, library, operand, Operand};

pub(crate) const INTERPOLATION: &str = "KeyInterpolationMode";
/// The numbers of `KeyInterpolationMode.Constant` and `Cubic`.
const CONSTANT: u32 = 0;
const CUBIC: u32 = 2;
/// The number of `ContentSourceType.Opaque`: of what the running game made.
const OPAQUE: u32 = 3;

fn number(n: f32) -> Value {
    Value::Number(f64::from(n))
}

fn curve_field<V: Clone>(
    key: &CurveKey<V>,
    name: &str,
    value: impl FnOnce(V) -> Value,
) -> Option<Value> {
    Some(match name {
        "Time" => number(key.time),
        "Value" => value(key.value.clone()),
        "Interpolation" => Value::enum_item(INTERPOLATION, key.interpolation),
        "LeftTangent" => key.left.map_or(Value::Nil, number),
        "RightTangent" => key.right.map_or(Value::Nil, number),
        _ => return None,
    })
}

/// A field of one of these values, or `None` if it has no such field.
pub(crate) fn field(value: &Value, key: &str) -> Option<Value> {
    let source = |number| Value::enum_item("ContentSourceType", number);
    match value {
        Value::Content(Some(uri)) if uri.starts_with(made::SCHEME) => {
            return Some(match key {
                "SourceType" => source(OPAQUE),
                "Uri" | "Object" => Value::Nil,
                _ => return None,
            })
        }
        Value::Content(uri) => {
            return Some(match key {
                "SourceType" => source(u32::from(uri.is_some())),
                "Uri" => uri.clone().map_or(Value::Nil, Value::String),
                "Object" => Value::Nil,
                _ => return None,
            })
        }
        Value::PhysicalProperties(Some(p)) => {
            return Some(number(match key {
                "Density" => p.density,
                "Friction" => p.friction,
                "Elasticity" => p.elasticity,
                "FrictionWeight" => p.friction_weight,
                "ElasticityWeight" => p.elasticity_weight,
                "AcousticAbsorption" => p.acoustic_absorption,
                _ => return None,
            }))
        }
        _ => {}
    }
    match Record::of(value)? {
        Record::DateTime(moment) => date_time::field(*moment, key),
        Record::PathWaypoint {
            position,
            action,
            label,
        } => match key {
            "Position" => Some(Value::Vector3(*position)),
            "Action" => Some(Value::enum_item("PathWaypointAction", *action)),
            "Label" => Some(Value::string(label.as_str())),
            _ => None,
        },
        Record::FloatCurveKey(k) => curve_field(k, key, number),
        Record::RotationCurveKey(k) => curve_field(k, key, Value::CFrame),
        Record::ValueCurveKey(k) => curve_field(k, key, |value| *value),
        Record::Path2DControlPoint([position, left, right]) => match key {
            "Position" => Some(Value::UDim2(*position)),
            "LeftTangent" => Some(Value::UDim2(*left)),
            "RightTangent" => Some(Value::UDim2(*right)),
            _ => None,
        },
        Record::ContentObject(id) => match key {
            "SourceType" => Some(source(2)),
            "Uri" => Some(Value::Nil),
            "Object" => Some(Value::Instance(Some(*id))),
            _ => None,
        },
    }
}

/// Sets a field of a curve's key or a control point. `None` if the value has no such
/// field that can be set.
pub(crate) fn with_field(
    shared: &Shared,
    value: &Value,
    key: &str,
    given: &LuaValue,
) -> mlua::Result<Option<Value>> {
    let Some(record) = Record::of(value) else {
        return Ok(None);
    };
    let wrong = |expected: &str| {
        fail(format!(
            "invalid argument #3 ({expected} expected, got {})",
            script_type_name(given)
        ))
    };
    let held = from_lua(given);
    let changed = match record {
        Record::FloatCurveKey(k) => match (key, &held) {
            ("Value", Ok(Value::Number(n))) => Record::FloatCurveKey(CurveKey {
                value: *n as f32,
                ..*k
            }),
            ("Value", _) => return wrong("number"),
            _ => match curve_with(shared, k, key, given)? {
                Some(key) => Record::FloatCurveKey(key),
                None => return Ok(None),
            },
        },
        Record::RotationCurveKey(k) => match (key, &held) {
            ("Value", Ok(Value::CFrame(frame))) => Record::RotationCurveKey(CurveKey {
                value: *frame,
                ..*k
            }),
            ("Value", _) => return wrong("CFrame"),
            _ => match curve_with(shared, k, key, given)? {
                Some(key) => Record::RotationCurveKey(key),
                None => return Ok(None),
            },
        },
        Record::ValueCurveKey(k) => match (key, held) {
            ("Value", Ok(value)) => Record::ValueCurveKey(CurveKey {
                value: Box::new(value),
                ..k.clone()
            }),
            ("Value", Err(_)) => return wrong("value"),
            _ => match curve_with(shared, k, key, given)? {
                Some(key) => Record::ValueCurveKey(key),
                None => return Ok(None),
            },
        },
        Record::Path2DControlPoint(points) => {
            let names = ["Position", "LeftTangent", "RightTangent"];
            let Some(index) = names.iter().position(|name| *name == key) else {
                return Ok(None);
            };
            let Ok(Value::UDim2(point)) = held else {
                return wrong("UDim2");
            };
            let mut points = *points;
            points[index] = point;
            Record::Path2DControlPoint(points)
        }
        _ => return Ok(None),
    };
    Ok(Some(changed.into()))
}

/// A key with its time, its way of going on or a tangent changed.
fn curve_with<V: Clone>(
    shared: &Shared,
    key: &CurveKey<V>,
    name: &str,
    given: &LuaValue,
) -> mlua::Result<Option<CurveKey<V>>> {
    let mut changed = key.clone();
    let slope = || match operand(given) {
        Operand::Number(n) => Ok(Some(n)),
        _ if given.is_nil() => Ok(None),
        _ => fail(format!(
            "invalid argument #3 (number expected, got {})",
            script_type_name(given)
        )),
    };
    match name {
        "Time" => changed.time = slope()?.unwrap_or(0.0),
        "Interpolation" => match enum_number(shared, given, INTERPOLATION) {
            Some(number) => {
                changed.interpolation = number;
                if number != CUBIC {
                    changed.right = None;
                }
            }
            None => {
                return fail(format!(
                    "invalid argument #3 ({INTERPOLATION} expected, got {})",
                    script_type_name(given)
                ))
            }
        },
        "LeftTangent" => changed.left = slope()?,
        "RightTangent" if key.interpolation != CUBIC => {
            return fail("RightTangent can only be set on a key whose Interpolation is Cubic")
        }
        "RightTangent" => changed.right = slope()?,
        _ => return Ok(None),
    }
    Ok(Some(changed))
}

/// What `tostring` gives for one of these values.
pub(crate) fn text(value: &Value) -> Option<String> {
    let axes = |u: &UDim2| {
        format!(
            "{{{}, {}}}, {{{}, {}}}",
            u.x.scale, u.x.offset, u.y.scale, u.y.offset
        )
    };
    match value {
        Value::Content(uri) => return Some(uri.as_deref().unwrap_or_default().to_owned()),
        Value::PhysicalProperties(Some(p)) => {
            return Some(join(&[
                p.density,
                p.friction,
                p.elasticity,
                p.friction_weight,
                p.elasticity_weight,
                p.acoustic_absorption,
            ]))
        }
        _ => {}
    }
    Some(match Record::of(value)? {
        Record::DateTime(moment) => moment.to_string(),
        Record::PathWaypoint {
            position,
            action,
            label,
        } => format!("{{{}}}, {action}, {label}", join(position)),
        Record::FloatCurveKey(k) => format!("{}, {}", k.time, k.value),
        Record::RotationCurveKey(k) => {
            format!("{}, {}", k.time, join(k.value.rotation.as_flattened()))
        }
        Record::ValueCurveKey(k) => k.time.to_string(),
        Record::Path2DControlPoint(points) => {
            points.iter().map(axes).collect::<Vec<_>>().join(", ")
        }
        Record::ContentObject(_) => "Content".to_owned(),
    })
}

// ----- Constructors -----

fn key<V>(shared: &Shared, args: &Args, value: V, default: u32) -> mlua::Result<CurveKey<V>> {
    Ok(CurveKey {
        time: args.number(0)? as f32,
        value,
        interpolation: enum_arg(shared, args, 2, INTERPOLATION, default)?,
        left: None,
        right: None,
    })
}

fn frame_arg(args: &Args, index: usize) -> mlua::Result<CFrame> {
    match operand(args.get(index)) {
        Operand::CFrame(frame) => Ok(frame),
        _ => args.bad(index, "CFrame"),
    }
}

fn new_waypoint(shared: &Shared, args: &Args) -> mlua::Result<Value> {
    let position = match operand(args.get(0)) {
        Operand::Vector3(v) => v,
        _ if args.get(0).is_nil() => [0.0; 3],
        _ => return args.bad(0, "Vector3"),
    };
    let label = if args.get(2).is_nil() {
        String::new()
    } else {
        args.string(2)?
    };
    Ok(Record::PathWaypoint {
        position,
        action: enum_arg(shared, args, 1, "PathWaypointAction", 0)?,
        label,
    }
    .into())
}

fn new_control_point(args: &Args) -> mlua::Result<Value> {
    let mut points = [UDim2::default(); 3];
    for (index, point) in points.iter_mut().enumerate() {
        match from_lua(args.get(index)) {
            Ok(Value::UDim2(given)) => *point = given,
            Ok(Value::Nil) => {}
            _ => return args.bad(index, "UDim2"),
        }
    }
    Ok(Record::Path2DControlPoint(points).into())
}

fn new_physical(shared: &Shared, args: &Args) -> mlua::Result<Value> {
    if let Some(material) = args
        .get(0)
        .is_userdata()
        .then(|| enum_number(shared, args.get(0), "Material"))
        .flatten()
    {
        let model = shared.model.borrow();
        let item = model
            .class_db()
            .enum_item("Material", EnumKey::Number(material));
        let name = item.map(|item| item.name.clone()).unwrap_or_default();
        return Ok(Value::PhysicalProperties(Some(
            placewright_core::material::physical(&name),
        )));
    }
    let part = |index: usize, default: Option<f64>, least: f32, most: f32| {
        let given = match default {
            Some(default) => args.number_or(index, default)?,
            None => args.number(index)?,
        };
        Ok::<f32, mlua::Error>((given as f32).clamp(least, most))
    };
    Ok(Value::PhysicalProperties(Some(CustomPhysicalProperties {
        density: part(0, None, 0.0001, 100.0)?,
        friction: part(1, None, 0.0, 2.0)?,
        elasticity: part(2, None, 0.0, 1.0)?,
        friction_weight: part(3, Some(1.0), 0.0, 100.0)?,
        elasticity_weight: part(4, Some(1.0), 0.0, 100.0)?,
        acoustic_absorption: part(5, Some(1.0), 0.0, 1.0)?,
    })))
}

fn content(uri: String) -> Value {
    Value::Content((!uri.is_empty()).then(|| uri.into()))
}

fn content_of_asset(args: &Args) -> mlua::Result<Value> {
    let id = args.number(0)?;
    if !id.is_finite() {
        return fail("The asset id must be a finite number");
    }
    if id == 0.0 {
        return Ok(Value::Content(None));
    }
    Ok(content(format!("rbxassetid://{id}")))
}

/// Adds the constructors to the libraries.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, libraries: &Table) -> mlua::Result<()> {
    type Make = fn(&Shared, &Args) -> mlua::Result<Value>;
    let all: [(&'static str, &[(&'static str, Make)]); 7] = [
        ("PathWaypoint", &[("new", new_waypoint)]),
        (
            "FloatCurveKey",
            &[("new", |shared, args| {
                let key = key(shared, args, float(args, 1)?, CUBIC)?;
                Ok(Record::FloatCurveKey(key).into())
            })],
        ),
        (
            "RotationCurveKey",
            &[("new", |shared, args| {
                let key = key(shared, args, frame_arg(args, 1)?, CUBIC)?;
                Ok(Record::RotationCurveKey(key).into())
            })],
        ),
        (
            "ValueCurveKey",
            &[("new", |shared, args| {
                let value = from_lua(args.get(1)).or_else(|_| args.bad(1, "value"))?;
                let key = key(shared, args, Box::new(value), CONSTANT)?;
                Ok(Record::ValueCurveKey(key).into())
            })],
        ),
        (
            "Path2DControlPoint",
            &[("new", |_, args| new_control_point(args))],
        ),
        ("PhysicalProperties", &[("new", new_physical)]),
        (
            "Content",
            &[
                ("fromUri", |_, args| Ok(content(args.string(0)?))),
                ("fromAssetId", |_, args| content_of_asset(args)),
                ("fromObject", |shared, args| {
                    match instance_of(args.get(0)) {
                        Some(id) => Ok(crate::solid::content_of(shared, id)),
                        None => args.bad(0, "Object"),
                    }
                }),
            ],
        ),
    ];
    for (type_name, makers) in all {
        let table = library(lua, Vec::new())?;
        for &(name, make) in makers {
            let s = shared.clone();
            let function = guard(lua, name, move |lua, args| s.to_lua(lua, &make(&s, &args)?))?;
            table.raw_set(name, function)?;
        }
        libraries.raw_set(type_name, table)?;
    }
    Ok(())
}
