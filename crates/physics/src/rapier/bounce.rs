//! How what struck in a step bounces apart, in place of the engine's own way.

use super::surfaces::{elasticity, friction, SIDE_LEAN};
use super::*;

/// The speed, in studs a second, two surfaces must close at to bounce apart. Below
/// it they have met to rest.
const BOUNCE_SPEED: f32 = 3.0;

/// How much further apart than the nearest, in studs, a point of a contact may have
/// been and still count as part of what struck.
const STRUCK_TOGETHER: f32 = 0.05;

/// How far apart, in studs, two points of a contact must be to be an edge and not a
/// corner.
const EDGE: f32 = 0.1;

/// How often the pushes of bounces that bear on each other are gone over, at most, and
/// the change of speed, in studs a second, below which they agree.
const ROUNDS: usize = 20;
const AGREED: f32 = 0.01;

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
    /// Whether a cylinder struck along its [round side](lying).
    lying: bool,
    /// Whether an edge struck something that does not move.
    edge: bool,
    /// The pair's friction.
    friction: f32,
}

impl RapierWorld {
    /// Bounces apart the surfaces that struck in the step just made: each pair parts
    /// at its elasticity times the speed it closed at, by one push through the
    /// middle of what struck. The engine's own bounce pushes at each point of a
    /// contact in turn, once, which leaves a block that landed flat turning.
    pub(super) fn bounce(&mut self) {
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
                let (mut point, flat) = nearest_within(&struck, self.lighter(bodies), normal);
                let along = lying(one, two, normal, &struck);
                if let Some(along) = along {
                    point = along;
                }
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
                        lying: along.is_some(),
                        edge: self.one_stands(bodies)
                            && struck.iter().any(|p| (*p - struck[0]).length() > EDGE),
                        friction: friction(one, two),
                    });
                }
            }
        }
        for bounce in &bounces {
            if bounce.flat || bounce.lying || bounce.edge {
                self.as_before(bounce);
            }
        }
        let pushes = self.part_together(&bounces);
        for (bounce, pushed) in bounces.iter().zip(pushes) {
            if pushed <= 0.0 {
                continue;
            }
            if bounce.lying || (!bounce.flat && bounce.edge) {
                self.grip(bounce, pushed);
            } else if bounce.flat {
                self.rub(bounce, pushed);
            }
        }
    }

    /// Pushes bodies apart until every pair parts at its speed or faster, going over
    /// them until they agree: two wheels of one axle that land together leave it level,
    /// where one push after the other would turn it. Returns the push of each.
    fn part_together(&mut self, bounces: &[Bounce]) -> Vec<f32> {
        let yielding: Vec<f32> = bounces.iter().map(|b| self.yielding(b)).collect();
        let mut pushes = vec![0.0f32; bounces.len()];
        for _ in 0..ROUNDS {
            let mut most = 0.0f32;
            for ((bounce, yielding), pushed) in bounces.iter().zip(&yielding).zip(&mut pushes) {
                if *yielding <= 0.0 {
                    continue;
                }
                let short = bounce.parting - self.parting(bounce);
                let wanted = (*pushed + short / yielding).max(0.0);
                let more = wanted - *pushed;
                if more != 0.0 {
                    self.push(bounce, more);
                    *pushed = wanted;
                    most = most.max(more.abs() * yielding);
                }
            }
            if most < AGREED {
                break;
            }
        }
        pushes
    }

    /// How fast a bounce's surfaces part for a push of one unit.
    fn yielding(&self, bounce: &Bounce) -> f32 {
        let bodies = bounce.bodies.into_iter().flatten();
        bodies
            .filter_map(|handle| self.world.bodies.get(handle))
            .filter(|body| body.is_dynamic())
            .map(|body| {
                let lever = (bounce.point - body.center_of_mass()).cross(bounce.normal);
                let turned = body.mass_properties().effective_world_inv_inertia * lever;
                1.0 / body.mass() + lever.dot(turned)
            })
            .sum()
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

    /// Slows how what struck slides across the surface, at the point the blow went
    /// through, by no more than friction takes in a blow of that push.
    fn grip(&mut self, bounce: &Bounce, pushed: f32) {
        let mut apart = Vector::ZERO;
        let mut yielding = 0.0;
        for (body, sign) in [(bounce.bodies[0], -1.0), (bounce.bodies[1], 1.0)] {
            let Some(body) = body.and_then(|handle| self.world.bodies.get(handle)) else {
                continue;
            };
            apart += body.velocity_at_point(bounce.point) * sign;
        }
        let across = apart - bounce.normal * apart.dot(bounce.normal);
        let Some(way) = across.try_normalize() else {
            return;
        };
        for body in bounce.bodies {
            let body = body.and_then(|handle| self.world.bodies.get(handle));
            let Some(body) = body.filter(|body| body.is_dynamic()) else {
                continue;
            };
            let lever = (bounce.point - body.center_of_mass()).cross(way);
            let turned = body.mass_properties().effective_world_inv_inertia * lever;
            yielding += 1.0 / body.mass() + lever.dot(turned);
        }
        if yielding <= 0.0 {
            return;
        }
        let impulse = way * (bounce.friction * pushed).min(across.length() / yielding);
        for (body, sign) in [(bounce.bodies[0], 1.0), (bounce.bodies[1], -1.0)] {
            if let Some(body) = body.and_then(|handle| self.world.bodies.get_mut(handle)) {
                if body.is_dynamic() {
                    body.apply_impulse_at_point(impulse * sign, bounce.point, true);
                }
            }
        }
    }

    /// Whether one of two bodies does not move.
    fn one_stands(&self, bodies: [Option<RigidBodyHandle>; 2]) -> bool {
        !bodies.into_iter().all(|handle| {
            handle
                .and_then(|handle| self.world.bodies.get(handle))
                .is_some_and(|body| body.is_dynamic())
        })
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
    pub(super) fn was_moving(&self, body: Option<RigidBodyHandle>, point: Vector) -> Vector {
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

/// How far apart, along a cylinder's axis and as a part of its length, the points of a
/// contact must be for it to have struck along its side.
const LYING: f32 = 0.5;

/// Where a blow goes through a cylinder that struck along its round side: not its
/// middle but a point nearer the middle of the other body, by as much of half its
/// length as it is off that middle for the other's own half length. Studio's record has
/// it: cylinders dropped level in a row on one wide floor tip the more the further each
/// is from the floor's middle, and towards it, and one that rolls into a wall is
/// turned the same way. `None` for any other blow.
fn lying(one: &Collider, two: &Collider, normal: Vector, struck: &[Vector]) -> Option<Vector> {
    let side = |round: &Collider, other: &Collider| {
        let cylinder = round.shape().as_cylinder()?;
        let pose = round.position();
        let axis = pose.rotation * Vector::Y;
        if other.shape().as_ball().is_some() || axis.dot(normal).abs() > SIDE_LEAN {
            return None;
        }
        let spots = || struck.iter().map(|p| (*p - pose.translation).dot(axis));
        let from = spots().fold(f32::INFINITY, f32::min);
        let to = spots().fold(f32::NEG_INFINITY, f32::max);
        if to - from < LYING * 2.0 * cylinder.half_height {
            return None;
        }
        let near = struck.iter().copied().sum::<Vector>() / struck.len() as f32;
        let level = near - axis * (near - pose.translation).dot(axis);
        let place = other.position();
        let box_of = other.shape().compute_local_aabb();
        let middle = place * box_of.center();
        let own = place.rotation.inverse() * axis;
        let half = box_of.half_extents().dot(own.abs());
        let off = (middle - pose.translation).dot(axis);
        let share = off / (half + cylinder.half_height);
        let shift = (share * cylinder.half_height).clamp(from, to);
        Some(level + axis * shift)
    };
    side(one, two).or_else(|| side(two, one))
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
