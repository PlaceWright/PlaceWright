//! The attachments of a body: where its limbs join, and where things hang on it.

use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};
use placewright_rig::joints::joints_under;

/// What a rig attachment's name ends with, after the name of its joint.
pub(crate) const RIG: &str = "RigAttachment";

/// The points things hang on: the name, the part, and where on it, in halves of the
/// part's size from its middle. Our own, for our own rig.
const POINTS: [(&str, &str, [f32; 3]); 17] = [
    ("HatAttachment", "Head", [0.0, 1.0, 0.0]),
    ("HairAttachment", "Head", [0.0, 1.0, 0.0]),
    ("FaceFrontAttachment", "Head", [0.0, 0.0, -1.0]),
    ("FaceCenterAttachment", "Head", [0.0, 0.0, 0.0]),
    ("NeckAttachment", "UpperTorso", [0.0, 1.0, 0.0]),
    ("BodyFrontAttachment", "UpperTorso", [0.0, 0.0, -1.0]),
    ("BodyBackAttachment", "UpperTorso", [0.0, 0.0, 1.0]),
    ("LeftCollarAttachment", "UpperTorso", [-1.0, 1.0, 0.0]),
    ("RightCollarAttachment", "UpperTorso", [1.0, 1.0, 0.0]),
    ("WaistFrontAttachment", "LowerTorso", [0.0, 0.0, -1.0]),
    ("WaistBackAttachment", "LowerTorso", [0.0, 0.0, 1.0]),
    ("WaistCenterAttachment", "LowerTorso", [0.0, 0.0, 0.0]),
    ("LeftShoulderAttachment", "LeftUpperArm", [0.0, 1.0, 0.0]),
    ("RightShoulderAttachment", "RightUpperArm", [0.0, 1.0, 0.0]),
    ("LeftGripAttachment", "LeftHand", [0.0, -1.0, 0.0]),
    ("RightGripAttachment", "RightHand", [0.0, -1.0, 0.0]),
    ("RootAttachment", "HumanoidRootPart", [0.0, 0.0, 0.0]),
];

fn add(model: &mut DataModel, part: InstanceId, name: &str, at: CFrame) -> Result<(), Error> {
    if model.find_first_child(part, name)?.is_some() {
        return Ok(());
    }
    let attachment = model.create("Attachment")?;
    model.set(attachment, "Name", Value::string(name))?;
    model.set(attachment, "CFrame", Value::CFrame(at))?;
    model.set_parent(attachment, Some(part))
}

/// Gives a body the attachments it lacks.
pub(crate) fn add_all(model: &mut DataModel, character: InstanceId) -> Result<(), Error> {
    for joint in joints_under(model, character) {
        let name = format!("{}{RIG}", model.name(joint.instance)?);
        add(model, joint.part0, &name, joint.c0)?;
        add(model, joint.part1, &name, joint.c1)?;
    }
    for (name, part, halves) in POINTS {
        let Some(part) = model.find_first_child(character, part)? else {
            continue;
        };
        let size = model.read(part).vector("Size").unwrap_or([0.0; 3]);
        let at = [0, 1, 2].map(|axis| halves[axis] * size[axis] / 2.0);
        // What is held points ahead, out of the hand.
        let turned = if name.ends_with("GripAttachment") {
            CFrame::from_euler_xyz([-90.0, 0.0, 0.0])
        } else {
            CFrame::IDENTITY
        };
        add(model, part, name, turned.with_position(at))?;
    }
    Ok(())
}

/// Where an attachment is on its part.
pub(crate) fn frame(model: &DataModel, attachment: InstanceId) -> CFrame {
    let read = model.read(attachment);
    read.cframe("CFrame").unwrap_or(CFrame::IDENTITY)
}

/// The attachments that are children of a part.
pub(crate) fn on(model: &DataModel, part: InstanceId) -> Vec<InstanceId> {
    let mut found = model.children(part).unwrap_or_default();
    found.retain(|id| model.is_a(*id, "Attachment") == Ok(true));
    found
}
