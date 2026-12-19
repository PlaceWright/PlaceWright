//! The health of every `Humanoid` under `Workspace`, and its death.
//!
//! Scripts change `Health` as a plain property. Once a step this module looks at each
//! `Humanoid`, holds its `Health` between zero and `MaxHealth`, tells the change
//! through `HealthChanged`, and kills it when the health is gone, when a script put it
//! in the `Dead` state, or when its character lost its root part. A character whose
//! root part has fallen below `Workspace.FallenPartsDestroyHeight` loses its parts
//! here, which is what kills it.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::humanoid::{self, HumanoidState, CLASS, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Signal, Value};

/// The class every part derives from.
const PART_CLASS: &str = "BasePart";

/// The class every joint that holds two parts together derives from.
const JOINT_CLASS: &str = "JointInstance";

/// What is remembered of one `Humanoid` between steps.
#[derive(Debug)]
struct Known {
    /// The `Health` last told through `HealthChanged`.
    health: f64,
    dead: bool,
    /// Whether its character has had a root part. One that then loses it dies.
    had_root: bool,
}

/// The health of every `Humanoid` under `Workspace`.
#[derive(Debug, Default)]
pub(crate) struct Health {
    known: BTreeMap<InstanceId, Known>,
    /// Set for a copy of a game server's tree: a character that fell off the world
    /// keeps its parts here, because losing them is the server's to decide.
    pub(crate) follows: bool,
}

fn number(model: &DataModel, id: InstanceId, name: &str) -> Option<f64> {
    match model.get(id, name) {
        Ok(Value::Number(n)) => Some(n),
        Ok(Value::Int(n)) => Some(n as f64),
        _ => None,
    }
}

fn fire(model: &mut DataModel, humanoid: InstanceId, signal: &str, args: &[Value]) {
    // Fails only for an instance that is gone, which has nobody listening.
    let _ = model.fire(humanoid, &Signal::named(signal), args);
}

/// The parts of a character: every part under what holds its `Humanoid`.
fn parts_of(model: &DataModel, character: InstanceId) -> Vec<InstanceId> {
    let all = model.descendants(character).unwrap_or_default();
    all.into_iter()
        .filter(|id| model.is_a(*id, PART_CLASS).unwrap_or(false))
        .collect()
}

/// The root part of a `Humanoid`: the part named `HumanoidRootPart` beside it, unless
/// the `Humanoid` sits in `Workspace` itself.
fn root_part(model: &DataModel, humanoid: InstanceId) -> Option<(InstanceId, InstanceId)> {
    let character = model.parent(humanoid).ok()??;
    if Some(character) == model.service("Workspace") {
        return None;
    }
    let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
    model
        .is_a(root, PART_CLASS)
        .unwrap_or(false)
        .then_some((character, root))
}

impl Health {
    /// Whether the `Humanoid` has died.
    pub(crate) fn is_dead(&self, humanoid: InstanceId) -> bool {
        self.known.get(&humanoid).is_some_and(|known| known.dead)
    }

    /// One step: see the module's description. The signals are queued; the caller
    /// flushes them as it does for any other change.
    pub(crate) fn step(&mut self, model: &mut DataModel) {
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
        let kill_height = number(model, workspace, "FallenPartsDestroyHeight");

        for humanoid in humanoids {
            let mut root = root_part(model, humanoid);

            // A character that fell off the world loses its parts, all at once: they
            // are one assembly.
            let fallen = (!self.follows).then_some(kill_height).flatten();
            if let (Some((character, part)), Some(kill_height)) = (root, fallen) {
                let anchored = model.get(part, "Anchored") == Ok(Value::Bool(true));
                let below = matches!(
                    model.get(part, "CFrame"),
                    Ok(Value::CFrame(at)) if f64::from(at.position[1]) < kill_height
                );
                if below && !anchored {
                    for part in parts_of(model, character) {
                        let _ = model.destroy(part);
                    }
                    root = None;
                }
            }

            let read = number(model, humanoid, "Health").unwrap_or(0.0);
            let max = number(model, humanoid, "MaxHealth").unwrap_or(0.0).max(0.0);
            let mut health = if read.is_nan() {
                0.0
            } else {
                read.clamp(0.0, max)
            };
            let known = self.known.entry(humanoid).or_insert(Known {
                health,
                dead: false,
                had_root: false,
            });
            known.had_root |= root.is_some();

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

            let dies = health <= 0.0
                || humanoid::state(model, humanoid) == HumanoidState::Dead
                || (known.had_root && root.is_none());
            if dies {
                health = 0.0;
            }
            if health != read {
                let _ = model.set(humanoid, "Health", Value::Number(health));
            }
            if health != known.health {
                known.health = health;
                fire(model, humanoid, "HealthChanged", &[Value::Number(health)]);
            }
            if !dies {
                continue;
            }

            known.dead = true;
            humanoid::set_state(model, humanoid, HumanoidState::Dead);
            humanoid::set_walk_direction(model, humanoid, [0.0; 3]);
            fire(model, humanoid, "Died", &[]);
            if let Some((character, root)) = root {
                // A copy hears of the joints breaking, and where the parts go, from
                // the server.
                let breaks = model.get(humanoid, "BreakJointsOnDeath") != Ok(Value::Bool(false));
                if breaks && !self.follows {
                    break_joints(model, character, root);
                }
            }
        }
    }
}

/// How far each part of a character is tipped when its joints break, in degrees, so
/// that the rig is seen to come apart and not to drop as one.
const TIP_DEGREES: f32 = 20.0;

/// Takes a character apart: every joint under it is destroyed, and every part but the
/// root is tipped a little, each another way. The parts are then the world's own.
/// Those of a rig collide with nothing, so they drop through the floor and are gone
/// once they pass `Workspace.FallenPartsDestroyHeight`, as a dead character's limbs
/// do in Studio.
fn break_joints(model: &mut DataModel, character: InstanceId, root: InstanceId) {
    let mut loose = 0;
    for id in model.descendants(character).unwrap_or_default() {
        if model.is_a(id, JOINT_CLASS).unwrap_or(false) {
            let _ = model.destroy(id);
        } else if id != root && model.is_a(id, PART_CLASS).unwrap_or(false) {
            if let Ok(Value::CFrame(at)) = model.get(id, "CFrame") {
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
            loose += 1;
        }
    }
}
