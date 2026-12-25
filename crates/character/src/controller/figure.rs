//! What of a character collides, and what it weighs.
//!
//! The capsule stands for the head, the torso and the root part, and collides while one
//! of them does. Whatever else of the character collides, such as what it holds, is a
//! solid of its own that the capsule carries. A `Humanoid` keeps the collisions of its
//! own body as documented: the head and the torso collide and the limbs do not.

use std::collections::BTreeSet;

use placewright_core::humanoid::{LIMBS, ROOT_PART_NAME, TRUNK};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, BoxDesc, LimbDesc, Physics, PhysicsWorld};

/// What stands for the body of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stand {
    /// The capsule, for its head and its trunk.
    Capsule,
    /// A box for the whole of it, limbs and all.
    Whole,
    /// Its own parts, as those of what it sits on.
    Parts,
}

/// What a character's body is to have besides its form.
pub(super) struct Figure {
    /// Whether the capsule collides.
    collides: bool,
    /// What the character weighs, all it carries included.
    pub(super) mass: f32,
    /// What else of it collides, and where it is.
    carried: Vec<(InstanceId, BoxDesc)>,
}

/// The parts of a body under a character, by the names they go by.
fn named<'a>(
    model: &'a DataModel,
    character: InstanceId,
    names: &'a [&'a str],
) -> impl Iterator<Item = InstanceId> + 'a {
    let children = model.children(character).unwrap_or_default();
    children.into_iter().filter(|id| {
        model
            .name(*id)
            .is_ok_and(|name| names.contains(&name.as_ref()))
            && model.is_a(*id, super::PART_CLASS).unwrap_or(false)
    })
}

/// Reads the figure of a character from the tree.
pub(super) fn figure_of<W: PhysicsWorld>(
    model: &DataModel,
    physics: &mut Physics<W>,
    character: InstanceId,
    root: InstanceId,
    stand: Stand,
) -> Figure {
    let mut parts = vec![root];
    let mut known = BTreeSet::from([root]);
    for id in model.descendants(character).unwrap_or_default() {
        if model.is_a(id, super::PART_CLASS).unwrap_or(false) && known.insert(id) {
            parts.push(id);
        }
    }
    // What is welded to it goes with it, whatever it is under.
    for (leader, part, _) in physics.hanging() {
        if known.contains(leader) && known.insert(*part) {
            parts.push(*part);
        }
    }
    let mut body: BTreeSet<InstanceId> = named(model, character, &TRUNK).collect();
    body.extend(named(model, character, &[ROOT_PART_NAME]));
    body.insert(root);
    let collides = |id: &InstanceId| model.read(*id).flag("CanCollide", true);
    let trunk = body.iter().any(collides);
    match stand {
        Stand::Capsule => {}
        Stand::Whole => body.extend(named(model, character, &LIMBS)),
        Stand::Parts => body.clear(),
    }
    let carried = parts
        .iter()
        .filter(|id| !body.contains(id) && collides(id))
        .filter_map(|id| Some((*id, *physics.solid_of(*id)?)))
        .collect();
    Figure {
        collides: trunk || stand == Stand::Whole,
        mass: physics.weight_of(model, &parts),
        carried,
    }
}

impl Figure {
    /// Gives a character's body, whose centre is at `centre`, all of this.
    pub(super) fn dress<W: PhysicsWorld>(&self, world: &mut W, root: InstanceId, centre: &CFrame) {
        let id = BodyId::Instance(root);
        world.set_collides(id, self.collides);
        world.set_mass(id, self.mass);
        world.set_limbs(id, &self.solids(centre, false));
    }

    /// What of it collides on its own, seen from `centre`.
    pub(super) fn solids(&self, centre: &CFrame, grips: bool) -> Vec<LimbDesc> {
        let back = centre.inverse();
        self.carried
            .iter()
            .map(|(part, solid)| LimbDesc {
                id: BodyId::Instance(*part),
                solid: BoxDesc {
                    cframe: CFrame::IDENTITY,
                    ..*solid
                },
                offset: back.times(&solid.cframe),
                grips,
            })
            .collect()
    }
}

/// Has the head and the torso of a character collide and its limbs not, as its
/// `Humanoid` does each step: a script that wants it otherwise says so each step, or
/// turns `EvaluateStateMachine` off.
pub(super) fn keep_collisions(model: &mut DataModel, humanoid: InstanceId, character: InstanceId) {
    if !model.read(humanoid).flag("EvaluateStateMachine", true) {
        return;
    }
    for (names, wanted) in [(&TRUNK[..], true), (&LIMBS[..], false)] {
        let parts: Vec<InstanceId> = named(model, character, names).collect();
        for part in parts {
            if model.read(part).flag("CanCollide", wanted) != wanted {
                // Fails only for a part already gone, which needs nothing more.
                let _ = model.set_quietly(part, "CanCollide", Value::Bool(wanted));
            }
        }
    }
}
