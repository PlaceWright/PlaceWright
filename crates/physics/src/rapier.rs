//! The physics interface over Rapier. No Rapier type leaves this module.

use std::collections::BTreeMap;

use placewright_core::part::PartShape;
use placewright_core::value::CFrame;
use rapier3d::math::{Matrix, Pose, Rotation, Vector};
use rapier3d::parry::query::ShapeCastOptions;
use rapier3d::prelude::{
    ActiveHooks, CoefficientCombineRule, Collider, ColliderBuilder, ColliderHandle,
    ContactModificationContext, LockedAxes, PairFilterContext, PhysicsHooks, QueryFilter, Ray,
    RigidBodyBuilder, RigidBodyHandle, SolverFlags,
};

use crate::world::{
    BodyId, BoxDesc, CapsuleDesc, GroundHit, Motion, PhysicsWorld, RayHit, Surface,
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
    collider: ColliderHandle,
}

/// A [`PhysicsWorld`] simulated by Rapier.
pub struct RapierWorld {
    world: rapier3d::pipeline::PhysicsWorld,
    bodies: BTreeMap<BodyId, Entry>,
    by_collider: BTreeMap<(u32, u32), BodyId>,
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
        }
    }

    fn insert(&mut self, id: BodyId, body: RigidBodyBuilder, collider: Collider) {
        let (body, collider) = self.world.insert(body, collider);
        self.by_collider.insert(collider.into_raw_parts(), id);
        self.bodies.insert(id, Entry { body, collider });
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

/// The collider with the surface's density, friction and elasticity. Where a weight
/// is not 1 the collider also carries both weights and asks for [`Weighted`], which
/// the engine's own mean cannot stand in for.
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
        .restitution(or(surface.elasticity, 0.0).clamp(0.0, 1.0))
        .user_data(pack(weights));
    if weights == [1.0, 1.0] {
        collider
    } else {
        collider.active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS)
    }
}

/// A collider's friction weight and elasticity weight, as the number it carries.
fn pack([friction, elasticity]: [f32; 2]) -> u128 {
    u128::from(friction.to_bits()) | (u128::from(elasticity.to_bits()) << 32)
}

fn unpack(data: u128) -> [f32; 2] {
    [
        f32::from_bits(data as u32),
        f32::from_bits((data >> 32) as u32),
    ]
}

/// Gives each touching pair the mean of the two frictions and of the two
/// elasticities, each counted by its weight. A pair with a capsule keeps the lower.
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
        if one.friction_combine_rule() != CoefficientCombineRule::Average
            || two.friction_combine_rule() != CoefficientCombineRule::Average
        {
            return;
        }
        let ([friction1, elasticity1], [friction2, elasticity2]) =
            (unpack(one.user_data), unpack(two.user_data));
        let mean = |a: f32, weight_a: f32, b: f32, weight_b: f32| {
            let total = weight_a + weight_b;
            if total > 0.0 {
                (a * weight_a + b * weight_b) / total
            } else {
                (a + b) * 0.5
            }
        };
        let friction = mean(one.friction(), friction1, two.friction(), friction2);
        let restitution = mean(
            one.restitution(),
            elasticity1,
            two.restitution(),
            elasticity2,
        );
        if let Some(manifold) = context.rigid_mut() {
            *manifold.friction = friction;
            *manifold.restitution = restitution;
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

    fn remove(&mut self, id: BodyId) -> bool {
        let Some(entry) = self.bodies.remove(&id) else {
            return false;
        };
        self.by_collider.remove(&entry.collider.into_raw_parts());
        // Removing the collider first wakes whatever rested on it.
        self.world.remove_collider(entry.collider);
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
        self.world.step_with_events(&Weighted, &());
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
        let collider = self.world.colliders.get(entry.collider)?;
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
        let collider = self.world.colliders.get(entry.collider)?;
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
