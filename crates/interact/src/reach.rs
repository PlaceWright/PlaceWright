//! Which detector a part answers to, and how far away a player's character is.

use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::{model, DataModel, InstanceId};

/// How much farther than it may a client's word is still taken from: the character has
/// moved since it was said.
pub const SLACK: f32 = 10.0;

/// The detector that a click on a part is for: the first of the nearest thing that holds
/// one, going up from the part. A `DragDetector` that is off is passed over.
pub fn detector_for(model: &DataModel, part: InstanceId) -> Option<InstanceId> {
    let top = model.service("Workspace")?;
    let mut at = Some(part);
    while let Some(holder) = at.filter(|holder| *holder != top) {
        let children = model.children(holder).ok()?;
        let found = children.into_iter().find(|child| {
            let read = model.read(*child);
            read.is("ClickDetector") && (!read.is("DragDetector") || read.flag("Enabled", true))
        });
        if found.is_some() {
            return found;
        }
        at = model.parent(holder).ok()?;
    }
    None
}

/// Where a player's character is, or none without one.
pub fn standing(model: &DataModel, player: Option<InstanceId>) -> Option<[f32; 3]> {
    let character = model.read(player?).instance("Character")?;
    let root = model.find_first_child(character, "HumanoidRootPart").ok()?;
    let part = root.or_else(|| model::primary_part(model, character))?;
    Some(model.read(part).cframe("CFrame")?.position)
}

/// How far a point is from the box of a part.
pub fn to_part(model: &DataModel, part: InstanceId, from: [f32; 3]) -> f32 {
    let read = model.read(part);
    let frame = read.cframe("CFrame").unwrap_or(CFrame::IDENTITY);
    let half = read.vector("Size").unwrap_or_default().map(|n| n / 2.0);
    let at = frame.point_to_object(from);
    let near = [0, 1, 2].map(|i| at[i].clamp(-half[i], half[i]));
    length(sub(at, near))
}

/// Whether a player is near enough to a detector to use it: its character is no farther
/// than the detector lets it be from the nearest part the detector is for. A player with
/// no character is nowhere, and near enough to everything.
pub fn within(
    model: &DataModel,
    player: Option<InstanceId>,
    detector: InstanceId,
    slack: f32,
) -> bool {
    let Some(from) = standing(model, player) else {
        return true;
    };
    let most = model.read(detector).number("MaxActivationDistance", 32.0) + slack;
    let Ok(Some(holder)) = model.parent(detector) else {
        return false;
    };
    let parts = model::parts(model, holder);
    parts.iter().any(|part| to_part(model, *part, from) <= most)
}
