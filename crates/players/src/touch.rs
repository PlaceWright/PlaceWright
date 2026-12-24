//! Which characters touch a part: for seats, team spawns and dropped tools.
//!
//! A character touches with its limbs, the parts right under its model, as `Touched`
//! has it. The boxes of the parts say who may; whoever simulates them, if anyone does,
//! says by their true shapes who does.

use std::cell::OnceCell;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::vector::{cross, dot, length, sub};
use placewright_core::value::CFrame;
use placewright_core::world::{Filter, Overlap, PartWorld, Probe};
use placewright_core::{DataModel, InstanceId};

/// How far apart two parts may be and still touch, in studs, as for `Touched` of a
/// limb: a character stands a hair over what it stands on.
const MARGIN: f32 = 0.1;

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
#[derive(Clone, Debug)]
pub(crate) struct Toucher {
    pub(crate) humanoid: InstanceId,
    pub(crate) character: InstanceId,
    pub(crate) root: InstanceId,
    /// Its limbs that may be touched.
    limbs: Vec<(InstanceId, Solid)>,
    /// How far from its root part a limb reaches, in studs.
    reach: f32,
    middle: [f32; 3],
}

/// The characters of one step that can touch things, found when first asked for.
pub(crate) struct Touchers<'w> {
    world: Option<&'w dyn PartWorld>,
    all: OnceCell<Vec<Toucher>>,
}

impl<'w> Touchers<'w> {
    /// Those of a tree whose parts `world` simulates.
    pub(crate) fn new(world: Option<&'w dyn PartWorld>) -> Self {
        Touchers {
            world,
            all: OnceCell::new(),
        }
    }

    /// Every living character under `Workspace`.
    pub(crate) fn all(&self, model: &DataModel) -> &[Toucher] {
        self.all.get_or_init(|| touchers(model))
    }

    /// Whether a limb of the character touches a part, whose box is `solid`.
    pub(crate) fn touches(
        &self,
        model: &DataModel,
        toucher: &Toucher,
        part: InstanceId,
        solid: &Solid,
    ) -> bool {
        let apart = length(sub(solid.at.position, toucher.middle));
        if apart > length(solid.half) + toucher.reach + MARGIN
            || !model.read(part).flag("CanTouch", true)
        {
            return false;
        }
        let limbs = toucher.limbs.iter();
        let near: Vec<InstanceId> = limbs
            .filter(|(_, limb)| limb.touches(solid))
            .map(|(limb, _)| *limb)
            .collect();
        let Some(world) = self.world.filter(|_| !near.is_empty()) else {
            return !near.is_empty();
        };
        let of = Overlap {
            margin: MARGIN,
            boxes: false,
            most: 1,
        };
        let others = |id| !near.contains(&id);
        let filter = Filter::past(&others, true);
        let met = world.overlapping(model, Probe::Part(part, None), &solid.at, of, &filter);
        !met.is_empty()
    }
}

fn touchers(model: &DataModel) -> Vec<Toucher> {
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
        let Some(own) = Solid::of(model, root) else {
            continue;
        };
        let parts = model.children(character).unwrap_or_default().into_iter();
        let limbs: Vec<(InstanceId, Solid)> = parts
            .filter(|part| {
                model.is_a(*part, "BasePart") == Ok(true)
                    && model.read(*part).flag("CanTouch", true)
            })
            .filter_map(|part| Some((part, Solid::of(model, part)?)))
            .collect();
        let middle = own.at.position;
        let reach = limbs
            .iter()
            .map(|(_, limb)| length(sub(limb.at.position, middle)) + length(limb.half))
            .fold(0.0, f32::max);
        found.push(Toucher {
            humanoid,
            character,
            root,
            limbs,
            reach,
            middle,
        });
    }
    found
}
