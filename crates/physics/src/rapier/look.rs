//! What the world is asked: rays, sweeps and contacts.

use rapier3d::parry::shape::{Capsule, Shape};

use super::*;

/// How far above itself, in studs, a body's downward sweep starts.
const GROUND_LIFT: f32 = 0.1;

/// The upward part of a normal below which a body the ground sweep touches at once
/// is beside the swept body rather than under it.
const SIDE_NORMAL: f32 = 0.3;

/// The upward part of a normal from which a body the ground sweep touches at once is taken
/// for ground without a second look.
const LEVEL_NORMAL: f32 = 0.95;

/// How much thinner, in studs, a capsule is swept to tell what it stands on from what it
/// slides along.
const THINNER: f32 = 0.05;

/// The upward part of the normal of the steepest floor the thinner capsule is followed
/// down to.
const STEEPEST: f32 = 0.05;

/// The most bodies the ground sweep looks past.
const MOST_BESIDE: usize = 8;

impl RapierWorld {
    /// The filter every query uses: only bodies that collide, less the one ignored and
    /// those its collision group passes through.
    pub(super) fn filter(&self, ignore: Option<BodyId>) -> QueryFilter<'_> {
        let filter = QueryFilter::default().exclude_sensors();
        match ignore.and_then(|id| self.bodies.get(&id)) {
            Some(entry) => filter
                .exclude_rigid_body(entry.body)
                .groups(self.interaction(entry.group)),
            None => filter,
        }
    }

    pub(super) fn contacts(&self, wanted: &dyn Fn(BodyId) -> bool) -> Vec<Contact> {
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

    pub(super) fn cast_ray(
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

    pub(super) fn cast_ray_onto(
        &self,
        id: BodyId,
        origin: [f32; 3],
        direction: [f32; 3],
        max_distance: f32,
    ) -> Option<RayHit> {
        if !finite(origin) || !finite(direction) || max_distance.is_nan() {
            return None;
        }
        let along = Way {
            origin: vector(origin),
            way: vector(direction).try_normalize()?,
            reach: max_distance.max(0.0),
        };
        let own = |collider| self.id_of(collider) == Some(id);
        let (_, hit) = self.first_ground(along, true, own)?;
        Some(RayHit {
            body: id,
            distance: hit.time_of_impact,
            point: array(along.origin + along.way * hit.time_of_impact),
            normal: array(hit.normal),
        })
    }

    /// Where a collider is. The place it keeps itself is that of the last step: one whose
    /// body was put elsewhere since is still at the old one by that.
    fn place_of(&self, collider: &Collider) -> Pose {
        collider
            .parent()
            .and_then(|body| self.world.bodies.get(body))
            .zip(collider.position_wrt_parent())
            .map_or(*collider.position(), |(body, at)| *body.position() * *at)
    }

    /// What is under a body, straight down.
    pub(super) fn ground(&self, id: BodyId, max_distance: f32) -> Option<GroundHit> {
        let entry = self.bodies.get(&id)?;
        let collider = self.world.colliders.get(entry.collider?)?;
        // A body at rest sinks a hair into what it rests on, and a sweep that starts
        // inside a shape is unreliable. Start a little higher and take that off again.
        let mut start = self.place_of(collider);
        start.translation.y += GROUND_LIFT;
        let reach = max_distance.max(0.0) + GROUND_LIFT;
        let thin = thinner(collider.shape());
        // A body the capsule already presses on from the side, such as another
        // character it walks into, is not under it: the sweep looks past it.
        let mut beside: Vec<ColliderHandle> = Vec::new();
        loop {
            let past = |handle: ColliderHandle, _: &Collider| !beside.contains(&handle);
            let down = |shape: &dyn Shape, reach: f32| {
                let options = ShapeCastOptions {
                    max_time_of_impact: reach,
                    target_distance: 0.0,
                    stop_at_penetration: true,
                    compute_impact_geometry_on_penetration: true,
                };
                let filter = self.filter(Some(id)).predicate(&past);
                let way = Vector::new(0.0, -1.0, 0.0);
                let (other, hit) = self.world.cast_shape(&start, way, shape, options, filter)?;
                Some((other, hit.time_of_impact, hit.normal1))
            };
            let (mut other, mut far, mut normal) = down(collider.shape(), reach)?;
            // Where two shapes only just touch, the normal found can lean any way, and a
            // wall the capsule slides along would pass for a steep floor, or hide the floor
            // below it. A slightly thinner capsule touches no such wall.
            if let Some(thin) = thin.as_ref().filter(|_| normal.y < LEVEL_NORMAL) {
                let (under, later, upright) = down(thin, reach + THINNER / STEEPEST)?;
                let as_far = (later - THINNER / upright.y.max(STEEPEST)).max(0.0);
                // Over an edge it is never farther than it seemed: there the first is right.
                if under != other || as_far - far > THINNER {
                    if as_far > reach {
                        return None;
                    }
                    (other, far, normal) = (under, as_far, upright);
                }
            }
            if far <= GROUND_LIFT && normal.y < SIDE_NORMAL && beside.len() < MOST_BESIDE {
                beside.push(other);
                continue;
            }
            return Some(GroundHit {
                body: self.id_of(other)?,
                distance: (far - GROUND_LIFT).max(0.0),
                normal: array(normal),
            });
        }
    }

    pub(super) fn sweep(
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
        let mut start = self.place_of(collider);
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

    pub(super) fn is_near(&self, id: BodyId, form: &Form, within: f32) -> bool {
        self.colliders_of(id).into_iter().any(|handle| {
            self.world.colliders.get(handle).is_some_and(|collider| {
                shares_space(
                    &*form.shape,
                    &form.at,
                    collider.shape(),
                    &self.place_of(collider),
                    within,
                )
            })
        })
    }

    pub(super) fn meets(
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
            let hit = sweep_onto(&swept, collider.shape(), &self.place_of(collider), short);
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

/// A capsule [`THINNER`] than another.
fn thinner(shape: &dyn Shape) -> Option<Capsule> {
    let mut capsule = *shape.as_capsule()?;
    capsule.radius -= THINNER;
    (capsule.radius > 0.0).then_some(capsule)
}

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
