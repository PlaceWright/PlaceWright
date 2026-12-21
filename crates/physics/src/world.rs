//! The physics interface. Nothing here names the engine behind it.

use placewright_core::part::PartShape;
use placewright_core::value::CFrame;
use placewright_core::InstanceId;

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

    /// Adds a capsule, or replaces the body of that id with it, at rest.
    fn set_capsule(&mut self, id: BodyId, desc: &CapsuleDesc);

    /// Adds a fixed body made of the given surfaces of triangles, or replaces the body
    /// of that id with it. It never moves, is solid on both sides, and is seen by
    /// queries. A mesh with no triangle, or a corner index out of range, is left out;
    /// with none left there is no body. Bodies resting on what it replaces are woken.
    fn set_meshes(&mut self, id: BodyId, meshes: Vec<MeshDesc>);

    /// Gives a fixed body made of pieces, such as the chunks of a terrain, the
    /// surfaces of one piece, in place of those the piece had; the other pieces are
    /// left as they are. The surfaces are as for [`set_meshes`](Self::set_meshes),
    /// whose body is one piece. A body of that id that is not made of pieces is
    /// replaced, and one with no surface left in any piece is removed. Bodies resting
    /// on what is replaced are woken.
    fn set_piece(&mut self, id: BodyId, piece: [i32; 3], meshes: Vec<MeshDesc>);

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

    /// As [`cast_ray`](Self::cast_ray), but leaves out every body `skip` says yes to,
    /// so the ray passes through them to what is behind.
    fn cast_ray_where(
        &self,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
        skip: &dyn Fn(BodyId) -> bool,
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
}
