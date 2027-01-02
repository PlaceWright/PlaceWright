//! The physics interface over Rapier. No Rapier type leaves this module.

mod api;
mod body;
mod bounce;
mod convert;
mod figure;
mod force;
mod ground;
mod joint;
mod look;
mod surfaces;
mod triangles;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::workspace::DEFAULT_GRAVITY;
use rapier3d::math::{Matrix, Pose, Rotation, Vector};
use rapier3d::parry::query::ShapeCastOptions;
use rapier3d::prelude::{
    ActiveHooks, CoefficientCombineRule, Collider, ColliderBuilder, ColliderHandle,
    ContactModificationContext, GenericJoint, Group, ImpulseJointHandle, InteractionGroups,
    InteractionTestMode, JointAxesMask, JointLimits, JointMotor, LockedAxes, MassProperties,
    MotorModel, PairContacts, PairFilterContext, PhysicsHooks, QueryFilter, Ray, RigidBody,
    RigidBodyBuilder, RigidBodyHandle, RigidBodyType, SolverFlags,
};

pub(crate) use self::convert::{array, cframe, pose, vector};
use self::convert::{finite, valid};
use self::surfaces::{needs_weighing, with_surface, Weighted};
use crate::constraint::chains;
use crate::shape::{solid, Hulls, MIN_HALF_EXTENT};
use crate::solids::boxes::{Boxes, Way};
use crate::solids::query::{shares_space, sweep_onto, Swept};
use crate::world::{
    BodyId, BoxDesc, CapsuleDesc, Contact, Form, GroundHit, JointAxis, JointDesc, JointId,
    LimbDesc, MadePiece, MemberDesc, MeshDesc, Motion, PhysicsWorld, RayHit, Rider, Surface,
};

/// Studs in a metre, from the published size of a stud (0.28 m). The engine's
/// tolerances are stated in metres and scale by this.
const STUDS_PER_METRE: f32 = 1.0 / 0.28;

/// How fast every body's turning falls away, a second, whatever it touches. Studio's
/// record has it: a ball left spinning without friction loses this much, and a rolling
/// one the 2 parts in 7 of it that turning is of its motion. Nothing slows how a body
/// goes along.
const TURN_DRAG: f32 = 0.0513;

/// How hard a contact pushes bodies out of each other: the rate it answers at, and the
/// fastest it may move them. Stiffer than the engine's own, which lets a struck stack
/// sink into itself and spread the blow; these come nearest Studio's record.
const CONTACT_RATE: f32 = 45.0;
const CONTACT_PUSH_OUT: f32 = 30.0;

struct Entry {
    /// The body, shared by every part welded into it.
    body: RigidBodyHandle,
    /// Where the part is, seen from the body.
    offset: Pose,
    /// The steady push on the part, if there is one.
    push: Option<Push>,
    /// The collider of a part or a capsule; none for a body made of pieces, and for a
    /// part that does not collide.
    collider: Option<ColliderHandle>,
    /// What a body made of surfaces of triangles, such as terrain, is made of. Each piece
    /// is a fixed body of its own to the engine, which goes over all of a body's colliders
    /// whenever one is added; `body` has none then.
    pieces: BTreeMap<[i32; 3], Piece>,
    /// Its collision group.
    group: Option<u8>,
    /// What a part was made from, and how its collider is turned in it.
    made: Option<(MemberDesc, Pose)>,
}

/// One piece of a body made of surfaces of triangles.
struct Piece {
    body: RigidBodyHandle,
    colliders: Vec<ColliderHandle>,
}

/// A push held at every step: a force through a part's position, a turn about it, and
/// how fast the velocities fall away.
#[derive(Clone, Copy)]
struct Push {
    force: Vector,
    torque: Vector,
    drag: f32,
}

/// A joint asked for, and the engine's own if both bodies are there.
struct Joint {
    desc: JointDesc,
    made: Option<Made>,
}

struct Made {
    handle: ImpulseJointHandle,
    bodies: [RigidBodyHandle; 2],
}

/// A [`PhysicsWorld`] simulated by Rapier.
pub struct RapierWorld {
    world: rapier3d::pipeline::PhysicsWorld,
    bodies: BTreeMap<BodyId, Entry>,
    by_collider: BTreeMap<(u32, u32), BodyId>,
    /// The bodies that are not fixed, each with its linear and angular velocity as the step
    /// began. Fixed bodies are many times as many, and have none.
    before: BTreeMap<(u32, u32), [Vector; 2]>,
    joints: BTreeMap<JointId, Joint>,
    /// What a joint to the world itself is fixed to.
    ground: RigidBodyHandle,
    /// Pairs of parts that pass through each other, each both ways round.
    passing: BTreeSet<(BodyId, BodyId)>,
    /// The parts in those pairs.
    passers: BTreeSet<BodyId>,
    /// The parts with a steady push.
    pushed: BTreeSet<BodyId>,
    /// The force and torque about its centre of mass each body is given in the next
    /// step alone.
    forces: BTreeMap<(u32, u32), (RigidBodyHandle, Vector, Vector)>,
    /// The bodies the last step pushed.
    was_forced: Vec<RigidBodyHandle>,
    /// Whether bodies came or went since the joints were last looked over.
    bodies_changed: bool,
    /// The hulls of parts made from meshes.
    hulls: Rc<Hulls>,
    /// Which collision groups each collides with.
    groups: [u32; 32],
    /// How the surfaces of fixed bodies move.
    belts: BTreeMap<BodyId, [Vector; 2]>,
    /// Where each fixed body that is on its way is going.
    gliding: BTreeMap<BodyId, Pose>,
    /// The solids bodies carry besides their own.
    limbs: BTreeMap<BodyId, Vec<Limb>>,
    /// What each of those solids is carried by.
    carried: BTreeMap<BodyId, BodyId>,
    /// What each body bears that it has no collider for.
    borne: BTreeMap<(u32, u32), Borne>,
    /// The bodies that lost one of those parts since they were last weighed.
    lighter: Vec<RigidBodyHandle>,
    /// The bodies with riders.
    laden: Vec<RigidBodyHandle>,
    /// The parts whose riders are solid.
    ridden: BTreeSet<BodyId>,
    /// The colliders that are ground, by where the engine keeps each: a ray that seeks
    /// ground goes past all else, and parts are many times as many.
    grounds: Boxes,
    /// The bodies the ground lifts in this step.
    sunk: BTreeSet<(u32, u32)>,
}

/// What a body bears that it has no collider for.
#[derive(Default)]
struct Borne {
    /// The parts of it that do not collide, each with its mass as seen from the part.
    parts: BTreeMap<BodyId, MassProperties>,
    /// Its riders.
    riders: MassProperties,
}

/// A solid a body carries: what it was made from, and its collider.
struct Limb {
    desc: LimbDesc,
    collider: ColliderHandle,
}

impl Default for RapierWorld {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for RapierWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RapierWorld")
            .field("bodies", &self.bodies.len())
            .finish_non_exhaustive()
    }
}

impl RapierWorld {
    /// An empty world with the default gravity.
    pub fn new() -> Self {
        let mut world = rapier3d::pipeline::PhysicsWorld::new();
        world.integration_parameters.length_unit = STUDS_PER_METRE;
        // Long chains of joints settle on their forces over several steps.
        world.integration_parameters.warmstart_joints = true;
        let settings = &mut world.integration_parameters;
        settings.contact_softness.natural_frequency = CONTACT_RATE;
        settings.normalized_max_corrective_velocity = CONTACT_PUSH_OUT;
        // Contacts found afresh each step come nearer Studio's record than kept ones.
        settings.contact_recycling = false;
        world.gravity = Vector::new(0.0, -DEFAULT_GRAVITY, 0.0);
        let ground = world.insert_body(RigidBodyBuilder::fixed());
        RapierWorld {
            world,
            bodies: BTreeMap::new(),
            by_collider: BTreeMap::new(),
            before: BTreeMap::new(),
            joints: BTreeMap::new(),
            ground,
            passing: BTreeSet::new(),
            passers: BTreeSet::new(),
            pushed: BTreeSet::new(),
            forces: BTreeMap::new(),
            was_forced: Vec::new(),
            bodies_changed: false,
            hulls: Rc::default(),
            groups: [u32::MAX; 32],
            belts: BTreeMap::new(),
            gliding: BTreeMap::new(),
            limbs: BTreeMap::new(),
            carried: BTreeMap::new(),
            borne: BTreeMap::new(),
            lighter: Vec::new(),
            laden: Vec::new(),
            ridden: BTreeSet::new(),
            sunk: BTreeSet::new(),
            grounds: Boxes::default(),
        }
    }

    fn insert(&mut self, id: BodyId, body: RigidBodyBuilder, collider: Collider) {
        let (body, collider) = self.world.insert(body, collider);
        if self
            .world
            .bodies
            .get(body)
            .is_some_and(|body| !body.is_fixed())
        {
            self.before.insert(body.into_raw_parts(), [Vector::ZERO; 2]);
        }
        self.enter(id, body, Pose::IDENTITY, Some(collider));
    }

    /// Notes a part's place in a body.
    fn enter(
        &mut self,
        id: BodyId,
        body: RigidBodyHandle,
        offset: Pose,
        collider: Option<ColliderHandle>,
    ) {
        if let Some(collider) = collider {
            self.by_collider.insert(collider.into_raw_parts(), id);
            self.hook_passing(id, collider);
        }
        self.bodies_changed = true;
        self.bodies.insert(
            id,
            Entry {
                body,
                offset,
                push: None,
                collider,
                pieces: BTreeMap::new(),
                group: None,
                made: None,
            },
        );
    }

    /// Has the engine ask about each contact of a part that passes through another.
    fn hook_passing(&mut self, id: BodyId, collider: ColliderHandle) {
        let passes = self.passers.contains(&id);
        if let Some(collider) = self.world.colliders.get_mut(collider) {
            let hooks = collider.active_hooks();
            let mut wanted = hooks;
            wanted.set(ActiveHooks::FILTER_CONTACT_PAIRS, passes);
            if wanted != hooks {
                collider.set_active_hooks(wanted);
            }
        }
    }

    /// The entry of a part, or of what carries a solid that has none of its own.
    fn entry_of(&self, id: BodyId) -> Option<&Entry> {
        let own = self.bodies.get(&id);
        own.or_else(|| self.bodies.get(self.carried.get(&id)?))
    }

    fn body_of(&self, id: BodyId) -> Option<&RigidBody> {
        self.world.bodies.get(self.entry_of(id)?.body)
    }

    fn body_of_mut(&mut self, id: BodyId) -> Option<&mut RigidBody> {
        self.world.bodies.get_mut(self.bodies.get(&id)?.body)
    }

    fn id_of(&self, collider: ColliderHandle) -> Option<BodyId> {
        self.by_collider.get(&collider.into_raw_parts()).copied()
    }

    /// A collision group as the engine has it: what it is, and what it meets.
    fn interaction(&self, group: Option<u8>) -> InteractionGroups {
        let (is, meets) = match group {
            Some(number) => (1 << (number & 31), self.groups[usize::from(number & 31)]),
            None => (u32::MAX, u32::MAX),
        };
        InteractionGroups::new(
            Group::from_bits_retain(is),
            Group::from_bits_retain(meets),
            InteractionTestMode::And,
        )
    }

    /// Every collider of a body.
    fn colliders_of(&self, id: BodyId) -> Vec<ColliderHandle> {
        let entry = self.bodies.get(&id);
        entry.map_or_else(Vec::new, |entry| {
            let pieces = entry.pieces.values().flat_map(|piece| &piece.colliders);
            entry.collider.iter().chain(pieces).copied().collect()
        })
    }

    /// Wakes every body that touches a part.
    fn wake_touching(&mut self, id: BodyId) {
        for handle in self.colliders_of(id) {
            let touching: Vec<RigidBodyHandle> = self
                .world
                .contact_pairs_with(handle)
                .flat_map(|pair| [pair.collider1, pair.collider2])
                .filter_map(|collider| self.world.colliders.get(collider)?.parent())
                .collect();
            for body in touching {
                self.world.wake_up(body, true);
            }
        }
    }

    /// Gives a body's colliders its collision group.
    fn regroup(&mut self, id: BodyId) {
        let group = self.bodies.get(&id).and_then(|entry| entry.group);
        let groups = self.interaction(group);
        for handle in self.colliders_of(id) {
            if let Some(collider) = self.world.colliders.get_mut(handle) {
                if collider.collision_groups() != groups {
                    collider.set_collision_groups(groups);
                }
            }
        }
    }
}
