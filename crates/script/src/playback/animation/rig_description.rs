//! What scripts call on a `HumanoidRigDescription` and on a `DigitsRigDescription`.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::description::{
    finger_control, joint_named, joint_names, r15_joint_names, set_finger_control, set_finger_tip,
    FINGERS, R6_JOINT_NAMES,
};

use super::{add, array, nothing, CONTROLLER, HUMANOID};
use crate::runtime::call::{fail, Args};
use crate::runtime::Shared;

fn names(lua: &Lua, names: impl Iterator<Item = &'static str>) -> mlua::Result<LuaValue> {
    let names = names.map(|name| lua.create_string(name).map(LuaValue::String));
    array(lua, names.collect::<mlua::Result<Vec<_>>>()?)
}

/// The finger the first argument counts to, from 0.
fn finger(args: &Args) -> mlua::Result<usize> {
    let given = args.cast_number(1)?;
    if (1.0..FINGERS.len() as f64 + 1.0).contains(&given) {
        Ok(given as usize - 1)
    } else {
        fail("fingerIndex must be from 1 (Thumb) to 5 (Pinky)")
    }
}

/// The rig a description is of: the nearest instance it is under that holds a
/// `Humanoid` or an `AnimationController`, or else what it is in.
fn rig_of(model: &DataModel, description: InstanceId) -> InstanceId {
    let parent = |id| model.parent(id).ok().flatten();
    let mut above = std::iter::successors(parent(description), |id| parent(*id));
    let holds = |id: &InstanceId| {
        let children = model.children(*id).unwrap_or_default();
        let mut children = children.iter().map(|child| model.read(*child));
        children.any(|child| child.is(HUMANOID) || child.is(CONTROLLER))
    };
    let near = parent(description).unwrap_or(description);
    above.find(holds).unwrap_or(near)
}

/// Adds the methods to the table the glue wraps.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add(
        lua,
        shared,
        raw,
        &[
            ("GetJointFromName", |lua, s, body, args| {
                let joint = joint_named(&s.model.borrow(), body, &args.cast_string(1)?);
                s.to_lua(lua, &Value::Instance(joint))
            }),
            ("GetJointNames", |lua, _, _, _| names(lua, joint_names())),
            ("GetR15JointNames", |lua, _, _, _| {
                names(lua, r15_joint_names())
            }),
            ("GetR6JointNames", |lua, _, _, _| {
                names(lua, R6_JOINT_NAMES.into_iter())
            }),
            ("GetFingerControl", |lua, s, hand, args| {
                let control = finger_control(&s.model.borrow(), hand, finger(args)?);
                s.to_lua(lua, &Value::Vector3(control))
            }),
            // The reference page says that this is all it gives.
            ("GetFingerTip", |lua, s, _, args| {
                finger(args)?;
                s.to_lua(lua, &Value::Vector3([0.0; 3]))
            }),
            ("SetFingerControl", |_, s, hand, args| {
                let (finger, control) = (finger(args)?, args.cast_vector3(2)?);
                let mut model = s.model.borrow_mut();
                let rig = rig_of(&model, hand);
                set_finger_control(&mut model, rig, hand, finger, control);
                nothing()
            }),
            ("SetFingerTip", |_, s, hand, args| {
                let (finger, point) = (finger(args)?, args.cast_vector3(2)?);
                let mut model = s.model.borrow_mut();
                let rig = rig_of(&model, hand);
                set_finger_tip(&mut model, rig, hand, finger, point);
                nothing()
            }),
        ],
    )
}
