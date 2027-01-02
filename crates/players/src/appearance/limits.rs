//! How far the joints of an R15 body turn.
//!
//! On Roblox a standard body's joints are `AnimationConstraint`s, each with a
//! `BallSocketConstraint` beside it. Ours are `Motor6D`s with a [mark](LIMITED_JOINT) that
//! says the same, which an `IKControl` goes by. What puts a body together there gives its
//! joints their limits, and so it does here.

use std::collections::BTreeSet;

use placewright_core::humanoid::LIMITED_JOINT;
use placewright_core::{constraint, DataModel, Error, InstanceId, Value};
use placewright_rig::ik::standard_limit;

use super::attachments::RIG;
use super::{character_of, scale};

const BY_ATTACHMENTS: &str = "AnimationConstraint";
const BALL: &str = "BallSocketConstraint";

/// The property of `StarterPlayer` that says which joints a body has.
const SETTING: &str = "AvatarJointUpgrade";
/// The item of `RolloutState` that turns a setting off.
const DISABLED: u32 = 1;

/// Whether the place has its bodies built with the older joints, which have no limits.
fn is_older(model: &DataModel) -> bool {
    let starter = model.service("StarterPlayer");
    starter.is_some_and(|starter| model.read(starter).item(SETTING, 0) == DISABLED)
}

/// The two parts a joint joins.
fn ends(model: &DataModel, joint: InstanceId) -> Option<[InstanceId; 2]> {
    let read = model.read(joint);
    if read.is("Motor6D") {
        return Some([read.instance("Part0")?, read.instance("Part1")?]);
    }
    let [one, two] = constraint::attachments(model, joint)?;
    let part = |attachment| constraint::seat(model, attachment)?.0;
    Some([part(one)?, part(two)?])
}

/// The name of the rig attachments a joint is made at, without [`RIG`], and the limits of a
/// standard one there: the cone, and how far it twists each way.
fn standard(model: &DataModel, joint: InstanceId) -> Option<(String, [f64; 3])> {
    let [above, moved] = ends(model, joint)?;
    let limit = standard_limit(&model.name(moved).ok()?)?;
    let name = model.children(moved).ok()?.into_iter().find_map(|on| {
        let name = model.name(on).ok()?;
        let joint = name.strip_suffix(RIG)?;
        let other = model.find_first_child(above, &name).ok()?;
        other.is_some().then(|| joint.to_owned())
    })?;
    Some((name, limit))
}

/// Gives a joint that was just made or was given another limb the limits of a standard one,
/// if it joins two parts by their rig attachments.
pub(crate) fn mark(model: &mut DataModel, joint: InstanceId) -> Result<(), Error> {
    if !is_older(model) && standard(model, joint).is_some() {
        model.set_unchecked(joint, LIMITED_JOINT, Value::Bool(true))?;
    }
    Ok(())
}

/// Gives every joint of an R15 body its limits.
pub(crate) fn mark_all(model: &mut DataModel, character: InstanceId) -> Result<(), Error> {
    for id in model.descendants(character)? {
        if model.read(id).is("Motor6D") || model.read(id).is(BY_ATTACHMENTS) {
            mark(model, id)?;
        }
    }
    Ok(())
}

/// Sees to the bodies that came into the world since the last step. One of the newer joints
/// that is sized as its `Humanoid`'s numbers say has its joints' limits made anew, whatever
/// the file had.
pub(crate) fn refresh(
    model: &mut DataModel,
    seen: &mut BTreeSet<InstanceId>,
    humanoids: &[InstanceId],
) {
    let Some(workspace) = model.service("Workspace") else {
        return;
    };
    seen.retain(|humanoid| model.is_descendant_of(*humanoid, workspace) == Ok(true));
    for humanoid in humanoids {
        if !seen.contains(humanoid) && model.is_descendant_of(*humanoid, workspace) == Ok(true) {
            seen.insert(*humanoid);
            let _ = enter(model, *humanoid);
        }
    }
}

fn enter(model: &mut DataModel, humanoid: InstanceId) -> Result<(), Error> {
    let Some(character) = character_of(model, humanoid) else {
        return Ok(());
    };
    if !scale::is_sized(model, humanoid) || is_older(model) {
        return Ok(());
    }
    let all = model.descendants(character)?;
    let (mut marks, mut resets) = (Vec::new(), Vec::new());
    for joint in all.iter().filter(|id| model.read(**id).is(BY_ATTACHMENTS)) {
        let Some((name, [cone, low, high])) = standard(model, *joint) else {
            continue;
        };
        let name = format!("{name}BallSocket");
        let mut balls = all.iter().filter(|id| model.read(**id).is(BALL));
        let Some(ball) = balls.find(|id| model.name(**id).is_ok_and(|own| *own == name)) else {
            marks.push(*joint);
            continue;
        };
        resets.push((*ball, [cone, low, high]));
    }
    for joint in marks {
        model.set_unchecked(joint, LIMITED_JOINT, Value::Bool(true))?;
    }
    for (ball, [cone, low, high]) in resets {
        for (property, value) in [
            ("LimitsEnabled", Value::Bool(true)),
            ("UpperAngle", Value::Number(cone)),
            ("TwistLimitsEnabled", Value::Bool(true)),
            ("TwistLowerAngle", Value::Number(low)),
            ("TwistUpperAngle", Value::Number(high)),
        ] {
            model.set(ball, property, value)?;
        }
    }
    Ok(())
}
