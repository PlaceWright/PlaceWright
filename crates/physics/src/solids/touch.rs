//! Which parts touch, and telling whoever listens when that changes.
//!
//! A pair is told of when one of the two is listened to, both may be touched, they
//! are not of one assembly and not both held still. It begins when the two are
//! found in contact after a step in which either moved, or when the step itself had
//! them strike and part again, and ends when a later step finds them apart.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::{humanoid, touch, DataModel, InstanceId, Signal, Value};
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::bounding_volume::BoundingVolume;
use rapier3d::parry::partitioning::BvhNode;

use super::query::{shares_space, sweep_onto, Swept};
use super::{Solid, Solids};
use crate::rapier::pose;

/// How near two parts are when they touch, in studs. What rests on another is held a
/// hair off or a hair into it.
const NEAR: f32 = 0.02;

/// How near for a limb of a character, whose capsule and not its limbs is what stands
/// on the floor and is stopped by walls.
const NEAR_LIMB: f32 = 0.1;

type Pair = (InstanceId, InstanceId);

fn pair(one: InstanceId, two: InstanceId) -> Pair {
    if one < two {
        (one, two)
    } else {
        (two, one)
    }
}

/// What a step told of touches.
#[derive(Debug, Default)]
pub(crate) struct Touches {
    pairs: BTreeSet<Pair>,
    of: BTreeMap<InstanceId, BTreeSet<InstanceId>>,
    /// Pairs the last step had strike each other.
    struck: BTreeSet<Pair>,
    /// Those of the step before, to be looked at again whether they moved or not.
    fleeting: BTreeSet<Pair>,
    /// The parts the last step carried further than they are thick, and from where.
    flown: BTreeMap<InstanceId, CFrame>,
}

/// What the finder of touches is told of the world besides the parts.
pub(crate) struct Around<'a> {
    /// The parts of characters.
    pub(crate) limbs: &'a BTreeSet<InstanceId>,
    /// The terrain, and whether a solid comes within a distance of its ground.
    pub(crate) terrain: Option<InstanceId>,
    pub(crate) on_ground: &'a dyn Fn(&Solid, f32) -> bool,
}

impl Touches {
    /// Notes that a step had two parts strike.
    pub(crate) fn strike(&mut self, one: InstanceId, two: InstanceId) {
        self.struck.insert(pair(one, two));
    }

    /// Notes where a part that a step carried was before it.
    pub(crate) fn fly(&mut self, part: InstanceId, from: CFrame, to: CFrame, size: [f32; 3]) {
        let thick = size[0].min(size[1]).min(size[2]);
        if length(sub(to.position, from.position)) > thick / 2.0 {
            self.flown.insert(part, from);
        }
    }

    fn clear(&mut self) {
        *self = Touches::default();
    }

    fn begin(&mut self, (one, two): Pair) -> bool {
        self.of.entry(one).or_default().insert(two);
        self.of.entry(two).or_default().insert(one);
        self.pairs.insert((one, two))
    }

    fn end(&mut self, (one, two): Pair) -> bool {
        for (from, other) in [(one, two), (two, one)] {
            if let Some(others) = self.of.get_mut(&from) {
                others.remove(&other);
                if others.is_empty() {
                    self.of.remove(&from);
                }
            }
        }
        self.pairs.remove(&(one, two))
    }
}

/// The parts that are listened to, once those nobody listens to any more, or that may
/// not be touched any more, have been let go.
pub(crate) fn listened(model: &mut DataModel) -> BTreeSet<InstanceId> {
    let all: Vec<InstanceId> = model.instances_of(touch::TRANSMITTER).collect();
    let mut heard = BTreeSet::new();
    for one in all {
        let Ok(Some(part)) = model.parent(one) else {
            continue;
        };
        let may = model.read(part).flag("CanTouch", true);
        if !may {
            for name in touch::SIGNALS {
                model.disconnect_all(part, &Signal::named(name));
            }
        }
        if may && touch::is_heard(model, part) {
            heard.insert(part);
        } else if touch::is_own(model, one) {
            // Fails only for one already gone, which needs nothing more.
            let _ = model.destroy(one);
        }
    }
    // A limb that came after its `Humanoid` was listened to holds nothing that says so.
    let humanoids: Vec<InstanceId> = model.instances_of(humanoid::CLASS).collect();
    for one in humanoids {
        let character = model.parent(one).ok().flatten();
        let Some(character) = character.filter(|_| touch::hears(model, one)) else {
            continue;
        };
        let limbs = model.children(character).unwrap_or_default().into_iter();
        heard.extend(limbs.filter(|limb| {
            model.is_a(*limb, super::PART_CLASS) == Ok(true)
                && model.read(*limb).flag("CanTouch", true)
        }));
    }
    heard
}

impl Solids {
    /// Finds which parts began to touch and which no longer do, and fires the signals
    /// of both.
    pub(crate) fn touch(
        &mut self,
        model: &mut DataModel,
        touches: &mut Touches,
        heard: &BTreeSet<InstanceId>,
        around: &Around,
    ) {
        if heard.is_empty() {
            touches.clear();
            self.forget_moved();
            return;
        }
        let by_group = model.service("Workspace").is_some_and(|workspace| {
            model
                .read(workspace)
                .flag("TouchesUseCollisionGroups", false)
        });
        self.joints(model);
        let moved = self.take_moved();
        let struck = std::mem::take(&mut touches.struck);
        let fleeting = std::mem::take(&mut touches.fleeting);
        let flown = std::mem::take(&mut touches.flown);
        let may = |one: &Solid, two: Option<&Solid>| {
            let Some(two) = two else {
                return !self.is_still(one) && one.part.touches;
            };
            (heard.contains(&one.id) || heard.contains(&two.id))
                && one.part.touches
                && two.part.touches
                && !(self.is_still(one) && self.is_still(two))
                && self.joints.lot(one.id) != self.joints.lot(two.id)
                && (!by_group
                    || one
                        .part
                        .desc
                        .group
                        .zip(two.part.desc.group)
                        .is_none_or(|(a, b)| self.groups.collide(a, b)))
        };
        let near = |one: InstanceId, two: InstanceId| {
            if around.limbs.contains(&one) || around.limbs.contains(&two) {
                NEAR_LIMB
            } else {
                NEAR
            }
        };

        let mut now: BTreeSet<Pair> = BTreeSet::new();
        for id in &moved {
            let Some(solid) = self.get(*id) else {
                continue;
            };
            if let Some(ground) = around.terrain {
                let told = heard.contains(id) || heard.contains(&ground);
                if told && may(solid, None) && (around.on_ground)(solid, near(*id, *id)) {
                    now.insert(pair(*id, ground));
                }
            }
            let from = flown.get(id).map(pose);
            let mut bounds = solid.shape.compute_aabb(&solid.at);
            if let Some(from) = &from {
                bounds.merge(&solid.shape.compute_aabb(from));
            }
            let bounds = bounds.loosened(NEAR_LIMB);
            let others = self
                .tree
                .leaves(|node: &BvhNode| node.aabb().intersects(&bounds));
            for slot in others {
                let Some(Some(other)) = self.slots.get(slot as usize) else {
                    continue;
                };
                let both = pair(*id, other.id);
                if other.id == *id || now.contains(&both) || !may(solid, Some(other)) {
                    continue;
                }
                let margin = near(*id, other.id);
                if shares_space(&*solid.shape, &solid.at, &*other.shape, &other.at, margin)
                    || from.is_some_and(|from| passed(solid, &from, other))
                {
                    now.insert(both);
                }
            }
        }
        // A pair that struck and parted within the step touched all the same.
        for both in struck {
            let (Some(one), Some(two)) = (self.get(both.0), self.get(both.1)) else {
                continue;
            };
            if may(one, Some(two)) && now.insert(both) {
                touches.fleeting.insert(both);
            }
        }

        let looked_at = |both: &Pair| {
            moved.contains(&both.0) || moved.contains(&both.1) || fleeting.contains(both)
        };
        let ended: Vec<Pair> = touches
            .pairs
            .iter()
            .filter(|both| looked_at(both) && !now.contains(both))
            .copied()
            .collect();
        for both in ended {
            touches.end(both);
            tell(model, both, false);
        }
        for both in now {
            if touches.begin(both) {
                tell(model, both, true);
            }
        }
    }

    /// Whether a part is held where it is: anchored, or joined to one that is.
    fn is_still(&self, solid: &Solid) -> bool {
        use crate::world::Motion::Fixed;
        solid.part.desc.motion == Fixed || self.joints.is_held(solid.id)
    }

    /// The parts a part is in contact with, as `GetTouchingParts` counts them.
    pub(crate) fn touching(&mut self, model: &DataModel, id: InstanceId) -> Vec<InstanceId> {
        self.joints(model);
        let counts = |solid: &Solid| {
            solid.part.desc.collides || touch::transmitter(model, solid.id).is_some()
        };
        let Some(solid) = self.get(id).filter(|solid| counts(solid)) else {
            return Vec::new();
        };
        let lot = self.joints.lot(id);
        let skip = |other: InstanceId| {
            other == id || self.joints.lot(other) == lot || !self.get(other).is_some_and(counts)
        };
        let sieve = super::Sieve {
            skip: &skip,
            group: solid.part.desc.group,
            by_can_collide: false,
        };
        self.overlaps_any(&*solid.shape, &solid.at, &sieve)
    }
}

/// Whether a part met another on its way from a place to where it is.
fn passed(solid: &Solid, from: &Pose, other: &Solid) -> bool {
    let way: Vector = solid.at.translation - from.translation;
    let reach = way.length();
    let Some(way) = way.try_normalize() else {
        return false;
    };
    let mut at = solid.at;
    at.translation = from.translation;
    let swept = Swept {
        shape: &*solid.shape,
        at,
        way,
        reach,
        margin: 0.0,
    };
    sweep_onto(&swept, &*other.shape, &other.at, reach).is_some()
}

/// Fires what tells of a touch on both parts, and on the `Humanoid` of a limb.
fn tell(model: &mut DataModel, (one, two): Pair, begins: bool) {
    let names: &[&str] = if begins {
        &["Touched", "LocalSimulationTouched"]
    } else {
        &["TouchEnded", "StoppedTouching"]
    };
    for (part, other) in [(one, two), (two, one)] {
        let args = [Value::Instance(Some(other))];
        for name in names {
            model.fire_named(part, name, &args);
        }
        if !begins {
            continue;
        }
        let Some(humanoid) = touch::humanoid_of(model, part) else {
            continue;
        };
        let own = model
            .parent(humanoid)
            .ok()
            .flatten()
            .is_some_and(|character| model.is_descendant_of(other, character) == Ok(true));
        if !own {
            let args = [Value::Instance(Some(other)), Value::Instance(Some(part))];
            model.fire_named(humanoid, "Touched", &args);
        }
    }
}
