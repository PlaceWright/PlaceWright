//! The physics interface over Rapier. No Rapier type leaves this module.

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

/// How far above itself, in studs, a body's downward sweep starts.
const GROUND_LIFT: f32 = 0.1;

/// The upward part of a normal below which a body the ground sweep touches at once
/// is beside the swept body rather than under it.
const SIDE_NORMAL: f32 = 0.3;

/// The most bodies the ground sweep looks past.
const MOST_BESIDE: usize = 8;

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

    /// The engine's own joint for a description, if its bodies are there, are two, and
    /// one of them moves.
    fn joined(&self, desc: &JointDesc) -> Option<([RigidBodyHandle; 2], GenericJoint)> {
        let second = self.bodies.get(&desc.second)?;
        let (first, offset) = match desc.first {
            Some(first) => {
                let first = self.bodies.get(&first)?;
                (first.body, first.offset)
            }
            None => (self.ground, Pose::IDENTITY),
        };
        let moves = |handle: RigidBodyHandle| {
            self.world
                .bodies
                .get(handle)
                .is_some_and(|body| body.is_dynamic())
        };
        if first == second.body || !(moves(first) || moves(second.body)) {
            return None;
        }
        if !valid(&desc.first_frame) || !valid(&desc.second_frame) {
            return None;
        }
        let mut joint = GenericJoint {
            local_frame1: offset * pose(&desc.first_frame),
            local_frame2: second.offset * pose(&desc.second_frame),
            ..GenericJoint::default()
        };
        for (at, axis) in desc.linear.iter().chain(&desc.angular).enumerate() {
            let bit = JointAxesMask::from_bits_truncate(1 << at);
            let limit = |joint: &mut GenericJoint, min: f32, max: f32| {
                joint.limit_axes |= bit;
                joint.limits[at] = JointLimits::from([min.max(-f32::MAX), max.min(f32::MAX)]);
            };
            match *axis {
                JointAxis::Free => {}
                JointAxis::Locked => joint.locked_axes |= bit,
                JointAxis::Limited { min, max } => limit(&mut joint, min, max),
                JointAxis::Driven {
                    velocity,
                    max_force,
                    limits,
                } => {
                    joint.motor_axes |= bit;
                    joint.motors[at] = JointMotor {
                        target_vel: velocity,
                        damping: DRIVEN_DAMPING,
                        max_force: max_force.clamp(0.0, f32::MAX),
                        model: MotorModel::ForceBased,
                        ..JointMotor::default()
                    };
                    if let Some([min, max]) = limits {
                        limit(&mut joint, min, max);
                    }
                }
                JointAxis::Sprung {
                    frequency,
                    ratio,
                    max_force,
                } => {
                    joint.motor_axes |= bit;
                    joint.motors[at] = JointMotor {
                        stiffness: frequency * frequency,
                        damping: 2.0 * ratio * frequency,
                        max_force: max_force.clamp(0.0, f32::MAX),
                        model: MotorModel::AccelerationBased,
                        ..JointMotor::default()
                    };
                }
            }
        }
        if (joint.locked_axes | joint.motor_axes).is_empty()
            && joint.limit_axes == JointAxesMask::LIN_X
        {
            joint.limits[0].max += chains::BEYOND;
        }
        Some(([first, second.body], joint))
    }

    /// Makes, changes or drops the engine's joint to match what was asked for.
    fn renew(&mut self, id: JointId, wake: bool) {
        let Some(asked) = self.joints.get(&id) else {
            return;
        };
        let wanted = self.joined(&asked.desc);
        let made = asked.made.as_ref().map(|made| (made.handle, made.bodies));
        let joints = &mut self.world.impulse_joints;
        let made = match (wanted, made) {
            (Some((bodies, mut joint)), Some((handle, old))) if bodies == old => {
                if let Some(held) = joints.get_mut(handle, wake) {
                    // What each axis pushed with last is where the next step starts from.
                    for at in 0..joint.motors.len() {
                        joint.motors[at].impulse = held.data.motors[at].impulse;
                        joint.limits[at].impulse = held.data.limits[at].impulse;
                    }
                    held.data = joint;
                    return;
                }
                Some((bodies, joint))
            }
            (wanted, Some((handle, _))) => {
                joints.remove(handle, true);
                wanted
            }
            (wanted, None) => wanted,
        };
        let made = made.map(|(bodies, joint)| Made {
            handle: self.world.insert_impulse_joint(bodies[0], bodies[1], joint),
            bodies,
        });
        if let Some(asked) = self.joints.get_mut(&id) {
            asked.made = made;
        }
    }

    /// Gives every body the pushes held on its parts and the forces of the next step.
    fn apply_forces(&mut self) {
        for handle in std::mem::take(&mut self.was_forced) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                body.reset_forces(false);
                body.reset_torques(false);
                body.set_linear_damping(0.0);
                body.set_angular_damping(0.0);
            }
        }
        let mut drags: BTreeMap<(u32, u32), f32> = BTreeMap::new();
        for id in &self.pushed {
            let Some(entry) = self.bodies.get(id) else {
                continue;
            };
            let (Some(push), Some(body)) = (entry.push, self.world.bodies.get(entry.body)) else {
                continue;
            };
            // The engine pushes through the centre of mass: the turn a force through
            // the part gives about it is added.
            let at = body.position() * entry.offset.translation;
            let torque = push.torque + (at - body.center_of_mass()).cross(push.force);
            let key = entry.body.into_raw_parts();
            let sum = self
                .forces
                .entry(key)
                .or_insert((entry.body, Vector::ZERO, Vector::ZERO));
            sum.1 += push.force;
            sum.2 += torque;
            // Each part slows its share of the body.
            let own = entry
                .collider
                .and_then(|collider| self.world.colliders.get(collider))
                .map_or(0.0, |collider| collider.mass());
            *drags.entry(key).or_insert(0.0) += push.drag * own / body.mass().max(f32::EPSILON);
        }
        for (key, (handle, force, torque)) in std::mem::take(&mut self.forces) {
            let Some(body) = self.world.bodies.get_mut(handle) else {
                continue;
            };
            body.add_force(force, false);
            if !body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
                body.add_torque(torque, false);
            }
            // The engine takes damping out each step without overshooting, however
            // large.
            if let Some(drag) = drags.get(&key) {
                body.set_linear_damping(*drag);
                body.set_angular_damping(*drag);
            }
            self.was_forced.push(handle);
        }
        let dt = self.world.integration_parameters.dt;
        for (handle, force, torque) in chains::pulls(
            &self.world.bodies,
            self.held_joints(),
            self.world.gravity,
            dt,
        ) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                body.add_force(force, false);
                if !body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
                    body.add_torque(torque, false);
                }
                self.was_forced.push(handle);
            }
        }
    }

    /// Every joint the engine has, with its bodies.
    fn held_joints(&self) -> impl Iterator<Item = ([RigidBodyHandle; 2], &GenericJoint)> {
        self.joints.values().filter_map(|joint| {
            let made = joint.made.as_ref()?;
            let held = self.world.impulse_joints.get(made.handle)?;
            Some((made.bodies, &held.data))
        })
    }

    /// Takes out of the bodies' motion what would part the ends of their joints.
    fn settle_joints(&mut self) {
        for (handle, push, turn) in chains::mend(&self.world.bodies, self.held_joints()) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                let mass = body.mass_properties();
                let shift = push * mass.local_mprops.inv_mass;
                let turn = mass.effective_world_inv_inertia * turn;
                let centre = body.center_of_mass();
                let mut at = *body.position();
                let rotation = Rotation::from_scaled_axis(turn);
                at.translation = centre + shift + rotation * (at.translation - centre);
                at.rotation = (rotation * at.rotation).normalize();
                body.set_position(at, false);
            }
        }
        for (handle, push, turn) in chains::settle(&self.world.bodies, self.held_joints()) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                body.apply_impulse(push, false);
                if !body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
                    body.apply_torque_impulse(turn, false);
                }
            }
        }
    }

    fn id_of(&self, collider: ColliderHandle) -> Option<BodyId> {
        self.by_collider.get(&collider.into_raw_parts()).copied()
    }

    /// The filter every query uses: only bodies that collide, less the one ignored and
    /// those its collision group passes through.
    fn filter(&self, ignore: Option<BodyId>) -> QueryFilter<'_> {
        let filter = QueryFilter::default().exclude_sensors();
        match ignore.and_then(|id| self.bodies.get(&id)) {
            Some(entry) => filter
                .exclude_rigid_body(entry.body)
                .groups(self.interaction(entry.group)),
            None => filter,
        }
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

    /// Moves a body whose parts are the ones asked for and differ in where they are
    /// alone, in place of making it again. False if they differ in more.
    fn move_assembly(&mut self, members: &[MemberDesc]) -> bool {
        let handle = members.first().and_then(|first| self.bodies.get(&first.id));
        let Some(handle) = handle.map(|first| first.body) else {
            return false;
        };
        let same = |(at, member): (usize, &MemberDesc)| {
            let Some(entry) = self.bodies.get(&member.id) else {
                return false;
            };
            let Some((mut made, _)) = entry.made else {
                return false;
            };
            made.desc.cframe = member.desc.cframe;
            entry.body == handle
                && made == *member
                && valid(&member.desc.cframe)
                && (at > 0 || entry.offset == Pose::IDENTITY)
        };
        let whole = self.world.bodies.get(handle);
        if !whole.is_some_and(|body| body.colliders().len() == members.len())
            || !members.iter().enumerate().all(same)
        {
            return false;
        }
        for member in members {
            self.wake_touching(member.id);
        }
        let origin = pose(&members[0].desc.cframe);
        let mut reshaped = false;
        for member in &members[1..] {
            let offset = origin.inverse() * pose(&member.desc.cframe);
            let Some(entry) = self.bodies.get_mut(&member.id) else {
                continue;
            };
            entry.offset = offset;
            let turned = entry.made.map_or(Pose::IDENTITY, |(_, turned)| turned);
            let collider = entry.collider;
            if let Some(collider) = collider.and_then(|id| self.world.colliders.get_mut(id)) {
                collider.set_position_wrt_parent(offset * turned);
                reshaped = true;
            }
        }
        let RapierWorld { world, .. } = self;
        if let Some(body) = world.bodies.get_mut(handle) {
            body.set_position(origin, true);
            if reshaped {
                body.recompute_mass_properties_from_colliders(&world.colliders);
            }
        }
        // A joint is held to frames on the body itself.
        if reshaped {
            let of_it = |id: BodyId| members.iter().any(|member| member.id == id);
            let joints = self.joints.iter();
            let held: Vec<JointId> = joints
                .filter(|(_, joint)| {
                    of_it(joint.desc.second) || joint.desc.first.is_some_and(of_it)
                })
                .map(|(id, _)| *id)
                .collect();
            for id in held {
                self.renew(id, false);
            }
        }
        true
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

/// The damping of a motor that is to reach its speed at once, if its force allows.
const DRIVEN_DAMPING: f32 = 1.0e12;

/// The speed, in studs a second, two surfaces must close at to bounce apart. Below
/// it they have met to rest.
const BOUNCE_SPEED: f32 = 20.0;

/// How much further apart than the nearest, in studs, a point of a contact may have
/// been and still count as part of what struck.
const STRUCK_TOGETHER: f32 = 0.05;

/// One pair of surfaces that struck in the step and are to leave each other.
struct Bounce {
    bodies: [Option<RigidBodyHandle>; 2],
    /// The middle of what struck.
    point: Vector,
    /// From the first body to the second.
    normal: Vector,
    /// The speed the two are to part at.
    parting: f32,
    /// Whether the lighter body's centre of mass is over what struck: it landed flat.
    flat: bool,
    /// The pair's friction.
    friction: f32,
}

impl RapierWorld {
    /// Bounces apart the surfaces that struck in the step just made: each pair parts
    /// at its elasticity times the speed it closed at, by one push through the
    /// middle of what struck. The engine's own bounce pushes at each point of a
    /// contact in turn, once, which leaves a block that landed flat turning.
    fn bounce(&mut self) {
        let mut bounces = Vec::new();
        for pair in self.world.contact_pairs() {
            let PairContacts::Rigid(contacts) = &pair.contacts else {
                continue;
            };
            let (Some(one), Some(two)) = (
                self.world.colliders.get(pair.collider1),
                self.world.colliders.get(pair.collider2),
            ) else {
                continue;
            };
            let elasticity = elasticity(one, two);
            if elasticity <= 0.0 {
                continue;
            }
            for manifold in &contacts.manifolds {
                if !manifold.points.iter().any(|point| point.data.impulse > 0.0) {
                    continue;
                }
                let nearest = manifold
                    .points
                    .iter()
                    .map(|point| point.dist)
                    .fold(f32::INFINITY, f32::min);
                let place = match manifold.subshape_pos1() {
                    Some(sub) => *one.position() * *sub,
                    None => *one.position(),
                };
                let struck: Vec<Vector> = manifold
                    .points
                    .iter()
                    .filter(|point| point.dist <= nearest + STRUCK_TOGETHER)
                    .map(|point| place * point.local_p1)
                    .collect();
                let bodies = [manifold.data.rigid_body1, manifold.data.rigid_body2];
                let normal = manifold.data.normal;
                let (point, flat) = nearest_within(&struck, self.lighter(bodies), normal);
                let closing = (self.was_moving(bodies[1], point)
                    - self.was_moving(bodies[0], point))
                .dot(normal);
                if closing < -BOUNCE_SPEED {
                    bounces.push(Bounce {
                        bodies,
                        point,
                        normal,
                        parting: -closing * elasticity,
                        flat,
                        friction: friction(one, two),
                    });
                }
            }
        }
        for bounce in bounces {
            if bounce.flat {
                self.as_before(&bounce);
            }
            let parting = self.parting(&bounce);
            if parting >= bounce.parting {
                continue;
            }
            // What one unit of push does tells how much push is needed.
            self.push(&bounce, 1.0);
            let gained = self.parting(&bounce) - parting;
            let pushed = if gained > f32::EPSILON {
                (bounce.parting - parting) / gained
            } else {
                0.0
            };
            self.push(&bounce, pushed - 1.0);
            if bounce.flat {
                self.rub(&bounce, pushed);
            }
        }
    }

    /// Slows a flat landing's slide across the surface by what friction takes in a
    /// blow of that push, through the centres of mass, so that it turns nothing.
    fn rub(&mut self, bounce: &Bounce, pushed: f32) {
        let moving = |world: &RapierWorld, body: Option<RigidBodyHandle>| {
            body.and_then(|handle| world.world.bodies.get(handle))
                .filter(|body| body.is_dynamic())
                .map(|body| (body.linvel(), 1.0 / body.mass()))
        };
        let (one, two) = (
            moving(self, bounce.bodies[0]),
            moving(self, bounce.bodies[1]),
        );
        let apart = two.map_or(Vector::ZERO, |(velocity, _)| velocity)
            - one.map_or(Vector::ZERO, |(velocity, _)| velocity);
        let across = apart - bounce.normal * apart.dot(bounce.normal);
        let speed = across.length();
        let yielding =
            one.map_or(0.0, |(_, inverse)| inverse) + two.map_or(0.0, |(_, inverse)| inverse);
        if speed <= f32::EPSILON || yielding <= 0.0 {
            return;
        }
        let impulse = across / speed * (bounce.friction * pushed).min(speed / yielding);
        for (body, sign) in [(bounce.bodies[0], 1.0), (bounce.bodies[1], -1.0)] {
            if let Some(body) = body.and_then(|handle| self.world.bodies.get_mut(handle)) {
                if body.is_dynamic() {
                    body.apply_impulse(impulse * sign, true);
                }
            }
        }
    }

    /// The centre of mass of the lighter of two bodies that can be pushed.
    fn lighter(&self, bodies: [Option<RigidBodyHandle>; 2]) -> Option<Vector> {
        bodies
            .into_iter()
            .filter_map(|handle| self.world.bodies.get(handle?))
            .filter(|body| body.is_dynamic())
            .min_by(|a, b| a.mass().total_cmp(&b.mass()))
            .map(|body| body.center_of_mass())
    }

    /// The velocity, as the step began, of a body's point that is now at `point`.
    fn was_moving(&self, body: Option<RigidBodyHandle>, point: Vector) -> Vector {
        let Some((handle, body)) = body.and_then(|h| Some((h, self.world.bodies.get(h)?))) else {
            return Vector::ZERO;
        };
        match self.before.get(handle.into_raw_parts().0 as usize) {
            Some([linear, angular]) => *linear + angular.cross(point - body.center_of_mass()),
            None => Vector::ZERO,
        }
    }

    /// Gives a bounce's bodies the velocities they had as the step began. The engine
    /// stops a body that lands flat by pushing at the points of the contact in turn,
    /// which leaves it turning, a cylinder dropped on its end fast enough to fall
    /// over; the bounce is made from how the bodies met instead.
    fn as_before(&mut self, bounce: &Bounce) {
        for handle in bounce.bodies.into_iter().flatten() {
            let Some(&[linear, angular]) = self.before.get(handle.into_raw_parts().0 as usize)
            else {
                continue;
            };
            if let Some(body) = self.world.bodies.get_mut(handle) {
                if body.is_dynamic() {
                    body.set_linvel(linear, true);
                    body.set_angvel(angular, true);
                }
            }
        }
    }

    /// The speed a bounce's two surfaces are parting at.
    fn parting(&self, bounce: &Bounce) -> f32 {
        let at = |body: Option<RigidBodyHandle>| {
            body.and_then(|handle| self.world.bodies.get(handle))
                .map_or(Vector::ZERO, |body| body.velocity_at_point(bounce.point))
        };
        (at(bounce.bodies[1]) - at(bounce.bodies[0])).dot(bounce.normal)
    }

    /// Pushes a bounce's two bodies apart at its point.
    fn push(&mut self, bounce: &Bounce, impulse: f32) {
        for (body, sign) in [(bounce.bodies[0], -1.0), (bounce.bodies[1], 1.0)] {
            if let Some(body) = body.and_then(|handle| self.world.bodies.get_mut(handle)) {
                if body.is_dynamic() {
                    body.apply_impulse_at_point(
                        bounce.normal * (impulse * sign),
                        bounce.point,
                        true,
                    );
                }
            }
        }
    }
}

/// The point of what struck that a push along `normal` should go through: the one
/// nearest the line through `centre` along the normal, so that a body which landed
/// flat is pushed through its centre of mass and does not turn. `struck` lie in one
/// plane across the normal, and the point is within their outline. Also whether
/// that line passes through the outline.
fn nearest_within(struck: &[Vector], centre: Option<Vector>, normal: Vector) -> (Vector, bool) {
    let middle = struck.iter().copied().sum::<Vector>() / struck.len().max(1) as f32;
    let Some(centre) = centre else {
        return (middle, false);
    };
    let target = centre - normal * (centre - middle).dot(normal);
    // Inside the outline is inside some triangle of its points.
    let inside = |a: Vector, b: Vector, c: Vector| {
        let side = |p: Vector, q: Vector| (q - p).cross(target - p).dot(normal);
        let (ab, bc, ca) = (side(a, b), side(b, c), side(c, a));
        (ab >= 0.0 && bc >= 0.0 && ca >= 0.0) || (ab <= 0.0 && bc <= 0.0 && ca <= 0.0)
    };
    let mut best = (f32::INFINITY, middle);
    for (i, &a) in struck.iter().enumerate() {
        for (j, &b) in struck.iter().enumerate().skip(i) {
            for &c in &struck[j + 1..] {
                if j > i && inside(a, b, c) {
                    return (target, true);
                }
            }
            // Otherwise the nearest point of the outline is on a line between two.
            let along = b - a;
            let length = along.length_squared();
            let t = if length > 0.0 {
                ((target - a).dot(along) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let point = a + along * t;
            let distance = (point - target).length_squared();
            if distance < best.0 {
                best = (distance, point);
            }
        }
    }
    (best.1, false)
}

pub(crate) fn vector(v: [f32; 3]) -> Vector {
    Vector::new(v[0], v[1], v[2])
}

pub(crate) fn array(v: Vector) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn finite(v: [f32; 3]) -> bool {
    v.iter().all(|n| n.is_finite())
}

pub(crate) fn pose(cframe: &CFrame) -> Pose {
    let r = &cframe.rotation;
    // Ours is row-major, the engine's is built from columns.
    let matrix = Matrix::from_cols(
        Vector::new(r[0][0], r[1][0], r[2][0]),
        Vector::new(r[0][1], r[1][1], r[2][1]),
        Vector::new(r[0][2], r[1][2], r[2][2]),
    );
    Pose::from_parts(
        vector(cframe.position),
        Rotation::from_mat3(&matrix).normalize(),
    )
}

pub(crate) fn cframe(pose: &Pose) -> CFrame {
    let m = Matrix::from_quat(pose.rotation);
    CFrame {
        position: array(pose.translation),
        rotation: [
            [m.x_axis.x, m.y_axis.x, m.z_axis.x],
            [m.x_axis.y, m.y_axis.y, m.z_axis.y],
            [m.x_axis.z, m.y_axis.z, m.z_axis.z],
        ],
    }
}

fn valid(cframe: &CFrame) -> bool {
    finite(cframe.position) && cframe.rotation.iter().all(|row| finite(*row))
}

/// The collider with the surface's density and friction. It carries the surface's
/// elasticity and both weights for [`RapierWorld::bounce`] and [`Weighted`], and has
/// no elasticity the engine knows of. Where the friction weight is not 1 it asks for
/// [`Weighted`], which the engine's own mean cannot stand in for. A cylinder always
/// asks for it, to have its contacts put [under its axis](under_axis).
fn with_surface(collider: ColliderBuilder, surface: &Surface) -> ColliderBuilder {
    let or = |n: f32, fallback: f32| if n.is_finite() { n } else { fallback };
    let weight = |n: f32| or(n, 1.0).max(0.0);
    let weights = [
        weight(surface.friction_weight),
        weight(surface.elasticity_weight),
    ];
    let collider = collider
        .density(or(surface.density, Surface::PLASTIC.density).max(0.0001))
        .friction(or(surface.friction, Surface::PLASTIC.friction).max(0.0))
        .restitution(0.0)
        .user_data(pack([
            weights[0],
            weights[1],
            or(surface.elasticity, 0.0).clamp(0.0, 1.0),
        ]));
    if weights[0] == 1.0 && collider.shape.as_cylinder().is_none() {
        collider
    } else {
        collider.active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS)
    }
}

/// Whether a collider asks for [`Weighted`] whatever it touches, as
/// [`with_surface`] has it.
fn needs_weighing(collider: &Collider) -> bool {
    unpack(collider.user_data)[0] != 1.0 || collider.shape().as_cylinder().is_some()
}

/// How the engine counts the speed of a surface that moves: the second body is
/// carried along against it.
const BELT_SIGN: f32 = 1.0;

/// The area of the outline of some points in one plane, about their middle.
fn area_of(points: &[Vector], middle: Vector, normal: Vector) -> f32 {
    let Some(first) = points.iter().find_map(|p| (*p - middle).try_normalize()) else {
        return 0.0;
    };
    let second = normal.cross(first);
    let mut around: Vec<(f32, Vector)> = points
        .iter()
        .map(|p| {
            let out = *p - middle;
            (out.dot(second).atan2(out.dot(first)), out)
        })
        .collect();
    around.sort_by(|a, b| a.0.total_cmp(&b.0));
    let next = around.iter().cycle().skip(1);
    let doubled: Vector = around.iter().zip(next).map(|(a, b)| a.1.cross(b.1)).sum();
    doubled.length() / 2.0
}

/// A collider's friction weight, elasticity weight and elasticity, as the number it
/// carries.
fn pack([friction, weight, elasticity]: [f32; 3]) -> u128 {
    u128::from(friction.to_bits())
        | (u128::from(weight.to_bits()) << 32)
        | (u128::from(elasticity.to_bits()) << 64)
}

fn unpack(data: u128) -> [f32; 3] {
    [
        f32::from_bits(data as u32),
        f32::from_bits((data >> 32) as u32),
        f32::from_bits((data >> 64) as u32),
    ]
}

/// The mean of two numbers, each counted by its weight.
fn mean(a: f32, weight_a: f32, b: f32, weight_b: f32) -> f32 {
    let total = weight_a + weight_b;
    if total > 0.0 {
        (a * weight_a + b * weight_b) / total
    } else {
        (a + b) * 0.5
    }
}

/// A touching pair's friction: the mean of the two, each counted by its weight. A
/// pair with a capsule keeps the lower.
fn friction(one: &Collider, two: &Collider) -> f32 {
    let ([weight1, ..], [weight2, ..]) = (unpack(one.user_data), unpack(two.user_data));
    if one.friction_combine_rule() != CoefficientCombineRule::Average
        || two.friction_combine_rule() != CoefficientCombineRule::Average
    {
        one.friction().min(two.friction())
    } else {
        mean(one.friction(), weight1, two.friction(), weight2)
    }
}

/// How bouncy a touching pair is: the mean of the two elasticities, each counted by
/// its weight. A pair with a capsule keeps the lower.
fn elasticity(one: &Collider, two: &Collider) -> f32 {
    let ([_, weight1, elasticity1], [_, weight2, elasticity2]) =
        (unpack(one.user_data), unpack(two.user_data));
    if one.restitution_combine_rule() != CoefficientCombineRule::Average
        || two.restitution_combine_rule() != CoefficientCombineRule::Average
    {
        elasticity1.min(elasticity2)
    } else {
        mean(elasticity1, weight1, elasticity2, weight2)
    }
}

/// Gives each touching pair the mean of the two frictions, each counted by its
/// weight, and puts a cylinder's contacts [under its axis](under_axis). A pair with a
/// capsule keeps the lower friction.
///
/// Pairs told to pass through each other have no contact at all.
struct Weighted<'a> {
    by_collider: &'a BTreeMap<(u32, u32), BodyId>,
    passing: &'a BTreeSet<(BodyId, BodyId)>,
    /// How the surfaces of fixed bodies move, about their centres.
    belts: &'a BTreeMap<BodyId, [Vector; 2]>,
}

impl Weighted<'_> {
    /// How fast a collider's surface moves at a point, if it is a belt's.
    fn belt(&self, handle: ColliderHandle, collider: &Collider) -> Option<[Vector; 3]> {
        if self.belts.is_empty() {
            return None;
        }
        let id = self.by_collider.get(&handle.into_raw_parts())?;
        let [linear, angular] = *self.belts.get(id)?;
        Some([linear, angular, collider.position().translation])
    }
}

impl PhysicsHooks for Weighted<'_> {
    fn filter_contact_pair(&self, pair: &PairFilterContext) -> Option<SolverFlags> {
        let id = |collider: ColliderHandle| self.by_collider.get(&collider.into_raw_parts());
        let passes = match (id(pair.collider1), id(pair.collider2)) {
            (Some(one), Some(two)) => self.passing.contains(&(*one, *two)),
            _ => false,
        };
        (!passes).then(SolverFlags::default)
    }

    fn filter_intersection_pair(&self, _: &PairFilterContext) -> bool {
        true
    }

    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        let (Some(one), Some(two)) = (
            context.colliders.get(context.collider1),
            context.colliders.get(context.collider2),
        ) else {
            return;
        };
        let friction = friction(one, two);
        let belts = [
            self.belt(context.collider1, one),
            self.belt(context.collider2, two),
        ];
        let sides = [
            Round::of(one).map(|round| (round, 1.0)),
            Round::of(two).map(|round| (round, -1.0)),
        ];
        if let Some(manifold) = context.rigid_mut() {
            *manifold.friction = friction;
            for (second, side) in sides.into_iter().enumerate() {
                if let Some((round, sign)) = side {
                    under_axis(&round, *manifold.normal * sign, second, manifold);
                }
            }
            for (belt, sign) in belts.into_iter().zip([1.0, -1.0]) {
                let Some([linear, angular, centre]) = belt else {
                    continue;
                };
                for contact in manifold.solver_contacts.iter_mut() {
                    let at = (contact.anchor1 + contact.anchor2) * 0.5;
                    let moves = linear + angular.cross(at - centre);
                    contact.tangent_velocity += moves * sign * BELT_SIGN;
                }
            }
        }
    }
}

/// A cylinder collider as it stands in the world.
struct Round {
    centre: Vector,
    axis: Vector,
    radius: f32,
}

impl Round {
    fn of(collider: &Collider) -> Option<Round> {
        let cylinder = collider.shape().as_cylinder()?;
        let pose = collider.position();
        Some(Round {
            centre: pose.translation,
            axis: pose.rotation * Vector::Y,
            radius: cylinder.radius,
        })
    }
}

/// How far a contact's normal may lean along a cylinder's axis and still be a
/// contact on its round side.
const SIDE_LEAN: f32 = 0.2;

/// Moves a cylinder's contacts on its round side to where the normal from its axis
/// meets its surface. The engine keeps a contact point from step to step while the
/// pair has hardly moved, so a rolling cylinder's point trails behind its axis,
/// where the floor's push turns the cylinder further: one set down at rest crept
/// off and gathered speed. `outward` is the contact normal pointing out of the
/// cylinder, and `second` says the cylinder is the pair's second collider.
fn under_axis(
    round: &Round,
    outward: Vector,
    second: usize,
    manifold: &mut rapier3d::pipeline::ModifiableManifold,
) {
    let along = outward.dot(round.axis);
    if along.abs() > SIDE_LEAN {
        return;
    }
    let Some(across) = (outward - round.axis * along).try_normalize() else {
        return;
    };
    for contact in manifold.solver_contacts.iter_mut() {
        let own = if second == 1 {
            contact.anchor2
        } else {
            contact.anchor1
        };
        let length = (own - round.centre).dot(round.axis);
        let moved = round.centre + round.axis * length + across * round.radius - own;
        // Only along the surface: the gap between the two points stays as found.
        let slide = moved - outward * moved.dot(outward);
        contact.anchor1 += slide;
        contact.anchor2 += slide;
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
        if self.move_assembly(members) {
            return;
        }
        // How each part that moved was moving, about its own centre.
        let moving: Vec<Option<[Vector; 2]>> = members
            .iter()
            .map(|member| {
                let entry = self.bodies.get(&member.id)?;
                let body = self.world.bodies.get(entry.body)?;
                body.is_dynamic().then(|| {
                    let at = body.position() * entry.offset.translation;
                    [body.velocity_at_point(at), body.angvel()]
                })
            })
            .collect();
        for member in members {
            self.remove(member.id);
        }
        let Some(first) = members.first().filter(|first| valid(&first.desc.cframe)) else {
            return;
        };
        let origin = pose(&first.desc.cframe);
        let body = match first.desc.motion {
            Motion::Fixed => RigidBodyBuilder::fixed(),
            Motion::Dynamic => RigidBodyBuilder::dynamic(),
        };
        let handle = self.world.insert_body(body.pose(origin));
        let mut masses = Vec::with_capacity(members.len());
        for member in members {
            let desc = &member.desc;
            if !valid(&desc.cframe) {
                masses.push(0.0);
                continue;
            }
            let hulls = desc.hulls.map(|id| (&*self.hulls, id));
            let (shape, turned) = solid(desc.shape, desc.size, hulls);
            let mut collider = with_surface(ColliderBuilder::new(shape), &desc.surface)
                .position(turned)
                .sensor(!desc.collides)
                .collision_groups(self.interaction(desc.group))
                .build();
            let offset = if member.id == first.id {
                Pose::IDENTITY
            } else {
                origin.inverse() * pose(&desc.cframe)
            };
            // A cylinder's collider has a turn of its own.
            let own = *collider.position();
            collider.set_position(offset * own);
            if member.massless {
                collider.set_density(0.0);
            }
            masses.push(collider.mass());
            let collider = self.world.insert_collider(collider, Some(handle));
            self.enter(member.id, handle, offset, collider);
            if let Some(entry) = self.bodies.get_mut(&member.id) {
                entry.group = desc.group;
                entry.made = Some((*member, turned));
            }
        }
        if first.desc.motion == Motion::Fixed || moving.iter().all(Option::is_none) {
            return;
        }
        let RapierWorld { world, .. } = self;
        let Some(body) = world.bodies.get_mut(handle) else {
            return;
        };
        body.recompute_mass_properties_from_colliders(&world.colliders);
        if let [Some([linear, angular])] = moving[..] {
            body.set_linvel(linear, true);
            body.set_angvel(angular, true);
            return;
        }
        // The parts' momentum becomes the whole's. A part that did not move before
        // brings none.
        let total: f32 = masses.iter().sum();
        let centre = body.center_of_mass();
        let mut linear = Vector::ZERO;
        for (mass, moved) in masses.iter().zip(&moving) {
            linear += moved.map_or(Vector::ZERO, |[linear, _]| linear) * *mass;
        }
        linear /= total.max(f32::EPSILON);
        let mut turning = Vector::ZERO;
        let mut same = moving[0].map(|[_, angular]| angular);
        for ((member, mass), moved) in members.iter().zip(&masses).zip(&moving) {
            let [velocity, angular] = moved.unwrap_or([Vector::ZERO; 2]);
            if same.is_some_and(|same| (same - angular).length() > 1e-3) {
                same = None;
            }
            let lever = vector(member.desc.cframe.position) - centre;
            turning += lever.cross(velocity - linear) * *mass;
            // Its own turning, about its centre, as a box's.
            let r = pose(&member.desc.cframe).rotation;
            let [x, y, z] = member.desc.shape.extent(member.desc.size);
            let own = r.inverse() * angular;
            turning +=
                r * Vector::new(
                    own.x * (y * y + z * z),
                    own.y * (x * x + z * z),
                    own.z * (x * x + y * y),
                ) * (*mass / 12.0);
        }
        let inverse = body.mass_properties().effective_world_inv_inertia;
        body.set_linvel(linear, true);
        // Parts that already moved as one go on so.
        body.set_angvel(same.unwrap_or(inverse * turning), true);
    }

    fn set_joint(&mut self, id: JointId, desc: &JointDesc, wake: bool) {
        match self.joints.get_mut(&id) {
            Some(joint) if joint.desc == *desc => {
                if wake {
                    self.wake(desc.second);
                    if let Some(first) = desc.first {
                        self.wake(first);
                    }
                }
                return;
            }
            Some(joint) => joint.desc = *desc,
            None => {
                self.joints.insert(
                    id,
                    Joint {
                        desc: *desc,
                        made: None,
                    },
                );
            }
        }
        self.renew(id, wake);
    }

    fn remove_joint(&mut self, id: JointId) -> bool {
        let Some(joint) = self.joints.remove(&id) else {
            return false;
        };
        if let Some(made) = joint.made {
            self.world.impulse_joints.remove(made.handle, true);
        }
        true
    }

    fn set_passing(&mut self, pairs: BTreeSet<(BodyId, BodyId)>) {
        let both: BTreeSet<(BodyId, BodyId)> = pairs
            .into_iter()
            .flat_map(|(one, two)| [(one, two), (two, one)])
            .collect();
        if both == self.passing {
            return;
        }
        let old = std::mem::replace(&mut self.passing, both);
        let changed: BTreeSet<BodyId> = old
            .symmetric_difference(&self.passing)
            .map(|(one, _)| *one)
            .collect();
        self.passers = self.passing.iter().map(|(one, _)| *one).collect();
        for id in changed {
            if let Some(collider) = self.bodies.get(&id).and_then(|entry| entry.collider) {
                self.hook_passing(id, collider);
            }
            self.wake(id);
        }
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

    fn point_velocity(&self, id: BodyId, point: [f32; 3]) -> Option<[f32; 3]> {
        let entry = self.bodies.get(&id)?;
        let body = self.world.bodies.get(entry.body)?;
        let point = vector(point);
        if let Some([linear, angular]) = self.belts.get(&id) {
            let centre = body.position() * entry.offset.translation;
            return Some(array(*linear + angular.cross(point - centre)));
        }
        Some(array(body.velocity_at_point(point)))
    }

    fn contacts(&self, wanted: &dyn Fn(BodyId) -> bool) -> Vec<Contact> {
        let mut found = Vec::new();
        for pair in self.world.contact_pairs() {
            let PairContacts::Rigid(contacts) = &pair.contacts else {
                continue;
            };
            let (Some(first), Some(second)) =
                (self.id_of(pair.collider1), self.id_of(pair.collider2))
            else {
                continue;
            };
            if !wanted(first) && !wanted(second) {
                continue;
            }
            let Some(one) = self.world.colliders.get(pair.collider1) else {
                continue;
            };
            for manifold in &contacts.manifolds {
                let place = match manifold.subshape_pos1() {
                    Some(sub) => *one.position() * *sub,
                    None => *one.position(),
                };
                let touching: Vec<Vector> = manifold
                    .points
                    .iter()
                    .filter(|point| point.data.impulse > 0.0 || point.dist <= 0.0)
                    .map(|point| place * point.local_p1)
                    .collect();
                if touching.is_empty() {
                    continue;
                }
                let normal = manifold.data.normal;
                let point = touching.iter().copied().sum::<Vector>() / touching.len() as f32;
                let velocity = self.was_moving(manifold.data.rigid_body2, point)
                    - self.was_moving(manifold.data.rigid_body1, point);
                found.push(Contact {
                    bodies: [first, second],
                    point: array(point),
                    normal: array(normal),
                    velocity: array(velocity),
                    area: area_of(&touching, point, normal),
                });
            }
        }
        found
    }

    fn add_force(
        &mut self,
        id: BodyId,
        force: [f32; 3],
        point: [f32; 3],
        torque: [f32; 3],
    ) -> bool {
        if !finite(force) || !finite(point) || !finite(torque) {
            return false;
        }
        let Some(handle) = self.bodies.get(&id).map(|entry| entry.body) else {
            return false;
        };
        let Some(body) = self
            .world
            .bodies
            .get(handle)
            .filter(|body| body.is_dynamic())
        else {
            return false;
        };
        let force = vector(force);
        let torque = vector(torque) + (vector(point) - body.center_of_mass()).cross(force);
        let sum = self.forces.entry(handle.into_raw_parts()).or_insert((
            handle,
            Vector::ZERO,
            Vector::ZERO,
        ));
        sum.1 += force;
        sum.2 += torque;
        true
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
        self.remove(id);
        if !finite(desc.position) {
            return;
        }
        let radius = if desc.radius.is_finite() {
            desc.radius.max(MIN_HALF_EXTENT)
        } else {
            MIN_HALF_EXTENT
        };
        let half_height = if desc.height.is_finite() {
            (desc.height * 0.5 - radius).max(0.0)
        } else {
            0.0
        };
        let collider = with_surface(
            ColliderBuilder::capsule_y(half_height, radius),
            &desc.surface,
        )
        // The capsule's own elasticity decides the bounce, whatever it lands on, and a
        // capsule without friction slides on anything.
        .restitution_combine_rule(CoefficientCombineRule::Min)
        .friction_combine_rule(CoefficientCombineRule::Min)
        .build();
        let body = match desc.motion {
            Motion::Dynamic => RigidBodyBuilder::dynamic()
                .locked_axes(LockedAxes::ROTATION_LOCKED)
                // A falling character moves far in one step; do not let it pass
                // through.
                .ccd_enabled(true),
            Motion::Fixed => RigidBodyBuilder::kinematic_position_based(),
        }
        .translation(vector(desc.position));
        self.insert(id, body, collider);
    }

    fn set_meshes(&mut self, id: BodyId, meshes: Vec<MeshDesc>) {
        self.remove(id);
        self.set_piece(id, [0; 3], meshes);
    }

    fn set_piece(&mut self, id: BodyId, piece: [i32; 3], meshes: Vec<MeshDesc>) {
        let colliders: Vec<Collider> = meshes
            .into_iter()
            .filter_map(|mesh| {
                let count = mesh.positions.len();
                if mesh.triangles.is_empty()
                    || !mesh.positions.iter().all(|p| finite(*p))
                    || mesh
                        .triangles
                        .iter()
                        .flatten()
                        .any(|&corner| corner as usize >= count)
                {
                    return None;
                }
                let positions = mesh.positions.into_iter().map(vector).collect();
                let shape = ColliderBuilder::trimesh(positions, mesh.triangles).ok()?;
                // A body of pieces is fixed, so its mass is never used; given none,
                // its colliders' masses are not worked out again from every triangle
                // of every piece each time a piece is added.
                let massless = MassProperties::new(Vector::ZERO, 0.0, Vector::ZERO);
                Some(
                    with_surface(shape, &mesh.surface)
                        .mass_properties(massless)
                        .build(),
                )
            })
            .collect();
        // A body of one shape is replaced.
        if self
            .bodies
            .get(&id)
            .is_some_and(|entry| entry.collider.is_some())
        {
            self.remove(id);
        }
        // Removing the old colliders first wakes whatever rested on them.
        if let Some(old) = self
            .bodies
            .get_mut(&id)
            .and_then(|entry| entry.pieces.remove(&piece))
        {
            for collider in old {
                self.by_collider.remove(&collider.into_raw_parts());
                self.world.remove_collider(collider);
            }
        }
        if colliders.is_empty() {
            if self
                .bodies
                .get(&id)
                .is_some_and(|entry| entry.pieces.is_empty())
            {
                self.remove(id);
            }
            return;
        }
        let body = match self.bodies.get(&id) {
            Some(entry) => entry.body,
            None => {
                let body = self.world.insert_body(RigidBodyBuilder::fixed());
                self.bodies.insert(
                    id,
                    Entry {
                        body,
                        offset: Pose::IDENTITY,
                        push: None,
                        collider: None,
                        pieces: BTreeMap::new(),
                        group: None,
                        made: None,
                    },
                );
                body
            }
        };
        let handles: Vec<ColliderHandle> = colliders
            .into_iter()
            .map(|collider| {
                let collider = self.world.insert_collider(collider, Some(body));
                self.by_collider.insert(collider.into_raw_parts(), id);
                collider
            })
            .collect();
        if let Some(entry) = self.bodies.get_mut(&id) {
            entry.pieces.insert(piece, handles);
        }
    }

    fn remove(&mut self, id: BodyId) -> bool {
        let Some(entry) = self.bodies.remove(&id) else {
            return false;
        };
        // Removing the colliders first wakes whatever rested on them.
        let pieces = entry.pieces.into_values().flatten();
        for collider in entry.collider.into_iter().chain(pieces) {
            self.by_collider.remove(&collider.into_raw_parts());
            self.world.remove_collider(collider);
        }
        self.pushed.remove(&id);
        self.belts.remove(&id);
        self.bodies_changed = true;
        // The body stays for as long as another part is welded into it.
        let empty = self
            .world
            .bodies
            .get(entry.body)
            .is_some_and(|body| body.colliders().is_empty());
        if empty {
            self.world.remove_body(entry.body);
        }
        true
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
            let lost: Vec<JointId> = self
                .joints
                .iter()
                .filter(|(_, joint)| match &joint.made {
                    None => true,
                    Some(made) => {
                        self.world.impulse_joints.get(made.handle).is_none()
                            || self.bodies.get(&joint.desc.second).map(|entry| entry.body)
                                != Some(made.bodies[1])
                            || joint.desc.first.is_some_and(|first| {
                                self.bodies.get(&first).map(|entry| entry.body)
                                    != Some(made.bodies[0])
                            })
                    }
                })
                .map(|(id, _)| *id)
                .collect();
            for id in lost {
                self.renew(id, true);
            }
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
        if !finite(force) || !finite(torque) || !drag.is_finite() {
            return false;
        }
        let Some(body) = self.body_of_mut(id) else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        let push = Push {
            force: vector(force),
            torque: vector(torque),
            drag: drag.max(0.0),
        };
        let none = push.force == Vector::ZERO && push.torque == Vector::ZERO && push.drag == 0.0;
        if none {
            self.pushed.remove(&id);
        } else {
            self.pushed.insert(id);
        }
        if let Some(entry) = self.bodies.get_mut(&id) {
            entry.push = (!none).then_some(push);
        }
        true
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
        if !finite(origin) || !finite(direction) || max_distance.is_nan() {
            return None;
        }
        let direction = vector(direction).try_normalize()?;
        let ray = Ray::new(vector(origin), direction);
        let (collider, hit) = self.world.cast_ray_and_get_normal(
            &ray,
            max_distance.max(0.0),
            true,
            self.filter(ignore),
        )?;
        Some(RayHit {
            body: self.id_of(collider)?,
            distance: hit.time_of_impact,
            point: array(ray.point_at(hit.time_of_impact)),
            normal: array(hit.normal),
        })
    }

    fn cast_ray_where(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: &dyn Fn(BodyId) -> bool,
    ) -> Option<RayHit> {
        if !finite(origin) || !finite(direction) || max_distance.is_nan() {
            return None;
        }
        let direction = vector(direction).try_normalize()?;
        let ray = Ray::new(vector(origin), direction);
        let keep = |collider: ColliderHandle, _: &Collider| {
            self.id_of(collider).is_some_and(|id| !skip(id))
        };
        let filter = self.filter(None).predicate(&keep);
        let (collider, hit) =
            self.world
                .cast_ray_and_get_normal(&ray, max_distance.max(0.0), true, filter)?;
        Some(RayHit {
            body: self.id_of(collider)?,
            distance: hit.time_of_impact,
            point: array(ray.point_at(hit.time_of_impact)),
            normal: array(hit.normal),
        })
    }

    fn ground(&self, id: BodyId, max_distance: f32) -> Option<GroundHit> {
        let entry = self.bodies.get(&id)?;
        let collider = self.world.colliders.get(entry.collider?)?;
        // A body at rest sinks a hair into what it rests on, and a sweep that starts
        // inside a shape is unreliable. Start a little higher and take that off again.
        let mut start = *collider.position();
        start.translation.y += GROUND_LIFT;
        let options = ShapeCastOptions {
            max_time_of_impact: max_distance.max(0.0) + GROUND_LIFT,
            target_distance: 0.0,
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
        };
        // A body the capsule already presses on from the side, such as another
        // character it walks into, is not under it: the sweep looks past it.
        let mut beside: Vec<ColliderHandle> = Vec::new();
        loop {
            let past = |handle: ColliderHandle, _: &Collider| !beside.contains(&handle);
            let filter = self.filter(Some(id)).predicate(&past);
            let (hit_collider, hit) = self.world.cast_shape(
                &start,
                Vector::new(0.0, -1.0, 0.0),
                collider.shape(),
                options,
                filter,
            )?;
            let side = hit.time_of_impact <= GROUND_LIFT && hit.normal1.y < SIDE_NORMAL;
            if side && beside.len() < MOST_BESIDE {
                beside.push(hit_collider);
                continue;
            }
            return Some(GroundHit {
                body: self.id_of(hit_collider)?,
                distance: (hit.time_of_impact - GROUND_LIFT).max(0.0),
                normal: array(hit.normal1),
            });
        }
    }
    fn sweep(
        &self,
        id: BodyId,
        offset: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: &dyn Fn(BodyId) -> bool,
    ) -> Option<GroundHit> {
        if !finite(offset) || !finite(direction) || max_distance.is_nan() {
            return None;
        }
        let direction = vector(direction).try_normalize()?;
        let entry = self.bodies.get(&id)?;
        let collider = self.world.colliders.get(entry.collider?)?;
        let options = ShapeCastOptions {
            max_time_of_impact: max_distance.max(0.0),
            target_distance: 0.0,
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
        };
        let mut start = *collider.position();
        start.translation += vector(offset);
        let keep = |collider: ColliderHandle, _: &Collider| {
            self.id_of(collider).is_some_and(|id| !skip(id))
        };
        let filter = self.filter(Some(id)).predicate(&keep);
        let (hit_collider, hit) =
            self.world
                .cast_shape(&start, direction, collider.shape(), options, filter)?;
        Some(GroundHit {
            body: self.id_of(hit_collider)?,
            distance: hit.time_of_impact,
            normal: array(hit.normal1),
        })
    }

    fn is_near(&self, id: BodyId, form: &Form, within: f32) -> bool {
        self.colliders_of(id).into_iter().any(|handle| {
            self.world.colliders.get(handle).is_some_and(|collider| {
                shares_space(
                    &*form.shape,
                    &form.at,
                    collider.shape(),
                    collider.position(),
                    within,
                )
            })
        })
    }

    fn meets(
        &self,
        id: BodyId,
        form: &Form,
        direction: [f32; 3],
        reach: f32,
        margin: f32,
    ) -> Option<RayHit> {
        let swept = Swept {
            shape: &*form.shape,
            at: form.at,
            way: vector(direction),
            reach,
            margin,
        };
        let mut best: Option<(f32, Vector, Vector)> = None;
        for handle in self.colliders_of(id) {
            let Some(collider) = self.world.colliders.get(handle) else {
                continue;
            };
            let short = best.map_or(reach, |best| best.0);
            let hit = sweep_onto(&swept, collider.shape(), collider.position(), short);
            best = hit.or(best);
        }
        let (distance, point, normal) = best?;
        Some(RayHit {
            body: id,
            distance,
            point: array(point),
            normal: array(normal),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body of many pieces, as a large terrain is, has no mass to work out again
    /// from every triangle each time a piece is added: its colliders carry none.
    #[test]
    fn the_pieces_of_a_body_carry_no_mass() {
        let mut world = RapierWorld::new();
        let id = BodyId::Free(1);
        for x in 0..4 {
            let at = x as f32 * 4.0;
            // A closed solid, which would have a mass.
            let solid = MeshDesc {
                positions: vec![
                    [at, 0.0, 0.0],
                    [at + 4.0, 0.0, 0.0],
                    [at, 0.0, 4.0],
                    [at, 4.0, 0.0],
                ],
                triangles: vec![[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]],
                surface: Surface::PLASTIC,
            };
            world.set_piece(id, [x, 0, 0], vec![solid]);
        }
        let entry = &world.bodies[&id];
        let colliders: Vec<_> = entry.pieces.values().flatten().collect();
        assert_eq!(colliders.len(), 4);
        for handle in colliders {
            let collider = &world.world.colliders[*handle];
            assert_eq!(collider.mass(), 0.0);
        }
    }
}
