//! The methods of vectors and frames, and the constructors of `CFrame`.

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_classdata::Record;
use placewright_core::value::vector::{between, cross, dot, length};
use placewright_core::value::{CFrame, RotationOrder};
use placewright_core::Value;

use crate::runtime::call::{fail, guard, not_its_method, Args};
use crate::runtime::Shared;
use crate::services::secret;
use crate::values::value_types::enum_arg;
use crate::values::{date_time, region, small_types, value_types};
use crate::values::{float, from_lua, library, operand, script_type_name, Operand};

/// The methods both kinds of vector have.
const VECTOR_METHODS: [&str; 11] = [
    "Dot", "Cross", "Lerp", "FuzzyEq", "Angle", "Max", "Min", "Abs", "Ceil", "Floor", "Sign",
];
const FRAME_METHODS: [&str; 17] = [
    "Inverse",
    "Lerp",
    "ToWorldSpace",
    "ToObjectSpace",
    "PointToWorldSpace",
    "PointToObjectSpace",
    "VectorToWorldSpace",
    "VectorToObjectSpace",
    "GetComponents",
    "Orthonormalize",
    "ToEulerAngles",
    "ToAxisAngle",
    "AngleBetween",
    "ToEulerAnglesXYZ",
    "ToEulerAnglesYXZ",
    "ToOrientation",
    "FuzzyEq",
];

/// Whether values of this type have a method of that name.
pub(crate) fn is_method(value: &Value, name: &str) -> bool {
    let name = crate::values::current_name(value, name);
    match value {
        Value::Vector3(_) | Value::Vector2(_) => VECTOR_METHODS.contains(&name),
        Value::CFrame(_) => FRAME_METHODS.contains(&name),
        Value::Other(_) => {
            region::has_method(value, name)
                || small_types::has_method(value, name)
                || secret::has_method(value, name)
                || (matches!(Record::of(value), Some(Record::DateTime(_)))
                    && date_time::METHODS.contains(&name))
        }
        Value::Enum(_) => name == "IsA",
        _ => value_types::has_method(value, name),
    }
}

/// The arguments of one method call. Index 0 of `args` is the method's name and index
/// 1 the value it is called on, so the script's argument `n` is at `n + 1`.
pub(crate) struct Call<'a> {
    pub(crate) name: &'a str,
    pub(crate) args: &'a Args,
}

impl Call<'_> {
    pub(crate) fn wrong<T>(&self, index: usize, expected: &str) -> mlua::Result<T> {
        let value = self.args.get(index + 1);
        if value.is_nil() {
            fail(format!(
                "missing argument #{} ({expected} expected)",
                index + 1
            ))
        } else {
            fail(format!(
                "invalid argument #{} to '{}' ({expected} expected, got {})",
                index + 1,
                self.name,
                script_type_name(value)
            ))
        }
    }

    pub(crate) fn vector3(&self, index: usize) -> mlua::Result<[f32; 3]> {
        match operand(self.args.get(index + 1)) {
            Operand::Vector3(v) => Ok(v),
            _ => self.wrong(index, "Vector3"),
        }
    }

    fn vector2(&self, index: usize) -> mlua::Result<[f32; 2]> {
        match operand(self.args.get(index + 1)) {
            Operand::Vector2(v) => Ok(v),
            _ => self.wrong(index, "Vector2"),
        }
    }

    fn frame(&self, index: usize) -> mlua::Result<CFrame> {
        match operand(self.args.get(index + 1)) {
            Operand::CFrame(frame) => Ok(frame),
            _ => self.wrong(index, "CFrame"),
        }
    }

    pub(crate) fn number(&self, index: usize) -> mlua::Result<f64> {
        match self.args.get(index + 1) {
            LuaValue::Integer(n) => Ok(*n as f64),
            LuaValue::Number(n) => Ok(*n),
            _ => self.wrong(index, "number"),
        }
    }

    pub(crate) fn string(&self, index: usize) -> mlua::Result<String> {
        match self.args.get(index + 1) {
            LuaValue::String(text) => Ok(text.to_string_lossy()),
            _ => self.wrong(index, "string"),
        }
    }

    fn number_or(&self, index: usize, default: f64) -> mlua::Result<f64> {
        if self.args.get(index + 1).is_nil() {
            Ok(default)
        } else {
            self.number(index)
        }
    }

    /// How many arguments follow the value the method is called on.
    pub(crate) fn count(&self) -> usize {
        self.args.all().len().saturating_sub(2)
    }
}

/// What a method gives back.
pub(crate) enum Out {
    Value(Value),
    Number(f64),
    Bool(bool),
    Numbers(Vec<f64>),
    Values(Vec<Value>),
    Lua(LuaValue),
}

fn near(a: &[f32], b: &[f32], epsilon: f32) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= epsilon)
}

/// `Abs`, `Ceil`, `Floor` and `Sign`: what each does to one component.
fn by_component(name: &str) -> Option<fn(f32) -> f32> {
    Some(match name {
        "Abs" => f32::abs,
        "Ceil" => f32::ceil,
        "Floor" => f32::floor,
        "Sign" => |n| {
            if n == 0.0 || n.is_nan() {
                0.0
            } else {
                n.signum()
            }
        },
        _ => return None,
    })
}

/// The largest or smallest of each component of some vectors.
fn extreme<const N: usize>(
    first: [f32; N],
    others: impl Iterator<Item = mlua::Result<[f32; N]>>,
    pick: fn(f32, f32) -> f32,
) -> mlua::Result<[f32; N]> {
    let mut out = first;
    for other in others {
        for (x, y) in out.iter_mut().zip(other?) {
            *x = pick(*x, y);
        }
    }
    Ok(out)
}

/// `Vector2.max` and `Vector2.min`: the older functions of the library.
pub(crate) fn vector2_extreme(args: &Args, pick: fn(f32, f32) -> f32) -> mlua::Result<Value> {
    let at = |index| match operand(args.get(index)) {
        Operand::Vector2(v) => Ok(v),
        _ => args.bad(index, "Vector2"),
    };
    let others = (1..args.all().len()).map(at);
    Ok(Value::Vector2(extreme(at(0)?, others, pick)?))
}

/// `Vector3.max` and `Vector3.min`, as [`vector2_extreme`].
pub(crate) fn vector3_extreme(args: &Args, pick: fn(f32, f32) -> f32) -> mlua::Result<Value> {
    let at = |index| match operand(args.get(index)) {
        Operand::Vector3(v) => Ok(v),
        _ => args.bad(index, "Vector3"),
    };
    let others = (1..args.all().len()).map(at);
    Ok(Value::Vector3(extreme(at(0)?, others, pick)?))
}

fn vector3_method(call: &Call, v: [f32; 3]) -> mlua::Result<Out> {
    if let Some(f) = by_component(call.name) {
        return Ok(Out::Value(Value::Vector3(v.map(f))));
    }
    Ok(match call.name {
        "Dot" => Out::Number(f64::from(dot(v, call.vector3(1)?))),
        "Cross" => Out::Value(Value::Vector3(cross(v, call.vector3(1)?))),
        "Lerp" => {
            let goal = call.vector3(1)?;
            Out::Value(Value::Vector3(between(v, goal, call.number(2)? as f32)))
        }
        "FuzzyEq" => {
            let other = call.vector3(1)?;
            Out::Bool(near(&v, &other, call.number_or(2, 1e-5)? as f32))
        }
        "Angle" => {
            let other = call.vector3(1)?;
            let lengths = length(v) * length(other);
            let angle = (dot(v, other) / lengths).clamp(-1.0, 1.0).acos();
            // Seen against the axis, a turn the other way round is negative.
            let backward = !call.args.get(3).is_nil() && {
                let axis = call.vector3(2)?;
                dot(cross(v, other), axis) < 0.0
            };
            Out::Number(f64::from(if backward { -angle } else { angle }))
        }
        "Max" | "Min" => {
            let pick: fn(f32, f32) -> f32 = if call.name == "Max" {
                f32::max
            } else {
                f32::min
            };
            let others = (1..=call.count().max(1)).map(|index| call.vector3(index));
            Out::Value(Value::Vector3(extreme(v, others, pick)?))
        }
        _ => return fail(format!("{} is not a valid member of Vector3", call.name)),
    })
}

fn vector2_method(call: &Call, v: [f32; 2]) -> mlua::Result<Out> {
    if let Some(f) = by_component(call.name) {
        return Ok(Out::Value(Value::Vector2(v.map(f))));
    }
    Ok(match call.name {
        "Dot" => Out::Number(f64::from(dot(v, call.vector2(1)?))),
        "Cross" => {
            let other = call.vector2(1)?;
            Out::Number(f64::from(v[0] * other[1] - v[1] * other[0]))
        }
        "Lerp" => {
            let goal = call.vector2(1)?;
            Out::Value(Value::Vector2(between(v, goal, call.number(2)? as f32)))
        }
        "FuzzyEq" => {
            let other = call.vector2(1)?;
            Out::Bool(near(&v, &other, call.number_or(2, 1e-5)? as f32))
        }
        "Angle" => {
            let other = call.vector2(1)?;
            // Counter-clockwise from this vector to the other is positive.
            let turn = (v[0] * other[1] - v[1] * other[0]).atan2(dot(v, other));
            let signed = matches!(call.args.get(3), LuaValue::Boolean(true));
            Out::Number(f64::from(if signed { turn } else { turn.abs() }))
        }
        "Max" | "Min" => {
            let pick: fn(f32, f32) -> f32 = if call.name == "Max" {
                f32::max
            } else {
                f32::min
            };
            let others = (1..=call.count().max(1)).map(|index| call.vector2(index));
            Out::Value(Value::Vector2(extreme(v, others, pick)?))
        }
        _ => return fail(format!("{} is not a valid member of Vector2", call.name)),
    })
}

fn frame_numbers(frame: &CFrame) -> Vec<f32> {
    let mut numbers = frame.position.to_vec();
    numbers.extend(frame.rotation.iter().flatten());
    numbers
}

fn frame_method(shared: &Shared, call: &Call, frame: CFrame) -> mlua::Result<Out> {
    // The methods that take any number of values and give back as many.
    let each_frame = |f: fn(&CFrame, &CFrame) -> CFrame| {
        let made = (1..=call.count().max(1))
            .map(|index| Ok(Value::CFrame(f(&frame, &call.frame(index)?))))
            .collect::<mlua::Result<Vec<_>>>()?;
        Ok(Out::Values(made))
    };
    let each_vector = |f: fn(&CFrame, [f32; 3]) -> [f32; 3]| {
        let made = (1..=call.count())
            .map(|index| Ok(Value::Vector3(f(&frame, call.vector3(index)?))))
            .collect::<mlua::Result<Vec<_>>>()?;
        Ok(Out::Values(made))
    };
    match call.name {
        "Inverse" => Ok(Out::Value(Value::CFrame(frame.inverse()))),
        "Lerp" => {
            let goal = call.frame(1)?;
            Ok(Out::Value(Value::CFrame(
                frame.lerp(&goal, call.number(2)?),
            )))
        }
        "ToWorldSpace" => each_frame(|frame, other| frame.times(other)),
        "ToObjectSpace" => each_frame(|frame, other| frame.inverse().times(other)),
        "PointToWorldSpace" if call.count() == 0 => Ok(Out::Value(Value::Vector3(frame.position))),
        "PointToWorldSpace" => each_vector(|frame, v| frame.point_to_world(v)),
        "PointToObjectSpace" => each_vector(|frame, v| frame.point_to_object(v)),
        "VectorToWorldSpace" => each_vector(|frame, v| frame.vector_to_world(v)),
        "VectorToObjectSpace" => each_vector(|frame, v| frame.vector_to_object(v)),
        "Orthonormalize" => Ok(Out::Value(Value::CFrame(frame.orthonormalized()))),
        "AngleBetween" => {
            let angle = frame.angle_to(&call.frame(1)?);
            Ok(Out::Number(f64::from(angle as f32)))
        }
        "ToEulerAngles" => {
            let order = rotation_order(shared, call.args, 2)?;
            Ok(Out::Numbers(angles(frame.to_euler(order))))
        }
        "GetComponents" => Ok(Out::Numbers(
            frame_numbers(&frame).into_iter().map(f64::from).collect(),
        )),
        "ToEulerAnglesXYZ" => Ok(Out::Numbers(angles(frame.to_euler_xyz_radians()))),
        "ToEulerAnglesYXZ" | "ToOrientation" => {
            Ok(Out::Numbers(angles(frame.to_euler_yxz_radians())))
        }
        "FuzzyEq" => {
            let other = call.frame(1)?;
            let epsilon = call.number_or(2, 1e-5)? as f32;
            Ok(Out::Bool(near(
                &frame_numbers(&frame),
                &frame_numbers(&other),
                epsilon,
            )))
        }
        _ => fail(format!("{} is not a valid member of CFrame", call.name)),
    }
}

/// The order of turns given at `index`, or X, Y, Z.
fn rotation_order(shared: &Shared, args: &Args, index: usize) -> mlua::Result<RotationOrder> {
    let number = enum_arg(shared, args, index, "RotationOrder", 0)?;
    Ok(RotationOrder::from_number(number).unwrap_or_default())
}

/// Angles as scripts get them: each as the 32-bit float a frame's arithmetic gives.
fn angles(radians: [f64; 3]) -> Vec<f64> {
    radians.iter().map(|n| f64::from(*n as f32)).collect()
}

fn vector3_arg(args: &Args, index: usize, name: &str) -> mlua::Result<[f32; 3]> {
    match operand(args.get(index)) {
        Operand::Vector3(v) => Ok(v),
        _ if args.get(index).is_nil() => fail(format!(
            "missing argument #{} to '{name}' (Vector3 expected)",
            index + 1
        )),
        _ => fail(format!(
            "invalid argument #{} to '{name}' (Vector3 expected, got {})",
            index + 1,
            script_type_name(args.get(index))
        )),
    }
}

/// The up direction given at `index`, or the Y axis.
fn up_arg(args: &Args, index: usize, name: &str) -> mlua::Result<[f32; 3]> {
    if args.get(index).is_nil() {
        Ok([0.0, 1.0, 0.0])
    } else {
        vector3_arg(args, index, name)
    }
}

fn three(args: &Args) -> mlua::Result<[f64; 3]> {
    Ok([
        args.number_or(0, 0.0)?,
        args.number_or(1, 0.0)?,
        args.number_or(2, 0.0)?,
    ])
}

/// `CFrame.new` in each of its forms: nothing, a position, a position and a point to
/// look at, three numbers, seven (a position and a quaternion) or twelve (a position
/// and a rotation matrix by rows).
fn new_frame(args: &Args) -> mlua::Result<Value> {
    let count = args.all().len();
    if let Operand::Vector3(position) = operand(args.get(0)) {
        if count < 2 {
            return Ok(Value::CFrame(CFrame::from_position(position)));
        }
        let target = vector3_arg(args, 1, "new")?;
        return Ok(Value::CFrame(CFrame::look_at(
            position,
            target,
            [0.0, 1.0, 0.0],
        )));
    }
    let position = [float(args, 0)?, float(args, 1)?, float(args, 2)?];
    Ok(Value::CFrame(match count {
        0..=3 => CFrame::from_position(position),
        7 => {
            let mut quaternion = [0.0; 4];
            for (index, part) in quaternion.iter_mut().enumerate() {
                *part = args.number(index + 3)?;
            }
            CFrame::from_quaternion(position, quaternion)
        }
        12 => {
            let mut rotation = [[0.0; 3]; 3];
            for (index, cell) in rotation.iter_mut().flatten().enumerate() {
                *cell = float(args, index + 3)?;
            }
            CFrame { position, rotation }
        }
        _ => return fail("Invalid number of arguments: ".to_owned() + &count.to_string()),
    }))
}

/// The `CFrame` library.
pub(crate) fn frame_library(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<Table> {
    let value = |name, make: fn(&Args) -> mlua::Result<Value>| {
        let s = shared.clone();
        guard(lua, name, move |lua, args| s.to_lua(lua, &make(&args)?))
    };
    let xyz: fn(&Args) -> mlua::Result<Value> =
        |args| Ok(Value::CFrame(CFrame::from_euler_xyz_radians(three(args)?)));
    let yxz: fn(&Args) -> mlua::Result<Value> =
        |args| Ok(Value::CFrame(CFrame::from_euler_yxz_radians(three(args)?)));
    let s = shared.clone();
    let in_order = guard(lua, "fromEulerAngles", move |lua, args| {
        let order = rotation_order(&s, &args, 3)?;
        s.to_lua(
            lua,
            &Value::CFrame(CFrame::from_euler(three(&args)?, order)),
        )
    })?;
    library(
        lua,
        vec![
            ("fromEulerAngles", in_order),
            (
                "fromRotationBetweenVectors",
                value("fromRotationBetweenVectors", |args| {
                    let name = "fromRotationBetweenVectors";
                    let from = vector3_arg(args, 0, name)?;
                    let to = vector3_arg(args, 1, name)?;
                    Ok(Value::CFrame(CFrame::between_directions(from, to)))
                })?,
            ),
            ("new", value("new", new_frame)?),
            (
                "lookAt",
                value("lookAt", |args| {
                    let at = vector3_arg(args, 0, "lookAt")?;
                    let target = vector3_arg(args, 1, "lookAt")?;
                    let up = up_arg(args, 2, "lookAt")?;
                    Ok(Value::CFrame(CFrame::look_at(at, target, up)))
                })?,
            ),
            (
                "lookAlong",
                value("lookAlong", |args| {
                    let at = vector3_arg(args, 0, "lookAlong")?;
                    let direction = vector3_arg(args, 1, "lookAlong")?;
                    let up = up_arg(args, 2, "lookAlong")?;
                    Ok(Value::CFrame(CFrame::look_along(at, direction, up)))
                })?,
            ),
            ("Angles", value("Angles", xyz)?),
            ("fromEulerAnglesXYZ", value("fromEulerAnglesXYZ", xyz)?),
            ("fromEulerAnglesYXZ", value("fromEulerAnglesYXZ", yxz)?),
            ("fromOrientation", value("fromOrientation", yxz)?),
            (
                "fromAxisAngle",
                value("fromAxisAngle", |args| {
                    let axis = vector3_arg(args, 0, "fromAxisAngle")?;
                    Ok(Value::CFrame(CFrame::from_axis_angle(
                        axis,
                        args.number(1)?,
                    )))
                })?,
            ),
            (
                "fromMatrix",
                value("fromMatrix", |args| {
                    let position = vector3_arg(args, 0, "fromMatrix")?;
                    let x = vector3_arg(args, 1, "fromMatrix")?;
                    let y = vector3_arg(args, 2, "fromMatrix")?;
                    let z = if args.get(3).is_nil() {
                        let z = cross(x, y);
                        let length = length(z);
                        z.map(|n| n / length)
                    } else {
                        vector3_arg(args, 3, "fromMatrix")?
                    };
                    Ok(Value::CFrame(CFrame::from_columns(position, x, y, z)))
                })?,
            ),
        ],
    )
}

/// Adds the function behind every value method to the table the glue wraps. It is
/// called with the method's name, the value and the arguments.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    raw.raw_set(
        "value_call",
        guard(lua, "call", move |lua, args| {
            let name = args.string(0)?;
            let this = from_lua(args.get(1)).unwrap_or(Value::Nil);
            let call = Call {
                name: crate::values::current_name(&this, &name),
                args: &args,
            };
            let out = match &this {
                Value::Vector3(v) => vector3_method(&call, *v)?,
                Value::Vector2(v) => vector2_method(&call, *v)?,
                Value::CFrame(frame) if call.name == "ToAxisAngle" => {
                    let (axis, angle) = frame.to_axis_angle();
                    let angle = f64::from(angle as f32);
                    Out::Values(vec![Value::Vector3(axis), Value::Number(angle)])
                }
                Value::CFrame(frame) => frame_method(&s, &call, *frame)?,
                Value::Enum(item) if call.name == "IsA" => {
                    Out::Bool(call.string(1)? == *item.enum_name)
                }
                _ if region::is_method(args.get(1), &name) => {
                    Out::Value(region::call(&name, args.get(1), args.get(2))?)
                }
                _ => match (
                    Record::of(&this),
                    date_time::METHODS.contains(&call.name),
                    match small_types::call(&s, &call, &this)? {
                        None => secret::call(&call, &this)?,
                        some => some,
                    },
                ) {
                    (Some(Record::DateTime(at)), true, _) => {
                        Out::Lua(date_time::call(lua, &s, &call, *at)?)
                    }
                    (_, _, Some(out)) => out,
                    _ => match value_types::call_method(&call, &this)? {
                        Some(out) => out,
                        None => return not_its_method(&name),
                    },
                },
            };
            let values = match out {
                Out::Value(value) => vec![s.to_lua(lua, &value)?],
                Out::Lua(value) => vec![value],
                Out::Number(n) => vec![LuaValue::Number(n)],
                Out::Bool(b) => vec![LuaValue::Boolean(b)],
                Out::Numbers(numbers) => numbers.into_iter().map(LuaValue::Number).collect(),
                Out::Values(values) => values
                    .iter()
                    .map(|value| s.to_lua(lua, value))
                    .collect::<mlua::Result<Vec<_>>>()?,
            };
            Ok(MultiValue::from_vec(values))
        })?,
    )
}
