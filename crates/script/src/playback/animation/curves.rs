//! The curves of a `CurveAnimation` as scripts build and read them, and the values they
//! are made of: `FloatCurveKey` and `RotationCurveKey`.
//!
//! A key is a copy: changing one changes no curve until it is put in with `InsertKey`
//! or `SetKeys`. A curve keeps its keys in the bytes a file does, whose times are in
//! 2400ths of a second; as long as nothing else writes those bytes, the keys are read
//! as they were given.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::value::{CFrame, OtherValue};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::curve::{
    float_at, indices_at, insert, read_floats, read_markers, read_rotations, rotation_at, sorted,
    write_floats, write_markers, write_rotations, CurveKey, FloatKey, Interpolation, MarkerKey,
    RotationKey, Timed,
};
use placewright_rig::{axis_curves, rotation_order, turn_of, KEYS_PROPERTY};

use super::{add, array};
use crate::runtime::call::{cannot_cast, fail, guard, missing, or_fail, Args};
use crate::runtime::Shared;
use crate::values::value_types::{enum_arg, enum_number};
use crate::values::{from_lua, library};

const FLOAT_KEY: &str = "FloatCurveKey";
const ROTATION_KEY: &str = "RotationCurveKey";
const MODE: &str = "KeyInterpolationMode";

/// The most characters the value of a marker has.
const LONGEST_MARKER: usize = 64;

// ----- Keys as values -----

/// A key as a script holds it.
fn key_value<V: 'static>(name: &str, key: CurveKey<V>) -> Value {
    Value::Other(OtherValue {
        type_name: name.into(),
        payload: Rc::new(key),
    })
}

/// The key of this kind that a value holds.
fn key_of<V: Clone + 'static>(value: &Value) -> Option<CurveKey<V>> {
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

// ----- What a curve holds -----

/// The keys a curve was last given, with the bytes that were written for them.
#[derive(Default)]
struct Given(RefCell<Option<GivenKeys>>);

type GivenKeys = (Rc<[u8]>, Rc<dyn Any>);

/// A kind of key and how a curve of them is kept.
trait Kept: Timed + Clone + 'static {
    /// The class of the curve.
    const CURVE: &'static str;
    fn read(bytes: &[u8]) -> Option<Vec<Self>>;
    fn write(keys: &[Self]) -> Vec<u8>;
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
    let Some(bytes) = model.read(curve).bytes(KEYS_PROPERTY) else {
        return Rc::default();
    };
    let Ok(given) = model.attached::<Given>(curve) else {
        return Rc::default();
    };
    if let Some((of, keys)) = &*given.0.borrow() {
        if Rc::ptr_eq(of, &bytes) {
            if let Ok(keys) = keys.clone().downcast::<Vec<K>>() {
                return keys;
            }
        }
    }
    let keys = Rc::new(K::read(&bytes).unwrap_or_default());
    *given.0.borrow_mut() = Some((bytes, keys.clone()));
    keys
}

/// Gives a curve its keys, which are in time order.
fn set_keys<K: Kept>(s: &Shared, curve: InstanceId, keys: Vec<K>) -> mlua::Result<()> {
    let mut model = s.model.borrow_mut();
    let bytes: Rc<[u8]> = K::write(&keys).into();
    or_fail(model.set_unchecked(curve, KEYS_PROPERTY, Value::Bytes(bytes)))?;
    // The tree keeps the bytes it had where the new ones are equal to them.
    if let Some(bytes) = model.read(curve).bytes(KEYS_PROPERTY) {
        let given = or_fail(model.attached::<Given>(curve))?;
        *given.0.borrow_mut() = Some((bytes, Rc::new(keys)));
    }
    Ok(())
}

/// How many keys a curve has, or `None` for an instance that is not one.
pub(super) fn length(model: &DataModel, id: InstanceId) -> Option<usize> {
    Some(match &*model.class_name(id).ok()? {
        FloatKey::CURVE => keys::<FloatKey>(model, id).len(),
        RotationKey::CURVE => keys::<RotationKey>(model, id).len(),
        MarkerKey::CURVE => keys::<MarkerKey>(model, id).len(),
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
fn key_arg<V: Clone + 'static>(
    value: &LuaValue,
    n: usize,
    name: &str,
) -> mlua::Result<CurveKey<V>> {
    if value.is_nil() {
        return missing(n);
    }
    let key = from_lua(value).ok().as_ref().and_then(key_of::<V>);
    match key {
        Some(key) => Ok(key),
        None => cannot_cast(value, name),
    }
}

/// The two values in an answer such as `{ true, 3 }`.
fn added(lua: &Lua, (added, index): (bool, usize)) -> mlua::Result<LuaValue> {
    let index = LuaValue::Number((index + 1) as f64);
    array(lua, [LuaValue::Boolean(added), index])
}

fn put_key<V: Clone + 'static>(
    lua: &Lua,
    s: &Shared,
    curve: InstanceId,
    args: &Args,
    name: &str,
) -> mlua::Result<LuaValue>
where
    CurveKey<V>: Kept,
{
    let key = key_arg::<V>(args.get(1), 1, name)?;
    let mut all = keys::<CurveKey<V>>(&s.model.borrow(), curve).to_vec();
    let answer = insert(&mut all, key);
    set_keys(s, curve, all)?;
    added(lua, answer)
}

fn put_keys<V: Clone + 'static>(
    s: &Shared,
    curve: InstanceId,
    args: &Args,
    name: &str,
) -> mlua::Result<LuaValue>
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
        all.push(key_arg::<V>(&key?, 1, name)?);
    }
    let all = sorted(all);
    let count = all.len();
    set_keys(s, curve, all)?;
    Ok(LuaValue::Number(count as f64))
}

/// Whether an instance is a `RotationCurve`; the other curve with the same methods is
/// the `FloatCurve`.
fn turns(s: &Shared, curve: InstanceId) -> bool {
    s.model.borrow().read(curve).is(RotationKey::CURVE)
}

/// Every key of a curve as a script holds it.
fn values(s: &Shared, curve: InstanceId) -> Vec<Value> {
    let model = s.model.borrow();
    if model.read(curve).is(RotationKey::CURVE) {
        let all = keys::<RotationKey>(&model, curve);
        all.iter()
            .map(|key| key_value(ROTATION_KEY, *key))
            .collect()
    } else {
        let all = keys::<FloatKey>(&model, curve);
        all.iter().map(|key| key_value(FLOAT_KEY, *key)).collect()
    }
}

/// The value of each axis of a `Vector3Curve` or an `EulerRotationCurve` at a time.
fn axes_at(model: &DataModel, curve: InstanceId, time: f64) -> [Option<f64>; 3] {
    axis_curves(model, curve).map(|axis| float_at(&keys::<FloatKey>(model, axis?), time))
}

/// The curve of one axis, made if there is none.
fn axis(lua: &Lua, s: &Shared, curve: InstanceId, index: usize) -> mlua::Result<LuaValue> {
    let found = axis_curves(&s.model.borrow(), curve)[index];
    let id = match found {
        Some(id) => id,
        None => {
            let mut model = s.model.borrow_mut();
            let id = or_fail(model.create(FloatKey::CURVE))?;
            let name = ["X", "Y", "Z"][index];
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
pub(super) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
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
                let time = args.cast_number(1)?;
                let model = s.model.borrow();
                let (before, after) = if model.read(curve).is(RotationKey::CURVE) {
                    indices_at(&keys::<RotationKey>(&model, curve), time)
                } else {
                    indices_at(&keys::<FloatKey>(&model, curve), time)
                };
                array(lua, [before, after].map(|n| LuaValue::Number(n as f64)))
            }),
            ("GetKeys", |lua, s, curve, _| {
                let all = values(s, curve);
                let all = all.iter().map(|key| s.to_lua(lua, key));
                array(lua, all.collect::<mlua::Result<Vec<_>>>()?)
            }),
            ("GetValueAtTime", |lua, s, curve, args| {
                let time = args.cast_number(1)?;
                let model = s.model.borrow();
                let of = model.read(curve);
                if of.is(FloatKey::CURVE) {
                    let value = float_at(&keys::<FloatKey>(&model, curve), time);
                    return Ok(value.map_or(LuaValue::Nil, LuaValue::Number));
                }
                if of.is(RotationKey::CURVE) {
                    let turn = rotation_at(&keys::<RotationKey>(&model, curve), time);
                    let frame = turn.map_or(CFrame::IDENTITY, |turn| {
                        CFrame::from_quaternion([0.0; 3], turn)
                    });
                    return s.to_lua(lua, &Value::CFrame(frame));
                }
                three(lua, axes_at(&model, curve, time))
            }),
            ("InsertKey", |lua, s, curve, args| {
                if turns(s, curve) {
                    put_key::<[f64; 4]>(lua, s, curve, args, ROTATION_KEY)
                } else {
                    put_key::<f64>(lua, s, curve, args, FLOAT_KEY)
                }
            }),
            ("SetKeys", |_, s, curve, args| {
                if turns(s, curve) {
                    put_keys::<[f64; 4]>(s, curve, args, ROTATION_KEY)
                } else {
                    put_keys::<f64>(s, curve, args, FLOAT_KEY)
                }
            }),
            ("RemoveKeyAtIndex", |_, s, curve, args| {
                if turns(s, curve) {
                    remove::<RotationKey>(s, curve, args)
                } else {
                    remove::<FloatKey>(s, curve, args)
                }
            }),
            ("X", |lua, s, curve, _| axis(lua, s, curve, 0)),
            ("Y", |lua, s, curve, _| axis(lua, s, curve, 1)),
            ("Z", |lua, s, curve, _| axis(lua, s, curve, 2)),
            ("GetAnglesAtTime", |lua, s, curve, args| {
                let time = args.cast_number(1)?;
                three(lua, axes_at(&s.model.borrow(), curve, time))
            }),
            ("GetRotationAtTime", |lua, s, curve, args| {
                let time = args.cast_number(1)?;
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
                let time = args.cast_number(1)?;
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
    )?;

    let s = shared.clone();
    let float = guard(lua, "new", move |lua, args| {
        let (time, value) = (args.number(0)?, args.number(1)?);
        s.to_lua(
            lua,
            &key_value(FLOAT_KEY, CurveKey::new(time, value, mode(&s, &args)?)),
        )
    })?;
    let s = shared.clone();
    let rotation = guard(lua, "new", move |lua, args| {
        let time = args.number(0)?;
        let Ok(Value::CFrame(frame)) = from_lua(args.get(1)) else {
            return args.bad(1, "CFrame");
        };
        let key = CurveKey::new(time, frame.to_quaternion(), mode(&s, &args)?);
        s.to_lua(lua, &key_value(ROTATION_KEY, key))
    })?;
    libraries.raw_set(FLOAT_KEY, library(lua, vec![("new", float)])?)?;
    libraries.raw_set(ROTATION_KEY, library(lua, vec![("new", rotation)])?)
}

/// The interpolation given to a key's constructor: cubic if none is.
fn mode(s: &Shared, args: &Args) -> mlua::Result<Interpolation> {
    let number = enum_arg(s, args, 2, MODE, Interpolation::default().number())?;
    Ok(Interpolation::from_number(number).unwrap_or_default())
}

/// Three numbers as a table; one that is not there leaves its place empty.
fn three(lua: &Lua, values: [Option<f64>; 3]) -> mlua::Result<LuaValue> {
    let table = lua.create_table_with_capacity(3, 0)?;
    for (index, value) in values.into_iter().enumerate() {
        table.raw_set(index + 1, value)?;
    }
    Ok(LuaValue::Table(table))
}
