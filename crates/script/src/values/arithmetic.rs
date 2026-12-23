//! Arithmetic between values. Two vectors, and a vector and a number, never come here:
//! Luau works those out itself.

use mlua::Value as LuaValue;
use placewright_core::value::CFrame;
use placewright_core::Value;

use crate::runtime::call::{fail, Args};
use crate::values::{script_type_name, small_types, value_types, ValueData};

/// A script value as one side of a sum.
pub(crate) enum Operand {
    Number(f32),
    Vector2([f32; 2]),
    Vector3([f32; 3]),
    CFrame(CFrame),
    Other,
}

pub(crate) fn operand(value: &LuaValue) -> Operand {
    match value {
        LuaValue::Integer(n) => Operand::Number(*n as f32),
        LuaValue::Number(n) => Operand::Number(*n as f32),
        LuaValue::Vector(v) => Operand::Vector3([v.x(), v.y(), v.z()]),
        LuaValue::UserData(data) => match data.borrow::<ValueData>().as_deref() {
            Ok(ValueData(Value::Vector2(v))) => Operand::Vector2(*v),
            Ok(ValueData(Value::CFrame(frame))) => Operand::CFrame(*frame),
            _ => Operand::Other,
        },
        _ => Operand::Other,
    }
}

fn zip<const N: usize>(a: [f32; N], b: [f32; N], op: fn(f32, f32) -> f32) -> [f32; N] {
    let mut out = a;
    for (x, y) in out.iter_mut().zip(b) {
        *x = op(*x, y);
    }
    out
}

/// Arithmetic on a frame: `*` with a frame or a vector, `+` and `-` with a vector.
fn frame_arithmetic(name: &str, frame: &CFrame, args: &Args) -> mlua::Result<Value> {
    let right = operand(args.get(2));
    Ok(match (name, right) {
        ("mul", Operand::CFrame(other)) => Value::CFrame(frame.times(&other)),
        ("mul", Operand::Vector3(point)) => Value::Vector3(frame.point_to_world(point)),
        ("add", Operand::Vector3(by)) => {
            Value::CFrame(frame.with_position(zip(frame.position, by, |a, b| a + b)))
        }
        ("sub", Operand::Vector3(by)) => {
            Value::CFrame(frame.with_position(zip(frame.position, by, |a, b| a - b)))
        }
        ("mul" | "add" | "sub", _) => {
            return fail(format!(
                "invalid argument #2 (Vector3 expected, got {})",
                script_type_name(args.get(2))
            ))
        }
        _ => return fail(format!("attempt to perform arithmetic ({name}) on CFrame")),
    })
}

/// Arithmetic on vectors: `+` and `-` between two of a kind, `*`, `/` and `//` between
/// two of a kind or with a number, and unary minus. A frame on the left goes its own
/// way; see [`frame_arithmetic`].
pub(crate) fn arithmetic(args: &Args) -> mlua::Result<Value> {
    let name = args.string(0)?;
    let op: fn(f32, f32) -> f32 = match name.as_str() {
        "add" => |a, b| a + b,
        "sub" | "unm" => |a, b| a - b,
        "mul" => |a, b| a * b,
        "idiv" => |a, b| (a / b).floor(),
        _ => |a, b| a / b,
    };
    if let Some(sum) = value_types::arithmetic(&name, args.get(1), args.get(2)) {
        return Ok(sum);
    }
    if let Some(sum) = small_types::arithmetic(&name, args.get(1), args.get(2))? {
        return Ok(sum);
    }
    let scales = matches!(name.as_str(), "mul" | "div" | "idiv");
    let (left, right) = (operand(args.get(1)), operand(args.get(2)));
    if let Operand::CFrame(frame) = &left {
        return frame_arithmetic(&name, frame, args);
    }
    if matches!(right, Operand::CFrame(_)) {
        return fail(format!(
            "invalid argument #1 (CFrame expected, got {})",
            script_type_name(args.get(1))
        ));
    }
    Ok(match (left, right) {
        (Operand::Vector3(a), _) if name == "unm" => Value::Vector3(zip([0.0; 3], a, op)),
        (Operand::Vector2(a), _) if name == "unm" => Value::Vector2(zip([0.0; 2], a, op)),
        (Operand::Vector3(a), Operand::Vector3(b)) => Value::Vector3(zip(a, b, op)),
        (Operand::Vector2(a), Operand::Vector2(b)) => Value::Vector2(zip(a, b, op)),
        (Operand::Vector3(a), Operand::Number(n)) if scales => Value::Vector3(zip(a, [n; 3], op)),
        (Operand::Number(n), Operand::Vector3(b)) if scales => Value::Vector3(zip([n; 3], b, op)),
        (Operand::Vector2(a), Operand::Number(n)) if scales => Value::Vector2(zip(a, [n; 2], op)),
        (Operand::Number(n), Operand::Vector2(b)) if scales => Value::Vector2(zip([n; 2], b, op)),
        _ if name == "unm" => {
            return fail(format!(
                "attempt to perform arithmetic (unm) on {}",
                script_type_name(args.get(1))
            ))
        }
        _ => {
            return fail(format!(
                "attempt to perform arithmetic ({name}) on {} and {}",
                script_type_name(args.get(1)),
                script_type_name(args.get(2))
            ))
        }
    })
}
