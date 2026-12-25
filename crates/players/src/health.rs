//! The health of every `Humanoid` under `Workspace`, and its death.
//!
//! Scripts change `Health` as a plain property. Once a step this module looks at each
//! `Humanoid`, holds its `Health` between zero and `MaxHealth`, tells the change
//! through `HealthChanged`, and kills it when the health is gone, when a script put it
//! in the `Dead` state, or when its character lost its root part. A character whose
//! root part has fallen below `Workspace.FallenPartsDestroyHeight` loses its parts
//! here, which is what kills it.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS, TRUNK};
use placewright_core::value::vector::{add, cross, scale};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::limp;

/// The class every part derives from.
const PART_CLASS: &str = "BasePart";

/// The class every joint that holds two parts together derives from.
const JOINT_CLASS: &str = "JointInstance";

/// How often a character that heals by itself does, in seconds, and how much of its
/// `MaxHealth` it then gets back, as documented.
const HEAL_SECONDS: f64 = 1.0;
const HEAL_SHARE: f64 = 0.01;

/// What is remembered of one `Humanoid` between steps.
#[derive(Debug)]
struct Known {
    /// The `Health` last told through `HealthChanged`.
    health: f64,
    dead: bool,
    /// Whether its character has had a root part. One that then loses it dies.
    had_root: bool,
    /// Whether its character has had a neck, likewise if `RequiresNeck`.
    had_neck: bool,
    /// How long since it last healed by itself, in seconds.
    healing: f64,
}

/// The health of every `Humanoid` under `Workspace`.
#[derive(Debug, Default)]
pub(crate) struct Health {
    known: BTreeMap<InstanceId, Known>,
    /// Set for a copy of a game server's tree: a character that fell off the world
    /// keeps its parts here, because losing them is the server's to decide.
    pub(crate) follows: bool,
}

/// The parts of a character: every part under what holds its `Humanoid`.
fn parts_of(model: &DataModel, character: InstanceId) -> Vec<InstanceId> {
    let all = model.descendants(character).unwrap_or_default();
    all.into_iter()
        .filter(|id| model.is_a(*id, PART_CLASS).unwrap_or(false))
        .collect()
}

/// Whether a character's head is held on: a joint named `Neck` whose parts are there.
fn has_neck(model: &DataModel, character: InstanceId) -> bool {
    let holds = |holder: Option<InstanceId>| {
        let neck = model.find_first_child(holder?, "Neck").ok()??;
        let read = model.read(neck);
        let both = ["Part0", "Part1"].map(|part| read.instance_of(part, PART_CLASS));
        both.into_iter()
            .all(|part| part.is_some_and(|part| matches!(model.parent(part), Ok(Some(_)))))
            .then_some(())
    };
    ["Head", "Torso"]
        .into_iter()
        .any(|name| holds(model.find_first_child(character, name).ok().flatten()).is_some())
}

impl Health {
    /// Whether the `Humanoid` has died.
    pub(crate) fn is_dead(&self, humanoid: InstanceId) -> bool {
        self.known.get(&humanoid).is_some_and(|known| known.dead)
    }

    /// One step: see the module's description. The signals are queued; the caller
    /// flushes them as it does for any other change.
    ///
    /// Those in `heals` get back a hundredth of their `MaxHealth` each second.
    pub(crate) fn step(&mut self, model: &mut DataModel, heals: &BTreeSet<InstanceId>, dt: f64) {
        let Some(workspace) = model.service("Workspace") else {
            self.known.clear();
            return;
        };
        let humanoids: Vec<InstanceId> = model
            .descendants(workspace)
            .unwrap_or_default()
            .into_iter()
            .filter(|id| model.is_a(*id, CLASS).unwrap_or(false))
            .collect();
        let present: BTreeSet<InstanceId> = humanoids.iter().copied().collect();
        self.known.retain(|humanoid, _| present.contains(humanoid));
        let kill_height = model.read(workspace).any_number("FallenPartsDestroyHeight");

        for humanoid in humanoids {
            let mut root = humanoid::root_part(model, humanoid);

            // A character that fell off the world loses its parts, all at once: they
            // are one assembly.
            let fallen = (!self.follows).then_some(kill_height).flatten();
            if let (Some((character, part)), Some(kill_height)) = (root, fallen) {
                let anchored = model.read(part).flag("Anchored", false);
                let at = model.read(part).cframe("CFrame");
                let below = at.is_some_and(|at| f64::from(at.position[1]) < kill_height);
                if below && !anchored {
                    for part in parts_of(model, character) {
                        let _ = model.destroy(part);
                    }
                    root = None;
                }
            }

            // Either may be infinite: a character that cannot be killed.
            let of = model.read(humanoid);
            let read = of.any_number("Health").unwrap_or(0.0);
            let max = of.any_number("MaxHealth").unwrap_or(0.0).max(0.0);
            let mut health = if read.is_nan() {
                0.0
            } else {
                read.clamp(0.0, max)
            };
            let known = self.known.entry(humanoid).or_insert(Known {
                health,
                dead: false,
                had_root: false,
                had_neck: false,
                healing: 0.0,
            });
            known.had_root |= root.is_some();
            // A copy hears of a neck lost with the rest, and leaves the dying to that.
            let neck = root.is_some_and(|(character, _)| has_neck(model, character));
            known.had_neck |= neck;
            let headless = known.had_neck
                && !neck
                && !self.follows
                && model.read(humanoid).flag("RequiresNeck", true);
            if heals.contains(&humanoid) && health > 0.0 && health < max {
                known.healing += dt;
                if known.healing >= HEAL_SECONDS {
                    known.healing -= HEAL_SECONDS;
                    health = (health + max * HEAL_SHARE).min(max);
                }
            } else {
                known.healing = 0.0;
            }

            if known.dead {
                // A dead `Humanoid` stays dead, with no health.
                if read != 0.0 {
                    let _ = model.set(humanoid, "Health", Value::Number(0.0));
                }
                if humanoid::state(model, humanoid) != HumanoidState::Dead {
                    humanoid::set_state(model, humanoid, HumanoidState::Dead);
                }
                continue;
            }

            let state = humanoid::state(model, humanoid);
            let dies = (health <= 0.0
                || state == HumanoidState::Dead
                || headless
                || (known.had_root && root.is_none()))
                // One that may not be dead lives on, whatever is left of it.
                && humanoid::state_enabled(model, humanoid, HumanoidState::Dead);
            if dies {
                health = 0.0;
            }
            if health != read {
                let _ = model.set(humanoid, "Health", Value::Number(health));
            }
            if health != known.health {
                known.health = health;
                model.fire_named(humanoid, "HealthChanged", &[Value::Number(health)]);
            }
            if !dies {
                continue;
            }

            known.dead = true;
            humanoid::set_state(model, humanoid, HumanoidState::Dead);
            humanoid::set_walk_direction(model, humanoid, [0.0; 3]);
            model.fire_named(humanoid, "Died", &[]);
            if let Some((character, root)) = root {
                // A copy hears of the joints breaking, and where the parts go, from
                // the server.
                let breaks = model.read(humanoid).flag("BreakJointsOnDeath", true);
                if self.follows {
                    continue;
                }
                if breaks {
                    break_joints(model, character, root);
                } else if limp::goes_limp(model, character, humanoid) {
                    let _ = limp::go_limp(model, character, root);
                } else {
                    topple(model, root);
                }
            }
        }
    }
}

/// How far each part of a character is tipped when its joints break, in degrees, so
/// that the rig is seen to come apart and not to drop as one.
const TIP_DEGREES: f32 = 20.0;

/// How fast a dead character that stays whole is tipped over backwards, in radians per
/// second: it is one body that nothing holds up any more, and it would balance where it
/// stood. It drops the length of its legs first, which collide with nothing, and at this
/// speed it is past balancing by the time its torso lands.
const TOPPLE_SPEED: f32 = 5.0;

fn topple(model: &mut DataModel, root: InstanceId) {
    let read = model.read(root);
    let Some(at) = read.cframe("CFrame") else {
        return;
    };
    // About the bottom of its torso, so its middle goes along.
    let spin = scale(at.right_vector(), TOPPLE_SPEED);
    let half = read.vector("Size").map_or(0.0, |size| size[1] / 2.0);
    let velocity = read.finite_vector(humanoid::ROOT_VELOCITY);
    let velocity = add(velocity.unwrap_or_default(), cross(spin, [0.0, half, 0.0]));
    for (name, value) in [
        ("AssemblyAngularVelocity", spin),
        (humanoid::ROOT_VELOCITY, velocity),
    ] {
        let _ = model.set_quietly(root, name, Value::Vector3(value));
    }
}

/// Takes a character apart: every joint under it is destroyed, and every part but the
/// root is tipped a little, each another way. The parts are then the world's own.
/// Those of its body collide with nothing, so they drop through the floor and are gone
/// once they pass `Workspace.FallenPartsDestroyHeight`, as a dead character's limbs do
/// in Studio.
fn break_joints(model: &mut DataModel, character: InstanceId, root: InstanceId) {
    let mut loose = 0;
    for id in model.descendants(character).unwrap_or_default() {
        if model.is_a(id, JOINT_CLASS).unwrap_or(false) {
            let _ = model.destroy(id);
        } else if id != root && model.is_a(id, PART_CLASS).unwrap_or(false) {
            if let Some(at) = model.read(id).cframe("CFrame") {
                let x = if loose % 2 == 0 {
                    TIP_DEGREES
                } else {
                    -TIP_DEGREES
                };
                let z = if loose % 4 < 2 {
                    TIP_DEGREES
                } else {
                    -TIP_DEGREES
                };
                let tipped = at.times(&CFrame::from_euler_xyz([x, 0.0, z]));
                let _ = model.set_quietly(id, "CFrame", Value::CFrame(tipped));
            }
            if model.name(id).is_ok_and(|name| TRUNK.contains(&&*name)) {
                let _ = model.set_quietly(id, "CanCollide", Value::Bool(false));
            }
            loose += 1;
        }
    }
}
