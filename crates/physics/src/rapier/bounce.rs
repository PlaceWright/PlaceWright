//! How what struck in a step bounces apart, in place of the engine's own way.

use super::surfaces::{elasticity, friction};
use super::*;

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
