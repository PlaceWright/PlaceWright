//! The physics interface. Nothing here names the engine behind it.

use std::collections::BTreeSet;
use std::rc::Rc;

use placewright_core::part::PartShape;
use placewright_core::value::CFrame;
use placewright_core::InstanceId;

use crate::bulk::Bulk;
use crate::shape::{HullId, Hulls};

/// Names one body of a world. The caller chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BodyId {
    /// The body of an instance.
    Instance(InstanceId),
    /// A body that belongs to no instance, numbered by the caller.
    Free(u64),
}

impl From<InstanceId> for BodyId {
    fn from(id: InstanceId) -> Self {
        BodyId::Instance(id)
    }
}

/// Whether a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// Never moves; nothing pushes it. An anchored part.
    Fixed,
    /// Simulated: gravity and contacts move it. An unanchored part.
    Dynamic,
}

/// What a body is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Mass per cubic stud.
    pub density: f32,
    /// Friction coefficient. Two touching bodies use the mean of theirs, each counted
    /// by its weight; a capsule and what it touches use the lower.
    pub friction: f32,
    /// Bounciness, 0 to 1. Two touching bodies use the mean of theirs, each counted by
    /// its weight.
    pub elasticity: f32,
    /// How much this body's friction counts against the other's.
    pub friction_weight: f32,
    /// How much this body's elasticity counts against the other's.
    pub elasticity_weight: f32,
}

impl Surface {
    /// The publicly documented numbers of the Plastic material.
    pub const PLASTIC: Surface = Surface {
        density: 0.7,
        friction: 0.3,
        elasticity: 0.5,
        friction_weight: 1.0,
        elasticity_weight: 1.0,
    };
}

impl Default for Surface {
    fn default() -> Self {
        Surface::PLASTIC
    }
}

/// A part: a box, or the solid its [shape](PartShape) makes of the box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxDesc {
    /// Where its centre is and how it is turned.
    pub cframe: CFrame,
    /// Its full extent along each of its own axes: the part's `Size`. A ball and a
    /// cylinder take from it what [`PartShape::extent`] says.
    pub size: [f32; 3],
    /// The solid: a box, a ball, a cylinder round about its X axis, or a wedge or a
    /// corner wedge. Its mass is its own volume times the density.
    pub shape: PartShape,
    /// Whether it moves.
    pub motion: Motion,
    /// Whether other bodies collide with it. One that does not still has mass and still
    /// falls; queries do not see it.
    pub collides: bool,
    /// What it is made of.
    pub surface: Surface,
    /// The hulls a block is made of in place of its box, for a part made from a mesh:
    /// of those the world [was given](PhysicsWorld::share_hulls).
    pub hulls: Option<HullId>,
    /// What a part made from a mesh weighs, where its file says so. One that does not
    /// weighs what its mesh encloses.
    pub bulk: Option<Bulk>,
    /// The number of its collision group; none for one that collides with all.
    pub group: Option<u8>,
}

/// Two surfaces that touch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The two parts.
    pub bodies: [BodyId; 2],
    /// The middle of where they touch.
    pub point: [f32; 3],
    /// The direction out of the first and into the second, of length 1.
    pub normal: [f32; 3],
    /// How the second moved there, seen from the first, as the step began.
    pub velocity: [f32; 3],
    /// How much of the two surfaces touches, in square studs.
    pub area: f32,
}

/// One part of a body made of several, held together: parts welded to each other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemberDesc {
    /// Names the part. Every query and push takes it as it takes a lone body's.
    pub id: BodyId,
    /// The part. The first of a body says whether the whole body moves.
    pub desc: BoxDesc,
    /// Whether it adds nothing to the body's mass.
    pub massless: bool,
}

/// Names one joint of a world: the instance it comes from, and which of that
/// instance's joints it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JointId(pub InstanceId, pub u8);

/// What a joint does along or about one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JointAxis {
    /// Nothing.
    Free,
    /// Holds the two frames together.
    Locked,
    /// Keeps how far the second frame is from the first within bounds.
    Limited {
        /// The least it may be.
        min: f32,
        /// The most.
        max: f32,
    },
    /// Pushes the second frame to move at a speed as seen from the first.
    Driven {
        /// The speed, in studs or radians a second.
        velocity: f32,
        /// The most it may push with.
        max_force: f32,
        /// The least and most it may be moved to.
        limits: Option<[f32; 2]>,
    },
    /// Pulls the two frames together as a damped spring does, whatever the masses.
    Sprung {
        /// How fast it would swing with no damping, in radians a second.
        frequency: f32,
        /// The damping: 1 comes to rest soonest without passing the goal.
        ratio: f32,
        /// The most it may pull with.
        max_force: f32,
    },
}

/// A joint between two bodies: a frame on each, and what holds between the frames
/// along and about the axes of the first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointDesc {
    /// The first body; `None` for the world itself, which never moves.
    pub first: Option<BodyId>,
    /// The second.
    pub second: BodyId,
    /// The frame on the first, as that part sees it, or in world space.
    pub first_frame: CFrame,
    /// The frame on the second, as that part sees it.
    pub second_frame: CFrame,
    /// Along X, Y and Z.
    pub linear: [JointAxis; 3],
    /// About X, Y and Z.
    pub angular: [JointAxis; 3],
}

/// An upright capsule that cannot tip over: the body of a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapsuleDesc {
    /// Where its centre is.
    pub position: [f32; 3],
    /// The radius of the cylinder and of the two round ends.
    pub radius: f32,
    /// Its full height, round ends included. Never less than twice the radius.
    pub height: f32,
    /// What it is made of. A capsule never bounces off what it lands on unless its own
    /// elasticity is above zero, and one with no friction slides on anything.
    pub surface: Surface,
    /// Whether it moves. A fixed capsule is held where it is put: nothing pushes it
    /// and gravity does not pull it, and [`PhysicsWorld::set_transform`] moves it
    /// there over the next step, pushing what is in its way. A character another
    /// side simulates is one.
    pub motion: Motion,
}

impl CapsuleDesc {
    /// A capsule of the given radius and full height centred at `position`, of plastic
    /// that does not bounce.
    pub fn new(position: [f32; 3], radius: f32, height: f32) -> Self {
        CapsuleDesc {
            position,
            radius,
            height,
            surface: Surface {
                elasticity: 0.0,
                ..Surface::PLASTIC
            },
            motion: Motion::Dynamic,
        }
    }
}

/// A solid a body carries besides its own shape, such as what a character holds. It adds
/// no mass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LimbDesc {
    /// Names it: what a query that meets it answers.
    pub id: BodyId,
    /// The solid, and its collision group. Its `cframe` and motion count for nothing.
    pub solid: BoxDesc,
    /// Where it is from the body.
    pub offset: CFrame,
    /// Whether its surface is what the solid says. If not, nothing rubs on it or bounces
    /// off it.
    pub grips: bool,
}

/// Someone who rides on a part: a load on it, and solid as a part of what it is on.
#[derive(Clone, Debug, PartialEq)]
pub struct Rider {
    /// The rider's root part, which has no body while it rides.
    pub root: BodyId,
    /// The part.
    pub on: BodyId,
    /// Where the rider's middle is from the part.
    pub offset: CFrame,
    /// The box the mass fills.
    pub size: [f32; 3],
    /// What the rider weighs.
    pub mass: f32,
    /// What of the rider collides, each with where it is from the rider's middle.
    pub solids: Vec<LimbDesc>,
}

/// One fixed surface of triangles, such as a piece of terrain, in world space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshDesc {
    /// The corners, in studs.
    pub positions: Vec<[f32; 3]>,
    /// Each triangle's three corners, by their place in `positions`, anticlockwise
    /// seen from outside.
    pub triangles: Vec<[u32; 3]>,
    /// What it is made of.
    pub surface: Surface,
}

/// What a ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// The body hit.
    pub body: BodyId,
    /// How far along the ray, in studs.
    pub distance: f32,
    /// Where.
    pub point: [f32; 3],
    /// The surface's outward direction there, of length 1.
    pub normal: [f32; 3],
}

/// A solid somewhere, to ask a world about.
pub struct Form {
    pub(crate) shape: rapier3d::parry::shape::SharedShape,
    pub(crate) at: rapier3d::math::Pose,
}

/// What is under a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundHit {
    /// The body underneath.
    pub body: BodyId,
    /// How far the body can drop before it touches; zero when it rests on it.
    pub distance: f32,
    /// The ground's outward direction at the point of touch, of length 1. Straight up
    /// on flat ground.
    pub normal: [f32; 3],
}

/// The surfaces of one piece of a body, made ready by a [`PhysicsWorld`]'s
/// [maker](PhysicsWorld::piece_maker): nothing outside this crate sees what is in it.
#[derive(Debug)]
pub struct MadePiece(pub(crate) Vec<rapier3d::prelude::Collider>);

/// A simulated world of bodies. Lengths are studs, times are seconds, up is +Y.
///
/// Queries ([`cast_ray`](Self::cast_ray), [`ground`](Self::ground)) see bodies where
/// they were after the last [`step`](Self::step); a body added or moved since is seen
/// from the next step on. They see only bodies that collide.
pub trait PhysicsWorld {
    /// Sets the downward acceleration, in studs per second squared.
    fn set_gravity(&mut self, gravity: f32);

    /// The downward acceleration.
    fn gravity(&self) -> f32;

    /// Adds a box, or replaces the body of that id with it. A body that was moving and
    /// stays [`Motion::Dynamic`] keeps its velocity. Bodies resting on it are woken.
    fn set_box(&mut self, id: BodyId, desc: &BoxDesc);

    /// Makes one body of several parts, in place of the bodies those ids had. Each part
    /// is where its own `cframe` says and moves with the first. The motion the parts
    /// had is kept, as a whole: parts that join share it by their masses, and one that
    /// leaves goes on as it was going. [`set_box`](Self::set_box) is this with one part.
    fn set_assembly(&mut self, members: &[MemberDesc]);

    /// Adds a joint, or gives one of that id a new description. One whose bodies are not
    /// both there, are one body, or neither move, holds nothing until that changes. A
    /// body asleep is woken by it only if `wake`.
    fn set_joint(&mut self, id: JointId, desc: &JointDesc, wake: bool);

    /// Removes a joint and wakes its bodies. False if there was none of that id.
    fn remove_joint(&mut self, id: JointId) -> bool;

    /// The pairs of parts that pass through each other. Replaces the pairs given
    /// before.
    fn set_passing(&mut self, pairs: BTreeSet<(BodyId, BodyId)>);

    /// Gives the world the hulls parts made from meshes name.
    fn share_hulls(&mut self, hulls: Rc<Hulls>);

    /// Says which collision groups collide: bit `m` of the mask at `n` says the groups
    /// numbered `n` and `m` do. Until then all do.
    fn set_groups(&mut self, masks: [u32; 32]);

    /// Puts a body in a collision group; none collides with all.
    fn set_group(&mut self, id: BodyId, group: Option<u8>);

    /// Has a fixed body's surface move as if the body did, about its own centre: what
    /// touches it is carried along and it stays. Zero for both stops it.
    fn set_belt(&mut self, id: BodyId, linear: [f32; 3], angular: [f32; 3]);

    /// Has a fixed body go from `from` to where it is in the coming `seconds`, and push and
    /// carry what it meets on its way, until it is to [`land`](Self::land).
    fn glide(&mut self, id: BodyId, from: CFrame, seconds: f32);

    /// Has a body that [glides](Self::glide) stand still where it was to go.
    fn land(&mut self, id: BodyId);

    /// The parts that touched in the last [`step`](Self::step), of those pairs `wanted`
    /// says yes to one of.
    fn contacts(&self, wanted: &dyn Fn(BodyId) -> bool) -> Vec<Contact>;

    /// Pushes a moving body in the next step only: `force` through `point`, in world
    /// space, and `torque`. What is added between steps adds up. A body asleep is not
    /// woken by it. False if there is none, or it is fixed.
    fn add_force(&mut self, id: BodyId, force: [f32; 3], point: [f32; 3], torque: [f32; 3])
        -> bool;

    /// The centre of mass of the whole body a part is of.
    fn center_of_mass(&self, id: BodyId) -> Option<[f32; 3]>;

    /// How readily a body turns: the turning speed a torque of `axis` would add each
    /// second. Zero for a fixed one.
    fn turned_by(&self, id: BodyId, axis: [f32; 3]) -> [f32; 3];

    /// Adds a capsule, or replaces the body of that id with it, at rest.
    fn set_capsule(&mut self, id: BodyId, desc: &CapsuleDesc);

    /// Gives a body solids to carry besides its own, in place of those it had: each moves
    /// with it. They go with the body when it is removed or made again.
    fn set_limbs(&mut self, id: BodyId, limbs: &[LimbDesc]);

    /// Says whether a body's own shape collides. One that does not is seen by no query and
    /// still finds the [`ground`](Self::ground).
    fn set_collides(&mut self, id: BodyId, collides: bool);

    /// Gives a body of one shape a mass, spread through it, in place of its volume times
    /// its density.
    fn set_mass(&mut self, id: BodyId, mass: f32);

    /// Everyone who rides on a part: each adds to the mass of the body the part is in.
    /// Replaces those given before.
    fn set_riders(&mut self, riders: &[Rider]);

    /// Adds a fixed body made of the given surfaces of triangles, or replaces the body
    /// of that id with it. It never moves, meets what touches it from either side, lifts
    /// out what is sunk under a surface that faces up, and is seen by queries. A mesh with no triangle, or a corner index out of range, is left out;
    /// with none left there is no body. Bodies resting on what it replaces are woken.
    fn set_meshes(&mut self, id: BodyId, meshes: Vec<MeshDesc>);

    /// Gives a fixed body made of pieces, such as the chunks of a terrain, the
    /// surfaces of one piece, in place of those the piece had; the other pieces are
    /// left as they are. The surfaces are as for [`set_meshes`](Self::set_meshes),
    /// whose body is one piece. A body of that id that is not made of pieces is
    /// replaced, and one with no surface left in any piece is removed. Bodies resting
    /// on what is replaced are woken.
    fn set_piece(&mut self, id: BodyId, piece: [i32; 3], meshes: Vec<MeshDesc>) {
        let made = self.piece_maker()(meshes);
        self.put_piece(id, piece, made);
    }

    /// What makes the surfaces of a piece ready for [`put_piece`](Self::put_piece). That
    /// is most of the work of [`set_piece`](Self::set_piece) and needs no world, so it
    /// may be done on another thread.
    fn piece_maker(&self) -> fn(Vec<MeshDesc>) -> MadePiece;

    /// As [`set_piece`](Self::set_piece), with surfaces made ready by the
    /// [maker](Self::piece_maker).
    fn put_piece(&mut self, id: BodyId, piece: [i32; 3], made: MadePiece);

    /// Removes a body. False if there was none of that id.
    fn remove(&mut self, id: BodyId) -> bool;

    /// Whether there is a body of that id.
    fn contains(&self, id: BodyId) -> bool;

    /// How many bodies there are.
    fn len(&self) -> usize;

    /// Whether there are no bodies.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Advances the simulation by `dt` seconds. Does nothing for a `dt` that is not
    /// above zero.
    fn step(&mut self, dt: f32);

    /// Where a body is and how it is turned.
    fn transform(&self, id: BodyId) -> Option<CFrame>;

    /// Moves a body there at once, keeping its velocity; a fixed capsule moves there
    /// over the next step. False if there is none.
    fn set_transform(&mut self, id: BodyId, cframe: CFrame) -> bool;

    /// A body's velocity in studs per second.
    fn linear_velocity(&self, id: BodyId) -> Option<[f32; 3]>;

    /// Sets a body's velocity and wakes it. False if there is none, or it is fixed.
    fn set_linear_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool;

    /// How fast a body turns, about each axis of the world, in radians per second.
    fn angular_velocity(&self, id: BodyId) -> Option<[f32; 3]>;

    /// Sets how fast a body turns and wakes it. False if there is none, or it is fixed
    /// or cannot turn.
    fn set_angular_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool;

    /// Whether a body moves. A capsule held where it is put is [`Motion::Fixed`].
    fn motion(&self, id: BodyId) -> Option<Motion>;

    /// A moving body's mass: its volume times its density. `None` for a fixed one.
    fn mass(&self, id: BodyId) -> Option<f32>;

    /// Sets how much of the world's gravity pulls a body: 1 for all of it, 0 for none.
    /// A new body has 1. False if there is none, or it is fixed.
    fn set_gravity_scale(&mut self, id: BodyId, scale: f32) -> bool;

    /// Sets a steady push on a moving body, held at every step until it is set again:
    /// `force` through the body's position, in mass times studs per second squared,
    /// `torque` about that position, and `drag`, how fast its velocities fall away, per
    /// second. Zero for all three takes the push away. A body asleep is not woken by
    /// it. False if there is none, or it is fixed.
    fn set_push(&mut self, id: BodyId, force: [f32; 3], torque: [f32; 3], drag: f32) -> bool;

    /// Wakes a body that has come to rest, so that it is simulated again.
    fn wake(&mut self, id: BodyId);

    /// Whether the body has come to rest and is no longer simulated. A fixed body is
    /// never asleep.
    fn is_asleep(&self, id: BodyId) -> bool;

    /// The first body a ray hits within `max_distance` studs. `direction` need not be
    /// of length 1. `ignore` leaves one body out, such as the one casting the ray.
    fn cast_ray(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        ignore: Option<BodyId>,
    ) -> Option<RayHit>;

    /// As [`cast_ray`](Self::cast_ray), but meets one body made of surfaces alone, such as
    /// a terrain, and passes through all else.
    fn cast_ray_onto(
        &self,
        id: BodyId,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Option<RayHit>;

    /// What a body would land on if it dropped straight down by up to `max_distance`
    /// studs: its own shape swept downwards. A body is grounded when this gives a hit
    /// at a small distance with a normal that points mostly up.
    fn ground(&self, id: BodyId, max_distance: f32) -> Option<GroundHit>;

    /// What a body would meet if it were moved by `offset` and then along `direction`
    /// by up to `max_distance` studs: its own shape swept that way, passing through
    /// every body `skip` says yes to. `direction` need not be of length 1. A body it
    /// already touches is met at a distance of zero.
    fn sweep(
        &self,
        id: BodyId,
        offset: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: &dyn Fn(BodyId) -> bool,
    ) -> Option<GroundHit>;

    /// Whether a solid shares space with a body, or for a `within` above zero comes
    /// that near to it.
    fn is_near(&self, id: BodyId, form: &Form, within: f32) -> bool;

    /// Where a solid first meets a body on its way along `direction`, of length 1, for
    /// `reach` studs, or comes within `margin` of it. `None` if it starts there.
    fn meets(
        &self,
        id: BodyId,
        form: &Form,
        direction: [f32; 3],
        reach: f32,
        margin: f32,
    ) -> Option<RayHit>;
}
