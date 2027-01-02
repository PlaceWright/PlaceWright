//! Limbs put in the place of others, and limbs joined by their attachments.

use std::collections::BTreeSet;

use placewright_core::humanoid::root_part;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

use super::attachments::{self, RIG};
use super::{accessories, character_of, limits, scale};

/// The joints of a character that hold this part at one end.
fn joints_at(model: &DataModel, character: InstanceId, part: InstanceId) -> Vec<InstanceId> {
    let mut found = model.descendants(character).unwrap_or_default();
    found.retain(|id| {
        let read = model.read(*id);
        (read.is("Motor6D") || read.is("Weld"))
            && [read.instance("Part0"), read.instance("Part1")].contains(&Some(part))
    });
    found
}

/// `Humanoid:ReplaceBodyPartR15`: the part takes the place, the name and the joints of
/// the one of that name. Says whether there was one.
pub(crate) fn replace(
    model: &mut DataModel,
    humanoid: InstanceId,
    name: &str,
    part: InstanceId,
) -> Result<bool, Error> {
    let Some(character) = character_of(model, humanoid) else {
        return Ok(false);
    };
    let Some(old) = model.find_first_child(character, name)? else {
        return Ok(false);
    };
    if old == part {
        return Ok(true);
    }
    scale::size_newcomer(model, humanoid, part, name == "Head")?;
    model.set(part, "Name", Value::string(name))?;
    for property in ["CFrame", "Anchored", "CanCollide", "Massless"] {
        let value = model.get(old, property)?;
        model.set(part, property, value)?;
    }
    let joints = joints_at(model, character, old);
    for joint in joints.iter().copied() {
        for (end, frame) in [("Part0", "C0"), ("Part1", "C1")] {
            if model.read(joint).instance(end) != Some(old) {
                continue;
            }
            model.set(joint, end, Value::Instance(Some(part)))?;
            let rig = format!("{}{RIG}", model.name(joint)?);
            if let Some(at) = model.find_first_child(part, &rig)? {
                let at = attachments::frame(model, at);
                model.set(joint, frame, Value::CFrame(at))?;
            }
        }
        if model.parent(joint)? == Some(old) {
            model.set_parent(joint, Some(part))?;
        }
    }
    if model.read(character).instance("PrimaryPart") == Some(old) {
        model.set(character, "PrimaryPart", Value::Instance(Some(part)))?;
    }
    model.set_parent(part, Some(character))?;
    model.destroy(old)?;
    for joint in joints {
        limits::mark(model, joint)?;
    }
    for accessory in accessories::worn_by(model, character) {
        accessories::hang(model, character, accessory)?;
    }
    placewright_rig::assemble_under(model, character);
    Ok(true)
}

/// The `Motor6D` of that name between two parts, or a new one inside the second.
fn joint_between(
    model: &mut DataModel,
    character: InstanceId,
    name: &str,
    (from, to): (InstanceId, InstanceId),
) -> Result<InstanceId, Error> {
    for joint in joints_at(model, character, to) {
        let read = model.read(joint);
        if read.is("Motor6D")
            && read.instance("Part0") == Some(from)
            && read.instance("Part1") == Some(to)
        {
            return Ok(joint);
        }
    }
    let joint = model.create("Motor6D")?;
    for (property, value) in [
        ("Name", Value::string(name)),
        ("Part0", Value::Instance(Some(from))),
        ("Part1", Value::Instance(Some(to))),
    ] {
        model.set(joint, property, value)?;
    }
    model.set_parent(joint, Some(to))?;
    limits::mark(model, joint)?;
    Ok(joint)
}

/// `Humanoid:BuildRigFromAttachments`: from the root part outwards, joins each part to
/// the one that has a rig attachment of the same name.
pub(crate) fn build_rig(model: &mut DataModel, humanoid: InstanceId) -> Result<(), Error> {
    let Some((character, root)) = root_part(model, humanoid) else {
        return Ok(());
    };
    let mut parts = model.children(character)?;
    parts.retain(|part| model.is_a(*part, "BasePart") == Ok(true));
    let mut reached = BTreeSet::from([root]);
    let mut todo = vec![root];
    while let Some(from) = todo.pop() {
        for attachment in attachments::on(model, from) {
            let name = model.name(attachment)?;
            let Some(joint) = name.strip_suffix(RIG) else {
                continue;
            };
            for to in &parts {
                if reached.contains(to) {
                    continue;
                }
                let Some(other) = model.find_first_child(*to, &name)? else {
                    continue;
                };
                let ends: [CFrame; 2] = [attachment, other].map(|at| attachments::frame(model, at));
                let made = joint_between(model, character, joint, (from, *to))?;
                model.set(made, "C0", Value::CFrame(ends[0]))?;
                model.set(made, "C1", Value::CFrame(ends[1]))?;
                reached.insert(*to);
                todo.push(*to);
            }
        }
    }
    scale::refresh(model, humanoid)?;
    placewright_rig::assemble_under(model, character);
    Ok(())
}
