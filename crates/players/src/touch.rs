//! Which characters touch a part: for seats, team spawns and dropped tools.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::vector::{cross, dot, length, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

/// How far apart two boxes may be and still touch, in studs: a character stands a hair
/// over what it stands on.
const MARGIN: f32 = 0.15;

/// How far a head reaches above the root part, in studs.
const HEAD: f32 = 1.0;

/// A limb of a character came to touch another part: `Humanoid.Touched(other, limb)`
/// fires, unless that part is of the same character. Whoever finds what touches what
/// calls it for every limb.
pub fn limb_touched(model: &mut DataModel, limb: InstanceId, other: InstanceId) {
    let Ok(Some(character)) = model.parent(limb) else {
        return;
    };
    let humanoid = model.find_first_child_of_class(character, humanoid::CLASS);
    let Ok(Some(humanoid)) = humanoid else {
        return;
    };
    if model.is_descendant_of(other, character) != Ok(true) {
        let told = [other, limb].map(|part| Value::Instance(Some(part)));
        model.fire_named(humanoid, "Touched", &told);
    }
}

/// A box turned any way.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Solid {
    at: CFrame,
    half: [f32; 3],
}

impl Solid {
    /// The box of a part.
    pub(crate) fn of(model: &DataModel, part: InstanceId) -> Option<Solid> {
        let read = model.read(part);
        Some(Solid {
            at: read.cframe("CFrame")?,
            half: read.finite_vector("Size")?.map(|n| n / 2.0),
        })
    }

    /// Whether two boxes touch: no plane parts them.
    pub(crate) fn touches(&self, other: &Solid) -> bool {
        let apart = sub(other.at.position, self.at.position);
        if length(apart) > length(self.half) + length(other.half) + MARGIN {
            return false;
        }
        let axes = |solid: &Solid| {
            [
                solid.at.right_vector(),
                solid.at.up_vector(),
                solid.at.back_vector(),
            ]
        };
        let (mine, theirs) = (axes(self), axes(other));
        let reach = |half: &[f32; 3], axes: &[[f32; 3]; 3], along| -> f32 {
            (0..3).map(|n| (half[n] * dot(axes[n], along)).abs()).sum()
        };
        let parts = |axis: [f32; 3]| {
            let long = length(axis);
            // Two edges that run the same way give no axis of their own.
            long > 1e-3
                && dot(apart, axis).abs()
                    > reach(&self.half, &mine, axis)
                        + reach(&other.half, &theirs, axis)
                        + MARGIN * long
        };
        let edges = mine
            .iter()
            .flat_map(|a| theirs.iter().map(|b| cross(*a, *b)));
        !mine.into_iter().chain(theirs).chain(edges).any(parts)
    }
}

/// A living character that can touch things.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Toucher {
    pub(crate) humanoid: InstanceId,
    pub(crate) character: InstanceId,
    pub(crate) root: InstanceId,
    pub(crate) solid: Solid,
}

/// Every living character under `Workspace`, from its feet to its head.
pub(crate) fn touchers(model: &DataModel) -> Vec<Toucher> {
    let Some(workspace) = model.service("Workspace") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for humanoid in model.instances_of(humanoid::CLASS) {
        if model.is_descendant_of(humanoid, workspace) != Ok(true)
            || humanoid::state(model, humanoid) == HumanoidState::Dead
        {
            continue;
        }
        let Some((character, root)) = humanoid::root_part(model, humanoid) else {
            continue;
        };
        let Some(mut solid) = Solid::of(model, root) else {
            continue;
        };
        let legs = humanoid::standing_height(model, character, humanoid).max(0.0);
        let middle = CFrame::from_position([0.0, (HEAD - legs) / 2.0, 0.0]);
        solid.at = solid.at.times(&middle);
        solid.half[1] += (HEAD + legs) / 2.0;
        found.push(Toucher {
            humanoid,
            character,
            root,
            solid,
        });
    }
    found
}
