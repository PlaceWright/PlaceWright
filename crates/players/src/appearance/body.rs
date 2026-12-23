//! The parts of a body, and the colours of its limbs.

use std::collections::BTreeMap;

use placewright_core::{DataModel, InstanceId, Value};

use super::humanoid_of;

/// One limb: a colour of its own, and the parts it is made of.
pub(crate) struct Limb {
    /// As the `Limb` and `BodyPart` enums name it.
    pub(crate) name: &'static str,
    /// The parts of an R15 body, and then the part of an R6 one.
    pub(crate) parts: &'static [&'static str],
}

/// The limbs, as the `BodyPart` enum orders them.
pub(crate) const LIMBS: [Limb; 6] = [
    Limb {
        name: "Head",
        parts: &["Head"],
    },
    Limb {
        name: "Torso",
        parts: &["UpperTorso", "LowerTorso", "Torso"],
    },
    Limb {
        name: "LeftArm",
        parts: &["LeftLowerArm", "LeftUpperArm", "LeftHand", "Left Arm"],
    },
    Limb {
        name: "RightArm",
        parts: &["RightLowerArm", "RightUpperArm", "RightHand", "Right Arm"],
    },
    Limb {
        name: "LeftLeg",
        parts: &["LeftUpperLeg", "LeftLowerLeg", "LeftFoot", "Left Leg"],
    },
    Limb {
        name: "RightLeg",
        parts: &["RightUpperLeg", "RightLowerLeg", "RightFoot", "Right Leg"],
    },
];

/// The colours of the six limbs, in that order.
pub(crate) type Colors = [[f32; 3]; 6];

/// What a `BodyColors` last coloured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Painted {
    pub(crate) character: InstanceId,
    pub(crate) colors: Colors,
}

/// The limb a part of a body belongs to, by the part's name.
pub fn limb_of(part: &str) -> Option<&'static str> {
    let limb = LIMBS.iter().find(|limb| limb.parts.contains(&part))?;
    Some(limb.name)
}

/// The parts of one limb that the character has.
pub(crate) fn parts_of(model: &DataModel, character: InstanceId, limb: &Limb) -> Vec<InstanceId> {
    let named = |name: &&str| model.find_first_child(character, name).ok()?;
    let parts = limb.parts.iter().filter_map(named);
    parts
        .filter(|part| model.is_a(*part, "BasePart") == Ok(true))
        .collect()
}

/// The colours a `BodyColors` gives.
fn colors_in(model: &DataModel, id: InstanceId) -> Colors {
    let read = model.read(id);
    LIMBS.map(|limb| read.color(&format!("{}Color3", limb.name), [0.0; 3]))
}

/// The colours the character shows now: as its `BodyColors` says, or as its limbs are.
pub(crate) fn colors_of(model: &DataModel, character: InstanceId) -> Colors {
    if let Ok(Some(colors)) = model.find_first_child_of_class(character, "BodyColors") {
        return colors_in(model, colors);
    }
    LIMBS.map(|limb| {
        let part = parts_of(model, character, &limb).into_iter().next();
        part.map_or([0.0; 3], |part| model.read(part).color("Color", [0.0; 3]))
    })
}

/// Colours the limbs whose colour is not what it was.
fn paint(model: &mut DataModel, character: InstanceId, was: Option<&Colors>, now: &Colors) {
    for (at, limb) in LIMBS.iter().enumerate() {
        if was.is_some_and(|was| was[at] == now[at]) {
            continue;
        }
        for part in parts_of(model, character, limb) {
            let _ = model.set(part, "Color", Value::Color3(now[at]));
        }
    }
}

/// Colours each character as the `BodyColors` in it says, once and whenever it changes.
pub(crate) fn refresh(model: &mut DataModel, painted: &mut BTreeMap<InstanceId, Painted>) {
    painted.retain(|id, _| model.contains(*id));
    let all: Vec<InstanceId> = model.instances_of("BodyColors").collect();
    for id in all {
        let Ok(Some(character)) = model.parent(id) else {
            continue;
        };
        let before = painted
            .get(&id)
            .filter(|before| before.character == character);
        let colors = colors_in(model, id);
        if before.is_some_and(|before| before.colors == colors)
            || humanoid_of(model, character).is_none()
        {
            continue;
        }
        let before = before.map(|before| before.colors);
        paint(model, character, before.as_ref(), &colors);
        painted.insert(id, Painted { character, colors });
    }
}

/// Gives the character a `BodyColors` with these colours. A limb that shows its colour
/// already is left as it is drawn, so that putting on what is worn changes nothing.
pub(crate) fn set_colors(
    model: &mut DataModel,
    character: InstanceId,
    colors: Colors,
    painted: &mut BTreeMap<InstanceId, Painted>,
) -> Result<(), placewright_core::Error> {
    let was = colors_of(model, character);
    let id = match model.find_first_child_of_class(character, "BodyColors")? {
        Some(id) => id,
        None => {
            let id = model.create("BodyColors")?;
            model.set(id, "Name", Value::string("Body Colors"))?;
            id
        }
    };
    for (limb, color) in LIMBS.iter().zip(colors) {
        model.set(id, &format!("{}Color3", limb.name), Value::Color3(color))?;
    }
    paint(model, character, Some(&was), &colors);
    painted.insert(id, Painted { character, colors });
    model.set_parent(id, Some(character))
}
