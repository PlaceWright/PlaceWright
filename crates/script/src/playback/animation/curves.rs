//! The curves of a `CurveAnimation` as scripts build and read them.
//!
//! A key is a copy: changing one changes no curve until it is put in with `InsertKey`
//! or `SetKeys`. A curve keeps its keys in the bytes a file does, whose times are in
//! 2400ths of a second; as long as nothing else writes those bytes, the keys are read
//! as they were given.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_classdata::Record;
use placewright_core::value::{CFrame, NumberRange, Rect, UDim, UDim2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::curve::{
    float_at, indices_at, insert, read_floats, read_markers, read_rotations, rotation_at, sorted,
    write_floats, write_markers, write_rotations, CurveKey, FloatKey, Interpolation, MarkerKey,
    RotationKey, Timed,
};
use placewright_rig::{axis_curves, rotation_order, turn_of, KEYS_PROPERTY};

use super::curve_keys::KeyValue;
use super::value_curve::{value_at, ValueKey};
use super::{add, array};
use crate::runtime::call::{cannot_cast, fail, missing, or_fail, Args};
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::values::records::INTERPOLATION;
use crate::values::value_types::{enum_number, from_hsv};

/// The curve that is made of several `FloatCurve`s, each for a part of its value.
const COMPOSITE: &str = "CompositeValueCurve";

/// The most characters the value of a marker has.
const LONGEST_MARKER: usize = 64;

// ----- What a curve holds -----

/// The keys a curve was last given, with the bytes that were written for them.
#[derive(Default)]
struct Given(RefCell<Option<GivenKeys>>);

type GivenKeys = (Rc<[u8]>, Rc<dyn Any>);

/// A kind of key and how a curve of them is kept.
pub(super) trait Kept: Timed + Clone + 'static {
    /// The class of the curve.
    const CURVE: &'static str;
    fn read(bytes: &[u8]) -> Option<Vec<Self>>;
    fn write(keys: &[Self]) -> Vec<u8>;

    /// The keys of a curve, in time order.
    fn kept(model: &DataModel, curve: InstanceId) -> Rc<Vec<Self>> {
        let Some(bytes) = model.read(curve).bytes(KEYS_PROPERTY) else {
            return Rc::default();
        };
        let Ok(given) = model.attached::<Given>(curve) else {
            return Rc::default();
        };
        if let Some((of, keys)) = &*given.0.borrow() {
            if Rc::ptr_eq(of, &bytes) {
                if let Ok(keys) = keys.clone().downcast::<Vec<Self>>() {
                    return keys;
                }
            }
        }
        let keys = Rc::new(Self::read(&bytes).unwrap_or_default());
        *given.0.borrow_mut() = Some((bytes, keys.clone()));
        keys
    }

    /// Gives a curve its keys, which are in time order.
    fn set_keys(s: &Shared, curve: InstanceId, keys: Vec<Self>) -> mlua::Result<()> {
        let mut model = s.model.borrow_mut();
        let bytes: Rc<[u8]> = Self::write(&keys).into();
        or_fail(model.set_unchecked(curve, KEYS_PROPERTY, Value::Bytes(bytes)))?;
        // The tree keeps the bytes it had where the new ones are equal to them.
        if let Some(bytes) = model.read(curve).bytes(KEYS_PROPERTY) {
            let given = or_fail(model.attached::<Given>(curve))?;
            *given.0.borrow_mut() = Some((bytes, Rc::new(keys)));
        }
        Ok(())
    }

    /// Whether new keys may go in a curve that has these. If not, it has said why.
    fn agree(_: &Shared, _there: &[Self], _new: &[Self]) -> bool {
        true
    }
}

impl Kept for FloatKey {
    const CURVE: &'static str = "FloatCurve";
    fn read(bytes: &[u8]) -> Option<Vec<Self>> {
        read_floats(bytes)
    }
    fn write(keys: &[Self]) -> Vec<u8> {
        write_floats(keys)
    }
}

impl Kept for RotationKey {
    const CURVE: &'static str = "RotationCurve";
    fn read(bytes: &[u8]) -> Option<Vec<Self>> {
        read_rotations(bytes)
    }
    fn write(keys: &[Self]) -> Vec<u8> {
        write_rotations(keys)
    }
}

impl Kept for MarkerKey {
    const CURVE: &'static str = "MarkerCurve";
    fn read(bytes: &[u8]) -> Option<Vec<Self>> {
        read_markers(bytes)
    }
    fn write(keys: &[Self]) -> Vec<u8> {
        write_markers(keys)
    }
}

/// The keys of a curve, in time order.
fn keys<K: Kept>(model: &DataModel, curve: InstanceId) -> Rc<Vec<K>> {
    K::kept(model, curve)
}

/// Gives a curve its keys, which are in time order.
fn set_keys<K: Kept>(s: &Shared, curve: InstanceId, keys: Vec<K>) -> mlua::Result<()> {
    K::set_keys(s, curve, keys)
}

/// How many keys a curve has, or `None` for an instance that is not one.
pub(super) fn length(model: &DataModel, id: InstanceId) -> Option<usize> {
    Some(match &*model.class_name(id).ok()? {
        FloatKey::CURVE => keys::<FloatKey>(model, id).len(),
        RotationKey::CURVE => keys::<RotationKey>(model, id).len(),
        MarkerKey::CURVE => keys::<MarkerKey>(model, id).len(),
        ValueKey::CURVE => keys::<ValueKey>(model, id).len(),
        _ => return None,
    })
}

// ----- Methods -----

/// The place a script's index from 1 has in a list of `length`.
fn place(args: &Args, n: usize, length: usize) -> mlua::Result<usize> {
    let index = args.cast_number(n)?.trunc();
    if index < 1.0 || index > length as f64 {
        return fail(format!(
            "Index {index} is out of range: there are {length} keys"
        ));
    }
    Ok(index as usize - 1)
}

/// The time a script gave, as fine as a key's.
fn time_arg(args: &Args) -> mlua::Result<f64> {
    Ok(f64::from(args.cast_number(1)? as f32))
}

/// Takes keys out of a curve from an index on, and gives how many.
fn remove<K: Kept>(s: &Shared, curve: InstanceId, args: &Args) -> mlua::Result<LuaValue> {
    let mut all = keys::<K>(&s.model.borrow(), curve).to_vec();
    let from = place(args, 1, all.len())?;
    let count = if args.get(2).is_nil() {
        1.0
    } else {
        args.cast_number(2)?
    };
    let to = from + (count.max(0.0) as usize).min(all.len() - from);
    all.drain(from..to);
    set_keys(s, curve, all)?;
    Ok(LuaValue::Number((to - from) as f64))
}

/// The key a script gave at an argument.
fn key_arg<V: KeyValue>(value: &LuaValue, n: usize) -> mlua::Result<CurveKey<V>> {
    if value.is_nil() {
        return missing(n);
    }
    let held = from_lua(value).ok();
    match held.as_ref().and_then(Record::of).and_then(V::key) {
        Some(key) => Ok(key),
        None => cannot_cast(value, V::KEY),
    }
}

/// The two values in an answer such as `{ true, 3 }`.
fn added(lua: &Lua, (added, index): (bool, usize)) -> mlua::Result<LuaValue> {
    let index = LuaValue::Number((index + 1) as f64);
    array(lua, [LuaValue::Boolean(added), index])
}

fn put_key<V: KeyValue>(
    lua: &Lua,
    s: &Shared,
    curve: InstanceId,
    args: &Args,
) -> mlua::Result<LuaValue>
where
    CurveKey<V>: Kept,
{
    put(lua, s, curve, key_arg::<V>(args.get(1), 1)?)
}

/// Puts a key in a curve, and gives a script's answer to that.
fn put<K: Kept>(lua: &Lua, s: &Shared, curve: InstanceId, key: K) -> mlua::Result<LuaValue> {
    let mut all = keys::<K>(&s.model.borrow(), curve).to_vec();
    if !K::agree(s, &all, std::slice::from_ref(&key)) {
        return array(lua, [LuaValue::Boolean(false), LuaValue::Number(-1.0)]);
    }
    let answer = insert(&mut all, key);
    set_keys(s, curve, all)?;
    added(lua, answer)
}

fn put_keys<V: KeyValue>(s: &Shared, curve: InstanceId, args: &Args) -> mlua::Result<LuaValue>
where
    CurveKey<V>: Kept,
{
    let LuaValue::Table(table) = args.get(1) else {
        return if args.get(1).is_nil() {
            missing(1)
        } else {
            cannot_cast(args.get(1), "Array")
        };
    };
    let mut all = Vec::new();
    for key in table.sequence_values::<LuaValue>() {
        all.push(key_arg::<V>(&key?, 1)?);
    }
    let all = sorted(all);
    let there = keys::<CurveKey<V>>(&s.model.borrow(), curve);
    if !Kept::agree(s, &there, &all) {
        return Ok(LuaValue::Number(0.0));
    }
    let count = all.len();
    set_keys(s, curve, all)?;
    Ok(LuaValue::Number(count as f64))
}

/// Does one thing with a curve whichever kind of key it has.
macro_rules! for_kind {
    ($s:expr, $curve:expr, $kind:ident => $do:expr) => {{
        let class = $s.model.borrow().class_name($curve);
        match class.as_deref() {
            Ok(<RotationKey as Kept>::CURVE) => {
                type $kind = [f64; 4];
                $do
            }
            Ok(<ValueKey as Kept>::CURVE) => {
                type $kind = Value;
                $do
            }
            _ => {
                type $kind = f64;
                $do
            }
        }
    }};
}

/// Every key of a curve as a script holds it.
fn values(s: &Shared, curve: InstanceId) -> Vec<Value> {
    for_kind!(s, curve, V => {
        let all = keys::<CurveKey<V>>(&s.model.borrow(), curve);
        all.iter()
            .cloned()
            .map(|key| V::record(key).into())
            .collect()
    })
}

/// The value of each axis of a `Vector3Curve` or an `EulerRotationCurve` at a time.
fn axes_at(model: &DataModel, curve: InstanceId, time: f64) -> [Option<f64>; 3] {
    axis_curves(model, curve).map(|axis| float_at(&keys::<FloatKey>(model, axis?), time))
}

/// The names of the curves a `CompositeValueCurve` is made of, by its `CurveType`.
fn components(model: &DataModel, curve: InstanceId) -> &'static [&'static str] {
    match model.read(curve).item_name("CurveType").as_deref() {
        Some("ColorRGB") => &["R", "G", "B"],
        Some("ColorHSV") => &["H", "S", "V"],
        Some("NumberRange") => &["Min", "Max"],
        Some("Rect") => &["MinX", "MaxX", "MinY", "MaxY"],
        Some("UDim") => &["Scale", "Offset"],
        Some("UDim2") => &["ScaleX", "OffsetX", "ScaleY", "OffsetY"],
        Some("Vector2") => &["X", "Y"],
        _ => &["X", "Y", "Z"],
    }
}

/// The `FloatCurve` of a name in a curve that is made of several.
fn part_of(model: &DataModel, curve: InstanceId, name: &str) -> Option<InstanceId> {
    let children = model.children(curve).unwrap_or_default();
    children.iter().copied().find(|child| {
        model.read(*child).is(FloatKey::CURVE) && model.name(*child).is_ok_and(|n| &*n == name)
    })
}

/// The value of a `CompositeValueCurve` at a time. A curve that is not there gives 0.
fn composite_at(model: &DataModel, curve: InstanceId, time: f64) -> Value {
    let names = components(model, curve);
    let at = |index: usize| {
        let part = names
            .get(index)
            .and_then(|name| part_of(model, curve, name));
        let value = part.and_then(|part| float_at(&keys::<FloatKey>(model, part), time));
        value.unwrap_or(0.0) as f32
    };
    let side = |index| UDim {
        scale: at(index),
        offset: at(index + 1).round() as i32,
    };
    match names {
        ["R", ..] => Value::Color3([at(0), at(1), at(2)]),
        ["H", ..] => Value::Color3(from_hsv([at(0), at(1), at(2)])),
        ["Min", ..] => Value::NumberRange(NumberRange {
            min: at(0),
            max: at(1),
        }),
        ["MinX", ..] => Value::Rect(Rect {
            min: [at(0), at(2)],
            max: [at(1), at(3)],
        }),
        ["Scale", ..] => Value::UDim(side(0)),
        ["ScaleX", ..] => Value::UDim2(UDim2 {
            x: side(0),
            y: side(2),
        }),
        ["X", "Y"] => Value::Vector2([at(0), at(1)]),
        _ => Value::Vector3([at(0), at(1), at(2)]),
    }
}

/// The curve of one axis, made if there is none.
fn axis(lua: &Lua, s: &Shared, curve: InstanceId, index: usize) -> mlua::Result<LuaValue> {
    part(lua, s, curve, ["X", "Y", "Z"][index])
}

/// The curve of a name in one that is made of several, made if there is none.
fn part(lua: &Lua, s: &Shared, curve: InstanceId, name: &str) -> mlua::Result<LuaValue> {
    let found = part_of(&s.model.borrow(), curve, name);
    let id = match found {
        Some(id) => id,
        None => {
            let mut model = s.model.borrow_mut();
            let id = or_fail(model.create(FloatKey::CURVE))?;
            or_fail(model.set(id, "Name", Value::string(name)))?;
            or_fail(model.set_parent(id, Some(curve)))?;
            id
        }
    };
    s.instance(lua, id)
}

fn marker(lua: &Lua, key: &MarkerKey) -> mlua::Result<LuaValue> {
    let table = lua.create_table()?;
    table.raw_set("Time", key.time)?;
    table.raw_set("Value", key.value.as_str())?;
    Ok(LuaValue::Table(table))
}

/// Adds the methods to the table the glue wraps, and the libraries that make keys.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add(
        lua,
        shared,
        raw,
        &[
            ("GetKeyAtIndex", |lua, s, curve, args| {
                let all = values(s, curve);
                s.to_lua(lua, &all[place(args, 1, all.len())?])
            }),
            ("GetKeyIndicesAtTime", |lua, s, curve, args| {
                let time = time_arg(args)?;
                let (before, after) = for_kind!(s, curve, V => {
                    indices_at(&keys::<CurveKey<V>>(&s.model.borrow(), curve), time)
                });
                array(lua, [before, after].map(|n| LuaValue::Number(n as f64)))
            }),
            ("GetKeys", |lua, s, curve, _| {
                let all = values(s, curve);
                let all = all.iter().map(|key| s.to_lua(lua, key));
                array(lua, all.collect::<mlua::Result<Vec<_>>>()?)
            }),
            ("GetValueAtTime", |lua, s, curve, args| {
                let time = time_arg(args)?;
                let model = s.model.borrow();
                let of = model.read(curve);
                if of.is(FloatKey::CURVE) {
                    let value = float_at(&keys::<FloatKey>(&model, curve), time);
                    return Ok(value.map_or(LuaValue::Nil, LuaValue::Number));
                }
                if of.is(ValueKey::CURVE) {
                    let value = value_at(&keys::<ValueKey>(&model, curve), time);
                    drop(model);
                    return value.map_or(Ok(LuaValue::Nil), |value| s.to_lua(lua, &value));
                }
                if of.is(RotationKey::CURVE) {
                    let turn = rotation_at(&keys::<RotationKey>(&model, curve), time);
                    let frame = turn.map_or(CFrame::IDENTITY, |turn| {
                        CFrame::from_quaternion([0.0; 3], turn)
                    });
                    return s.to_lua(lua, &Value::CFrame(frame));
                }
                if of.is(COMPOSITE) {
                    let value = composite_at(&model, curve, time);
                    drop(model);
                    return s.to_lua(lua, &value);
                }
                three(lua, axes_at(&model, curve, time))
            }),
            ("GetComponentCurves", |lua, s, curve, _| {
                let names = components(&s.model.borrow(), curve);
                let parts = names.iter().map(|name| part(lua, s, curve, name));
                array(lua, parts.collect::<mlua::Result<Vec<_>>>()?)
            }),
            (
                "InsertKey",
                |lua, s, curve, args| for_kind!(s, curve, V => put_key::<V>(lua, s, curve, args)),
            ),
            ("InsertKeyValue", |lua, s, curve, args| {
                let time = time_arg(args)?;
                let Some(mode) = enum_number(s, args.get(3), INTERPOLATION) else {
                    return cannot_cast(args.get(3), INTERPOLATION);
                };
                let mode = Interpolation::from_number(mode).unwrap_or_default();
                let Ok(given) = from_lua(args.get(2)) else {
                    return cannot_cast(args.get(2), "Variant");
                };
                put(lua, s, curve, CurveKey::new(time, given, mode))
            }),
            (
                "SetKeys",
                |_, s, curve, args| for_kind!(s, curve, V => put_keys::<V>(s, curve, args)),
            ),
            (
                "RemoveKeyAtIndex",
                |_, s, curve, args| for_kind!(s, curve, V => remove::<CurveKey<V>>(s, curve, args)),
            ),
            ("X", |lua, s, curve, _| axis(lua, s, curve, 0)),
            ("Y", |lua, s, curve, _| axis(lua, s, curve, 1)),
            ("Z", |lua, s, curve, _| axis(lua, s, curve, 2)),
            ("GetAnglesAtTime", |lua, s, curve, args| {
                let time = time_arg(args)?;
                three(lua, axes_at(&s.model.borrow(), curve, time))
            }),
            ("GetRotationAtTime", |lua, s, curve, args| {
                let time = time_arg(args)?;
                let turn = {
                    let model = s.model.borrow();
                    let angles = axes_at(&model, curve, time).map(|angle| angle.unwrap_or(0.0));
                    turn_of(angles, rotation_order(&model, curve))
                };
                s.to_lua(lua, &Value::CFrame(turn))
            }),
            ("GetMarkerAtIndex", |lua, s, curve, args| {
                let all = keys::<MarkerKey>(&s.model.borrow(), curve);
                marker(lua, &all[place(args, 1, all.len())?])
            }),
            ("InsertMarkerAtTime", |lua, s, curve, args| {
                let time = time_arg(args)?;
                let value = args.cast_string(2)?;
                let printable = value.chars().all(|c| !c.is_control());
                if value.chars().count() > LONGEST_MARKER || !printable {
                    return fail(format!(
                        "A marker's value is at most {LONGEST_MARKER} printable characters"
                    ));
                }
                let mut all = keys::<MarkerKey>(&s.model.borrow(), curve).to_vec();
                let answer = insert(&mut all, MarkerKey { time, value });
                set_keys(s, curve, all)?;
                added(lua, answer)
            }),
            ("RemoveMarkerAtIndex", |_, s, curve, args| {
                remove::<MarkerKey>(s, curve, args)
            }),
            // `Keyframe` has a method of this name too.
            ("GetMarkers", |lua, s, id, _| {
                if s.model.borrow().read(id).is("Keyframe") {
                    return super::keyframes::children_of(lua, s, id, "KeyframeMarker");
                }
                let all = keys::<MarkerKey>(&s.model.borrow(), id);
                let all = all.iter().map(|key| marker(lua, key));
                array(lua, all.collect::<mlua::Result<Vec<_>>>()?)
            }),
        ],
    )
}

/// Three numbers as a table; one that is not there leaves its place empty.
fn three(lua: &Lua, values: [Option<f64>; 3]) -> mlua::Result<LuaValue> {
    let table = lua.create_table_with_capacity(3, 0)?;
    for (index, value) in values.into_iter().enumerate() {
        table.raw_set(index + 1, value)?;
    }
    Ok(LuaValue::Table(table))
}
