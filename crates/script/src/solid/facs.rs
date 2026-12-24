//! The methods of `EditableMesh` for the poses of a face, one for each `FacsActionUnit`
//! and the corrective ones of two or three.

use mlua::{IntoLuaMulti, Lua, MultiValue, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_mesh::{Frame, Id};

use super::editable::{ask, change};
use super::editing::{cframe, each, frame, id, id_of, none, told};
use super::item;
use crate::runtime::call::{cannot_cast, fail, missing, or_fail, Args, Method};
use crate::runtime::Shared;
use crate::values::from_lua;

const UNIT: &str = "FacsActionUnit";

/// The number of the unit a value is.
fn unit_of(s: &Shared, given: &LuaValue) -> mlua::Result<u8> {
    match item(s, given, UNIT)? {
        Some(Value::Enum(item)) => or_fail(u8::try_from(item.value)),
        _ => cannot_cast(given, UNIT),
    }
}

fn unit(s: &Shared, args: &Args, n: usize) -> mlua::Result<u8> {
    match args.get(n) {
        LuaValue::Nil => missing(n),
        given => unit_of(s, given),
    }
}

fn units(s: &Shared, args: &Args) -> mlua::Result<Vec<u8>> {
    let units = each(args, 1, |given| unit_of(s, given))?;
    if matches!(units.len(), 2 | 3) {
        Ok(units)
    } else {
        fail("a corrective pose is of 2 or 3 different FacsActionUnits")
    }
}

fn enumerated(lua: &Lua, s: &Shared, control: u8) -> mlua::Result<LuaValue> {
    s.to_lua(lua, &Value::enum_item(UNIT, u32::from(control)))
}

/// The bones of a pose, and where each goes.
fn pose(lua: &Lua, s: &Shared, this: InstanceId, controls: &[u8]) -> mlua::Result<MultiValue> {
    let pose = or_fail(ask(s, this, |mesh| mesh.face_pose(controls))?)?;
    let (bones, frames) = (lua.create_table()?, lua.create_table()?);
    for (bone, frame) in pose {
        bones.raw_push(told(bone))?;
        frames.raw_push(s.to_lua(lua, &Value::CFrame(cframe(frame)))?)?;
    }
    (bones, frames).into_lua_multi(lua)
}

/// The bones and the frames that are the second and third arguments.
fn bones(args: &Args) -> mlua::Result<Vec<(Id, Frame)>> {
    let bones = each(args, 2, id_of)?;
    let frames = each(args, 3, |given| match from_lua(given) {
        Ok(Value::CFrame(to)) => Ok(frame(to)),
        _ => cannot_cast(given, "CoordinateFrame"),
    })?;
    if bones.len() != frames.len() {
        return fail("the arrays must be of the same length");
    }
    Ok(bones.into_iter().zip(frames).collect())
}

pub(super) const METHODS: &[(&str, Method)] = &[
    ("GetFacsPose", |lua, s, this, args| {
        pose(lua, s, this, &[unit(s, args, 1)?])
    }),
    ("GetFacsCorrectivePose", |lua, s, this, args| {
        pose(lua, s, this, &units(s, args)?)
    }),
    ("GetFacsPoses", |lua, s, this, _| {
        let all = ask(s, this, |mesh| {
            let single = mesh.faces_posed().filter(|pose| pose.len() == 1);
            single.flatten().copied().collect::<Vec<u8>>()
        })?;
        let list = lua.create_table()?;
        for control in all {
            list.raw_push(enumerated(lua, s, control)?)?;
        }
        list.into_lua_multi(lua)
    }),
    ("GetFacsCorrectivePoses", |lua, s, this, _| {
        let all: Vec<Vec<u8>> = ask(s, this, |mesh| {
            let several = mesh.faces_posed().filter(|pose| pose.len() > 1);
            several.map(<[u8]>::to_vec).collect()
        })?;
        let list = lua.create_table()?;
        for controls in all {
            let pose = lua.create_table()?;
            for control in controls {
                pose.raw_push(enumerated(lua, s, control)?)?;
            }
            list.raw_push(pose)?;
        }
        list.into_lua_multi(lua)
    }),
    ("SetFacsPose", |lua, s, this, args| {
        let (unit, bones) = (unit(s, args, 1)?, bones(args)?);
        change(s, this, |mesh| mesh.set_face_pose(&[unit], &bones))?;
        none(lua)
    }),
    ("SetFacsBonePose", |lua, s, this, args| {
        let (unit, bone) = (unit(s, args, 1)?, id(args, 2)?);
        let to = frame(args.cast_cframe(3)?);
        change(s, this, |mesh| mesh.set_face_bone(unit, bone, to))?;
        none(lua)
    }),
    ("SetFacsCorrectivePose", |lua, s, this, args| {
        let (units, bones) = (units(s, args)?, bones(args)?);
        change(s, this, |mesh| mesh.set_face_pose(&units, &bones))?;
        none(lua)
    }),
];
