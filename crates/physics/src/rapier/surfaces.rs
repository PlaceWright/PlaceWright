//! How two surfaces that touch rub, bounce and carry each other along, in place of the
//! engine's own ways.

use super::*;

/// The collider with the surface's density and friction. It carries the surface's
/// elasticity and both weights for [`RapierWorld::bounce`] and [`Weighted`], and has
/// no elasticity the engine knows of. Where the friction weight is not 1 it asks for
/// [`Weighted`], which the engine's own mean cannot stand in for. A cylinder always
/// asks for it, to have its contacts put [under its axis](under_axis).
pub(super) fn with_surface(collider: ColliderBuilder, surface: &Surface) -> ColliderBuilder {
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
pub(super) fn needs_weighing(collider: &Collider) -> bool {
    unpack(collider.user_data)[0] != 1.0 || collider.shape().as_cylinder().is_some()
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
pub(super) fn friction(one: &Collider, two: &Collider) -> f32 {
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
pub(super) fn elasticity(one: &Collider, two: &Collider) -> f32 {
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
pub(super) struct Weighted<'a> {
    pub(super) by_collider: &'a BTreeMap<(u32, u32), BodyId>,
    pub(super) passing: &'a BTreeSet<(BodyId, BodyId)>,
    /// How the surfaces of fixed bodies move, about their centres.
    pub(super) belts: &'a BTreeMap<BodyId, [Vector; 2]>,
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
                    contact.tangent_velocity += moves * sign;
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
pub(super) const SIDE_LEAN: f32 = 0.2;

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
