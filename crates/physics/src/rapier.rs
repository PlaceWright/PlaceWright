//! The physics interface over Rapier. No Rapier type leaves this module.

mod body;
mod bounce;
mod convert;
mod force;
mod joint;
mod look;
mod surfaces;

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
    RigidBodyBuilder, RigidBodyHandle, SolverFlags,
};

pub(crate) use self::convert::{array, cframe, pose, vector};
use self::convert::{finite, valid};
use self::surfaces::{needs_weighing, with_surface, Weighted};
use crate::constraint::chains;
use crate::shape::{solid, Hulls, MIN_HALF_EXTENT};
use crate::solids::query::{shares_space, sweep_onto, Swept};
use crate::world::{
    BodyId, BoxDesc, CapsuleDesc, Contact, Form, GroundHit, JointAxis, JointDesc, JointId,
    MemberDesc, MeshDesc, Motion, PhysicsWorld, RayHit, Surface,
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
    /// The collider of a body of one shape; none for one made of pieces.
    collider: Option<ColliderHandle>,
    /// The colliders of a body made of surfaces of triangles, such as terrain, by
    /// piece.
    pieces: BTreeMap<[i32; 3], Vec<ColliderHandle>>,
    /// Its collision group.
    group: Option<u8>,
    /// What a part was made from, and how its collider is turned in it.
    made: Option<(MemberDesc, Pose)>,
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
    /// Each body's linear and angular velocity as the step began, by the index of
    /// its handle. Kept between steps only to save making it again.
    before: Vec<[Vector; 2]>,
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
            before: Vec::new(),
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
        }
    }

    fn insert(&mut self, id: BodyId, body: RigidBodyBuilder, collider: Collider) {
        let (body, collider) = self.world.insert(body, collider);
        self.enter(id, body, Pose::IDENTITY, collider);
    }

    /// Notes a part's place in a body.
    fn enter(&mut self, id: BodyId, body: RigidBodyHandle, offset: Pose, collider: ColliderHandle) {
        self.by_collider.insert(collider.into_raw_parts(), id);
        self.bodies_changed = true;
        self.hook_passing(id, collider);
        self.bodies.insert(
            id,
            Entry {
                body,
                offset,
                push: None,
                collider: Some(collider),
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

    fn body_of(&self, id: BodyId) -> Option<&RigidBody> {
        self.world.bodies.get(self.bodies.get(&id)?.body)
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
            let pieces = entry.pieces.values().flatten().copied();
            entry.collider.into_iter().chain(pieces).collect()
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

impl PhysicsWorld for RapierWorld {
    fn set_gravity(&mut self, gravity: f32) {
        if !gravity.is_finite() || self.gravity() == gravity {
            return;
        }
        self.world.gravity = Vector::new(0.0, -gravity, 0.0);
        // A body at rest would not notice the change.
        self.world.wake_up_all(false);
    }

    fn gravity(&self) -> f32 {
        -self.world.gravity.y
    }

    fn set_box(&mut self, id: BodyId, desc: &BoxDesc) {
        self.set_assembly(&[MemberDesc {
            id,
            desc: *desc,
            massless: false,
        }]);
    }

    fn set_assembly(&mut self, members: &[MemberDesc]) {
        self.set_assembly(members);
    }

    fn set_joint(&mut self, id: JointId, desc: &JointDesc, wake: bool) {
        self.set_joint(id, desc, wake);
    }

    fn remove_joint(&mut self, id: JointId) -> bool {
        self.remove_joint(id)
    }

    fn set_passing(&mut self, pairs: BTreeSet<(BodyId, BodyId)>) {
        self.set_passing(pairs);
    }

    fn share_hulls(&mut self, hulls: Rc<Hulls>) {
        self.hulls = hulls;
    }

    fn set_groups(&mut self, masks: [u32; 32]) {
        if self.groups == masks {
            return;
        }
        self.groups = masks;
        let grouped = self
            .bodies
            .iter()
            .filter(|(_, entry)| entry.group.is_some());
        let grouped: Vec<BodyId> = grouped.map(|(id, _)| *id).collect();
        for id in grouped {
            self.regroup(id);
            self.wake(id);
        }
    }

    fn set_group(&mut self, id: BodyId, group: Option<u8>) {
        let Some(entry) = self.bodies.get_mut(&id) else {
            return;
        };
        if entry.group != group {
            entry.group = group;
            self.regroup(id);
            self.wake(id);
        }
    }

    fn set_belt(&mut self, id: BodyId, linear: [f32; 3], angular: [f32; 3]) {
        let belt = [vector(linear), vector(angular)];
        let moves = finite(linear) && finite(angular) && belt != [Vector::ZERO; 2];
        let before = if moves && self.bodies.contains_key(&id) {
            self.belts.insert(id, belt)
        } else {
            self.belts.remove(&id)
        };
        if before == moves.then_some(belt) {
            return;
        }
        // What rests on it is to notice.
        self.wake_touching(id);
        for handle in self.colliders_of(id) {
            if let Some(collider) = self.world.colliders.get_mut(handle) {
                let mut hooks = collider.active_hooks();
                hooks.set(
                    ActiveHooks::MODIFY_SOLVER_CONTACTS,
                    moves || needs_weighing(collider),
                );
                collider.set_active_hooks(hooks);
            }
        }
    }

    fn contacts(&self, wanted: &dyn Fn(BodyId) -> bool) -> Vec<Contact> {
        self.contacts(wanted)
    }

    fn add_force(
        &mut self,
        id: BodyId,
        force: [f32; 3],
        point: [f32; 3],
        torque: [f32; 3],
    ) -> bool {
        self.add_force(id, force, point, torque)
    }

    fn center_of_mass(&self, id: BodyId) -> Option<[f32; 3]> {
        Some(array(self.body_of(id)?.center_of_mass()))
    }

    fn turned_by(&self, id: BodyId, axis: [f32; 3]) -> [f32; 3] {
        self.body_of(id)
            .filter(|body| body.is_dynamic())
            .map_or([0.0; 3], |body| {
                array(body.mass_properties().effective_world_inv_inertia * vector(axis))
            })
    }

    fn set_capsule(&mut self, id: BodyId, desc: &CapsuleDesc) {
        self.set_capsule(id, desc);
    }

    fn set_meshes(&mut self, id: BodyId, meshes: Vec<MeshDesc>) {
        self.remove(id);
        self.set_piece(id, [0; 3], meshes);
    }

    fn set_piece(&mut self, id: BodyId, piece: [i32; 3], meshes: Vec<MeshDesc>) {
        self.set_piece(id, piece, meshes);
    }

    fn remove(&mut self, id: BodyId) -> bool {
        self.remove(id)
    }

    fn contains(&self, id: BodyId) -> bool {
        self.bodies.contains_key(&id)
    }

    fn len(&self) -> usize {
        self.bodies.len()
    }

    fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.world.integration_parameters.dt = dt;
        // A body made anew has lost its joints.
        if std::mem::take(&mut self.bodies_changed) {
            self.renew_lost();
        }
        self.apply_forces();
        self.before.clear();
        for (handle, body) in self.world.bodies.iter() {
            let index = handle.into_raw_parts().0 as usize;
            if self.before.len() <= index {
                self.before.resize(index + 1, [Vector::ZERO; 2]);
            }
            self.before[index] = [body.linvel(), body.angvel()];
        }
        let hooks = Weighted {
            by_collider: &self.by_collider,
            passing: &self.passing,
            belts: &self.belts,
        };
        self.world.step_with_events(&hooks, &());
        self.settle_joints();
        self.bounce();
    }

    fn transform(&self, id: BodyId) -> Option<CFrame> {
        let entry = self.bodies.get(&id)?;
        let body = self.world.bodies.get(entry.body)?;
        Some(cframe(&(body.position() * entry.offset)))
    }

    fn set_transform(&mut self, id: BodyId, cframe: CFrame) -> bool {
        if !valid(&cframe) {
            return false;
        }
        let Some(offset) = self.bodies.get(&id).map(|entry| entry.offset) else {
            return false;
        };
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        let place = pose(&cframe) * offset.inverse();
        if body.is_kinematic() {
            // Moved over the step, so what it meets is pushed as by a moving body.
            body.set_next_kinematic_position(place);
        } else {
            body.set_position(place, true);
        }
        true
    }

    fn linear_velocity(&self, id: BodyId) -> Option<[f32; 3]> {
        let body = self.body_of(id)?;
        Some(array(body.linvel()))
    }

    fn set_linear_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool {
        if !finite(velocity) {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        body.set_linvel(vector(velocity), true);
        true
    }

    fn angular_velocity(&self, id: BodyId) -> Option<[f32; 3]> {
        let body = self.body_of(id)?;
        Some(array(body.angvel()))
    }

    fn set_angular_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool {
        if !finite(velocity) {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() || body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
            return false;
        }
        body.set_angvel(vector(velocity), true);
        true
    }

    fn motion(&self, id: BodyId) -> Option<Motion> {
        let body = self.body_of(id)?;
        Some(if body.is_dynamic() {
            Motion::Dynamic
        } else {
            Motion::Fixed
        })
    }

    fn mass(&self, id: BodyId) -> Option<f32> {
        let body = self.body_of(id)?;
        body.is_dynamic().then(|| body.mass())
    }

    fn set_gravity_scale(&mut self, id: BodyId, scale: f32) -> bool {
        if !scale.is_finite() {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        if body.gravity_scale() != scale {
            body.set_gravity_scale(scale, true);
        }
        true
    }

    fn set_push(&mut self, id: BodyId, force: [f32; 3], torque: [f32; 3], drag: f32) -> bool {
        self.set_push(id, force, torque, drag)
    }

    fn wake(&mut self, id: BodyId) {
        if let Some(body) = self.body_of_mut(id) {
            body.wake_up(true);
        }
    }

    fn is_asleep(&self, id: BodyId) -> bool {
        self.bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get(entry.body))
            .is_some_and(|body| body.is_sleeping())
    }

    fn cast_ray(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        ignore: Option<BodyId>,
    ) -> Option<RayHit> {
        self.cast_ray(origin, direction, max_distance, ignore)
    }

    fn cast_ray_where(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: &dyn Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        self.cast_ray_where(origin, direction, max_distance, skip)
    }

    fn ground(&self, id: BodyId, max_distance: f32) -> Option<GroundHit> {
        self.ground(id, max_distance)
    }

    fn sweep(
        &self,
        id: BodyId,
        offset: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: &dyn Fn(BodyId) -> bool,
    ) -> Option<GroundHit> {
        self.sweep(id, offset, direction, max_distance, skip)
    }

    fn is_near(&self, id: BodyId, form: &Form, within: f32) -> bool {
        self.is_near(id, form, within)
    }

    fn meets(
        &self,
        id: BodyId,
        form: &Form,
        direction: [f32; 3],
        reach: f32,
        margin: f32,
    ) -> Option<RayHit> {
        self.meets(id, form, direction, reach, margin)
    }
}
