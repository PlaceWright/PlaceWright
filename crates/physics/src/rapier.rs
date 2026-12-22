//! The physics interface over Rapier. No Rapier type leaves this module.

use std::collections::BTreeMap;

use placewright_core::part::PartShape;
use placewright_core::value::CFrame;
use rapier3d::math::{Matrix, Pose, Rotation, Vector};
use rapier3d::parry::query::ShapeCastOptions;
use rapier3d::prelude::{
    ActiveHooks, CoefficientCombineRule, Collider, ColliderBuilder, ColliderHandle,
    ContactModificationContext, LockedAxes, MassProperties, PairContacts, PairFilterContext,
    PhysicsHooks, QueryFilter, Ray, RigidBodyBuilder, RigidBodyHandle, SolverFlags,
};

use crate::world::{
    BodyId, BoxDesc, CapsuleDesc, GroundHit, MeshDesc, Motion, PhysicsWorld, RayHit, Surface,
};

/// Studs in a metre, from the published size of a stud (0.28 m). The engine's
/// tolerances are stated in metres and scale by this.
const STUDS_PER_METRE: f32 = 1.0 / 0.28;

/// The smallest half extent a shape is given, in studs. Keeps a zero or negative size
/// from making a degenerate shape.
const MIN_HALF_EXTENT: f32 = 0.0005;

/// How far above itself, in studs, a body's downward sweep starts.
const GROUND_LIFT: f32 = 0.1;

/// The upward part of a normal below which a body the ground sweep touches at once
/// is beside the swept body rather than under it.
const SIDE_NORMAL: f32 = 0.3;

/// The most bodies the ground sweep looks past.
const MOST_BESIDE: usize = 8;

/// The gravity of a new world, in studs per second squared: the default of
/// `Workspace.Gravity`.
const DEFAULT_GRAVITY: f32 = 196.2;

struct Entry {
    body: RigidBodyHandle,
    /// The collider of a body of one shape; none for one made of pieces.
    collider: Option<ColliderHandle>,
    /// The colliders of a body made of surfaces of triangles, such as terrain, by
    /// piece.
    pieces: BTreeMap<[i32; 3], Vec<ColliderHandle>>,
}

/// A [`PhysicsWorld`] simulated by Rapier.
pub struct RapierWorld {
    world: rapier3d::pipeline::PhysicsWorld,
    bodies: BTreeMap<BodyId, Entry>,
    by_collider: BTreeMap<(u32, u32), BodyId>,
    /// Each body's linear and angular velocity as the step began, by the index of
    /// its handle. Kept between steps only to save making it again.
    before: Vec<[Vector; 2]>,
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
        world.gravity = Vector::new(0.0, -DEFAULT_GRAVITY, 0.0);
        RapierWorld {
            world,
            bodies: BTreeMap::new(),
            by_collider: BTreeMap::new(),
            before: Vec::new(),
        }
    }

    fn insert(&mut self, id: BodyId, body: RigidBodyBuilder, collider: Collider) {
        let (body, collider) = self.world.insert(body, collider);
        self.by_collider.insert(collider.into_raw_parts(), id);
        self.bodies.insert(
            id,
            Entry {
                body,
                collider: Some(collider),
                pieces: BTreeMap::new(),
            },
        );
    }

    fn id_of(&self, collider: ColliderHandle) -> Option<BodyId> {
        self.by_collider.get(&collider.into_raw_parts()).copied()
    }

    /// The filter every query uses: only bodies that collide, less the one ignored.
    fn filter(&self, ignore: Option<BodyId>) -> QueryFilter<'_> {
        let filter = QueryFilter::default().exclude_sensors();
        match ignore.and_then(|id| self.bodies.get(&id)) {
            Some(entry) => filter.exclude_rigid_body(entry.body),
            None => filter,
        }
    }
}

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

fn vector(v: [f32; 3]) -> Vector {
    Vector::new(v[0], v[1], v[2])
}

fn array(v: Vector) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn finite(v: [f32; 3]) -> bool {
    v.iter().all(|n| n.is_finite())
}

fn pose(cframe: &CFrame) -> Pose {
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

fn cframe(pose: &Pose) -> CFrame {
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

/// The collider of a part's solid, from its half extents.
fn solid(shape: PartShape, [x, y, z]: [f32; 3]) -> ColliderBuilder {
    let hull = |points: &[[f32; 3]]| {
        let points: Vec<Vector> = points
            .iter()
            .map(|p| Vector::new(p[0] * x, p[1] * y, p[2] * z))
            .collect();
        ColliderBuilder::convex_hull(&points).unwrap_or_else(|| ColliderBuilder::cuboid(x, y, z))
    };
    match shape {
        PartShape::Block => ColliderBuilder::cuboid(x, y, z),
        PartShape::Ball => ColliderBuilder::ball(x),
        // The engine's cylinder is round about its Y axis; a part's is about X.
        PartShape::Cylinder => ColliderBuilder::cylinder(x, y).rotation(Vector::new(
            0.0,
            0.0,
            std::f32::consts::FRAC_PI_2,
        )),
        PartShape::Wedge => hull(&[
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [-1.0, 1.0, 1.0],
            [1.0, 1.0, 1.0],
        ]),
        PartShape::CornerWedge => hull(&[
            [-1.0, -1.0, -1.0],
            [1.0, -1.0, -1.0],
            [-1.0, -1.0, 1.0],
            [1.0, -1.0, 1.0],
            [1.0, 1.0, -1.0],
        ]),
    }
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
struct Weighted;

impl PhysicsHooks for Weighted {
    fn filter_contact_pair(&self, _: &PairFilterContext) -> Option<SolverFlags> {
        Some(SolverFlags::default())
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
        let velocities = self
            .bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get(entry.body))
            .filter(|body| body.is_dynamic())
            .map(|body| (body.linvel(), body.angvel()));
        self.remove(id);
        if !valid(&desc.cframe) {
            return;
        }
        let half = |n: f32| {
            if n.is_finite() {
                (n * 0.5).max(MIN_HALF_EXTENT)
            } else {
                MIN_HALF_EXTENT
            }
        };
        let [x, y, z] = desc.shape.extent(desc.size).map(half);
        let collider = with_surface(solid(desc.shape, [x, y, z]), &desc.surface)
            .sensor(!desc.collides)
            .build();
        let mut body = match desc.motion {
            Motion::Fixed => RigidBodyBuilder::fixed(),
            Motion::Dynamic => RigidBodyBuilder::dynamic(),
        }
        .pose(pose(&desc.cframe));
        if let (Motion::Dynamic, Some((linear, angular))) = (desc.motion, velocities) {
            body = body.linvel(linear).angvel(angular);
        }
        self.insert(id, body, collider);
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
                        collider: None,
                        pieces: BTreeMap::new(),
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
        self.world.remove_body(entry.body);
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
        self.before.clear();
        for (handle, body) in self.world.bodies.iter() {
            let index = handle.into_raw_parts().0 as usize;
            if self.before.len() <= index {
                self.before.resize(index + 1, [Vector::ZERO; 2]);
            }
            self.before[index] = [body.linvel(), body.angvel()];
        }
        self.world.step_with_events(&Weighted, &());
        self.bounce();
    }

    fn transform(&self, id: BodyId) -> Option<CFrame> {
        let body = self.world.bodies.get(self.bodies.get(&id)?.body)?;
        Some(cframe(body.position()))
    }

    fn set_transform(&mut self, id: BodyId, cframe: CFrame) -> bool {
        if !valid(&cframe) {
            return false;
        }
        let Some(body) = self
            .bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get_mut(entry.body))
        else {
            return false;
        };
        if body.is_kinematic() {
            // Moved over the step, so what it meets is pushed as by a moving body.
            body.set_next_kinematic_position(pose(&cframe));
        } else {
            body.set_position(pose(&cframe), true);
        }
        true
    }

    fn linear_velocity(&self, id: BodyId) -> Option<[f32; 3]> {
        let body = self.world.bodies.get(self.bodies.get(&id)?.body)?;
        Some(array(body.linvel()))
    }

    fn set_linear_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool {
        if !finite(velocity) {
            return false;
        }
        let Some(body) = self
            .bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get_mut(entry.body))
        else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        body.set_linvel(vector(velocity), true);
        true
    }

    fn angular_velocity(&self, id: BodyId) -> Option<[f32; 3]> {
        let body = self.world.bodies.get(self.bodies.get(&id)?.body)?;
        Some(array(body.angvel()))
    }

    fn set_angular_velocity(&mut self, id: BodyId, velocity: [f32; 3]) -> bool {
        if !finite(velocity) {
            return false;
        }
        let Some(body) = self
            .bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get_mut(entry.body))
        else {
            return false;
        };
        if !body.is_dynamic() || body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
            return false;
        }
        body.set_angvel(vector(velocity), true);
        true
    }

    fn motion(&self, id: BodyId) -> Option<Motion> {
        let body = self.world.bodies.get(self.bodies.get(&id)?.body)?;
        Some(if body.is_dynamic() {
            Motion::Dynamic
        } else {
            Motion::Fixed
        })
    }

    fn mass(&self, id: BodyId) -> Option<f32> {
        let body = self.world.bodies.get(self.bodies.get(&id)?.body)?;
        body.is_dynamic().then(|| body.mass())
    }

    fn set_gravity_scale(&mut self, id: BodyId, scale: f32) -> bool {
        if !scale.is_finite() {
            return false;
        }
        let Some(body) = self
            .bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get_mut(entry.body))
        else {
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
        let Some(body) = self
            .bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get_mut(entry.body))
        else {
            return false;
        };
        if !body.is_dynamic() {
            return false;
        }
        // Rapier pushes through the centre of mass: the turn a force through the
        // position gives about it is added.
        let force = vector(force);
        let lever = body.translation() - body.center_of_mass();
        let torque = vector(torque) + lever.cross(force);
        body.reset_forces(false);
        body.reset_torques(false);
        body.add_force(force, false);
        if !body.locked_axes().contains(LockedAxes::ROTATION_LOCKED) {
            body.add_torque(torque, false);
        }
        // Rapier takes damping out each step without overshooting, however large.
        let drag = drag.max(0.0);
        body.set_linear_damping(drag);
        body.set_angular_damping(drag);
        true
    }

    fn wake(&mut self, id: BodyId) {
        if let Some(body) = self
            .bodies
            .get(&id)
            .and_then(|entry| self.world.bodies.get_mut(entry.body))
        {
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
