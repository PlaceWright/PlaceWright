//! `Path2D`: its control points, and where its curve goes.

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_classdata::Record;
use placewright_core::value::{Rect, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::path::{read_points, write_points, ControlPoint, Spline, MOST_POINTS, POINTS};

use super::{list, nothing, one, Methods};
use crate::runtime::call::{cannot_cast, fail, missing, or_fail, Args};
use crate::runtime::signal::fire;
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const METHODS: Methods = (
    "Path2D",
    &[
        ("GetMaxControlPoints", most),
        ("GetControlPoints", get_all),
        ("SetControlPoints", set_all),
        ("GetControlPoint", get),
        ("InsertControlPoint", insert),
        ("RemoveControlPoint", remove),
        ("UpdateControlPoint", update),
        ("GetLength", length),
        ("GetBoundingRect", bounds),
        ("GetPositionOnCurve", position),
        ("GetPositionOnCurveArcLength", position_by_length),
        ("GetTangentOnCurve", tangent),
        ("GetTangentOnCurveArcLength", tangent_by_length),
    ],
);

pub(super) const SIGNALS: &[&str] = &["ControlPointChanged"];

fn points(model: &DataModel, id: InstanceId) -> Vec<ControlPoint> {
    let held = model.read(id).value(POINTS).unwrap_or(Value::Nil);
    read_points(&held)
}

fn keep(s: &Shared, id: InstanceId, points: &[ControlPoint]) -> mlua::Result<()> {
    or_fail(
        s.model
            .borrow_mut()
            .set_unchecked(id, POINTS, write_points(points)),
    )?;
    fire(s, id, "ControlPointChanged", &[]);
    Ok(())
}

fn to_value(point: &ControlPoint) -> Value {
    Record::Path2DControlPoint([point.position, point.left, point.right]).into()
}

fn point_of(value: &LuaValue) -> Option<ControlPoint> {
    let value = from_lua(value).ok()?;
    match Record::of(&value)? {
        Record::Path2DControlPoint([position, left, right]) => Some(ControlPoint {
            position: *position,
            left: *left,
            right: *right,
        }),
        _ => None,
    }
}

fn point_arg(args: &Args, n: usize) -> mlua::Result<ControlPoint> {
    match point_of(args.get(n)) {
        Some(point) => Ok(point),
        None if args.get(n).is_nil() => missing(n),
        None => cannot_cast(args.get(n), "Path2DControlPoint"),
    }
}

/// The size of what the path is in.
fn area(s: &Shared, id: InstanceId) -> mlua::Result<[f32; 2]> {
    super::gui::refresh(s);
    let model = s.model.borrow();
    match model.parent(id).ok().flatten() {
        Some(parent) => Ok(model.read(parent).pair("AbsoluteSize").unwrap_or_default()),
        None => fail("Attempting to use Path2D with invalid parent"),
    }
}

/// The place in a list of `count` that argument 1, counted from one, names.
fn index(args: &Args, method: &str, count: usize) -> mlua::Result<usize> {
    let n = args.cast_number(1)?;
    if n >= 1.0 && n < count as f64 + 1.0 {
        return Ok(n as usize - 1);
    }
    fail(format!(
        "Path2D:{method}() at index {} access out of bounds",
        n as i64
    ))
}

fn most(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::Int(MOST_POINTS as i64))
}

fn get_all(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let points: Vec<Value> = points(&s.model.borrow(), id).iter().map(to_value).collect();
    Ok(MultiValue::from_iter([list(lua, s, &points)?]))
}

fn set_all(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let given = match args.get(1) {
        LuaValue::Table(given) => given,
        LuaValue::Nil => return missing(1),
        other => return cannot_cast(other, "Array"),
    };
    let mut points = Vec::new();
    for value in given.sequence_values::<LuaValue>() {
        match point_of(&value?) {
            Some(point) => points.push(point),
            None => return fail("Variant cast failed"),
        }
    }
    let over = points.len() > MOST_POINTS;
    points.truncate(MOST_POINTS);
    keep(s, id, &points)?;
    if over {
        return fail(format!(
            "Path2D:SetControlPoints() only supports {MOST_POINTS} control points."
        ));
    }
    nothing()
}

fn get(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let points = points(&s.model.borrow(), id);
    let at = index(args, "GetControlPoint", points.len())?;
    one(lua, s, &to_value(&points[at]))
}

fn insert(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let mut points = points(&s.model.borrow(), id);
    let point = point_arg(args, 2)?;
    let at = index(args, "InsertControlPoint", points.len() + 1)?;
    if points.len() == MOST_POINTS {
        return fail(format!(
            "Path2D:InsertControlPoint() only supports {MOST_POINTS} control points."
        ));
    }
    points.insert(at, point);
    keep(s, id, &points)?;
    nothing()
}

fn remove(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let mut points = points(&s.model.borrow(), id);
    points.remove(index(args, "RemoveControlPoint", points.len())?);
    keep(s, id, &points)?;
    nothing()
}

fn update(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let mut points = points(&s.model.borrow(), id);
    let point = point_arg(args, 2)?;
    let at = index(args, "UpdateControlPoint", points.len())?;
    points[at] = point;
    keep(s, id, &points)?;
    nothing()
}

fn length(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let area = area(s, id)?;
    let length = Spline::read(&s.model.borrow(), id).length(area);
    one(lua, s, &Value::Number(f64::from(length)))
}

/// The box round the curve, as far from it on each side as the path is thick.
fn bounds(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let area = area(s, id)?;
    let model = s.model.borrow();
    let spline = Spline::read(&model, id);
    let rect = if spline.points.is_empty() {
        Rect {
            min: [f32::MIN; 2],
            max: [f32::MAX; 2],
        }
    } else {
        let thick = model.read(id).number_or_infinite("Thickness", 1.0);
        spline.bounds(area, thick * 2.0)
    };
    drop(model);
    one(lua, s, &Value::Rect(rect))
}

/// A share of the way along a path, argument 1, which must have a stretch to be along.
fn along(
    s: &Shared,
    id: InstanceId,
    args: &Args,
    method: &str,
    by_length: bool,
) -> mlua::Result<(Spline, f32, [f32; 2])> {
    let t = args.cast_number(1)? as f32;
    let area = area(s, id)?;
    let spline = Spline::read(&s.model.borrow(), id);
    if spline.points.len() < 2 {
        return fail(format!(
            "Path2D:{method}() attempting to query with zero segments"
        ));
    }
    let t = if by_length {
        spline.at_length(t, area)
    } else {
        t
    };
    Ok((spline, t, area))
}

/// Where it is, all of it as a share of what the path is in.
fn position_of((spline, t, area): (Spline, f32, [f32; 2])) -> Value {
    let to = spline.point(t, area).unwrap_or_default();
    let [x, y] = [0, 1].map(|axis| UDim {
        scale: if area[axis] > 0.0 {
            to[axis] / area[axis]
        } else {
            0.0
        },
        offset: 0,
    });
    Value::UDim2(UDim2 { x, y })
}

fn position(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let at = along(s, id, args, "GetPositionOnCurve", false)?;
    one(lua, s, &position_of(at))
}

fn position_by_length(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let at = along(s, id, args, "GetPositionOnCurveArcLength", true)?;
    one(lua, s, &position_of(at))
}

fn tangent_of((spline, t, area): (Spline, f32, [f32; 2])) -> Value {
    Value::Vector2(spline.tangent(t, area).unwrap_or_default())
}

fn tangent(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let at = along(s, id, args, "GetTangentOnCurve", false)?;
    one(lua, s, &tangent_of(at))
}

fn tangent_by_length(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let at = along(s, id, args, "GetTangentOnCurveArcLength", true)?;
    one(lua, s, &tangent_of(at))
}
