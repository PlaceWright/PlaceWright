//! Finding parts: along a ray, along the way a shape is swept, and in a place.

use placewright_core::collision::CollisionGroups;
use placewright_core::InstanceId;
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::bounding_volume::{Aabb, BoundingVolume};
use rapier3d::parry::partitioning::BvhNode;
use rapier3d::parry::query::{self, Ray, RayCast, ShapeCastOptions};
use rapier3d::parry::shape::{Cuboid, Shape, SharedShape};

use super::{Solid, Solids};
use crate::rapier::pose;

/// How deep two solids must reach into each other to count as overlapping, in studs:
/// two that only touch, as a stack does, sink a little into each other and do not.
const OVERLAP: f32 = 5.0e-3;

/// How many places along its way a shape that grows is tried at, and how many times
/// the place it first meets something is halved in on.
const GROWING_STEPS: u32 = 96;
const HALVINGS: u32 = 14;

/// What a query looks at, and what it passes by.
pub(crate) struct Sieve<'a> {
    /// Says yes for a part to pass by.
    pub(crate) skip: &'a dyn Fn(InstanceId) -> bool,
    /// The collision group it asks as; `None` to ask as every group.
    pub(crate) group: Option<u8>,
    /// Whether a part's `CanCollide` says it is seen, and not its `CanQuery`.
    pub(crate) by_can_collide: bool,
}

impl Sieve<'_> {
    fn takes(&self, solid: &Solid, groups: &CollisionGroups) -> bool {
        let desc = &solid.part.desc;
        let seen = if self.by_can_collide {
            desc.collides
        } else {
            // `CanQuery` counts only for a part that does not collide.
            desc.collides || solid.part.queries
        };
        let met = match (self.group, desc.group) {
            (Some(one), Some(two)) => groups.collide(one, two),
            _ => true,
        };
        seen && met && !(self.skip)(solid.id)
    }
}

/// What a ray or a shape met.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Met {
    pub(crate) part: InstanceId,
    pub(crate) distance: f32,
    pub(crate) point: Vector,
    pub(crate) normal: Vector,
}

/// A shape on its way through the world.
pub(crate) struct Swept<'a> {
    pub(crate) shape: &'a dyn Shape,
    pub(crate) at: Pose,
    /// Of length 1.
    pub(crate) way: Vector,
    pub(crate) reach: f32,
    /// How near counts as meeting.
    pub(crate) margin: f32,
}

impl Swept<'_> {
    /// Where the shape is at a share of its way.
    pub(crate) fn placed(&self, share: f32) -> Pose {
        let mut at = self.at;
        at.translation += self.way * (self.reach * share);
        at
    }
}

/// The share of a way, up to `end`, at which something that changes on it first meets
/// something, and one just before that at which it does not yet.
pub(crate) fn first_meeting(end: f32, meets: &dyn Fn(f32) -> bool) -> Option<[f32; 2]> {
    let steps = (1..=GROWING_STEPS).map(|step| end * step as f32 / GROWING_STEPS as f32);
    let mut clear = 0.0;
    for mut share in steps {
        if !meets(share) {
            clear = share;
            continue;
        }
        for _ in 0..HALVINGS {
            let middle = (clear + share) / 2.0;
            if meets(middle) {
                share = middle;
            } else {
                clear = middle;
            }
        }
        return Some([clear, share]);
    }
    None
}

impl Solids {
    /// The first part a ray meets. It passes through a part it starts in.
    pub(crate) fn cast_ray(
        &self,
        origin: Vector,
        way: Vector,
        reach: f32,
        sieve: &Sieve,
    ) -> Option<Met> {
        let ray = Ray::new(origin, way);
        let best = self.tree.find_best(
            reach,
            |node: &BvhNode, best| node.cast_ray(&ray, best),
            |slot, best| {
                let solid = self.slots.get(slot as usize)?.as_ref()?;
                if !sieve.takes(solid, &self.groups) {
                    return None;
                }
                let hit = solid
                    .shape
                    .cast_ray_and_get_normal(&solid.at, &ray, best, false)?;
                // The far side of a part, met from within.
                let within = hit.time_of_impact <= 0.0 || hit.normal.dot(way) > 0.0;
                let within = within || solid.shape.contains_point(&solid.at, origin);
                (!within).then_some((hit.time_of_impact, (solid.id, hit.normal)))
            },
        );
        let (_, (distance, (part, normal))) = best?;
        Some(Met {
            part,
            distance,
            point: origin + way * distance,
            normal,
        })
    }

    /// The first part a swept shape meets. It passes through those it starts in.
    pub(crate) fn cast_shape(&self, swept: &Swept, sieve: &Sieve) -> Option<Met> {
        let bounds = swept.shape.compute_aabb(&swept.at);
        let half = bounds.half_extents() + Vector::splat(swept.margin);
        let ray = Ray::new(bounds.center(), swept.way);
        let best = self.tree.find_best(
            swept.reach,
            |node: &BvhNode, best| {
                let node = node.aabb();
                let grown = Aabb::new(node.mins - half, node.maxs + half);
                grown.cast_local_ray(&ray, best, true).unwrap_or(f32::MAX)
            },
            |slot, best| {
                let solid = self.slots.get(slot as usize)?.as_ref()?;
                if !sieve.takes(solid, &self.groups) {
                    return None;
                }
                let met = sweep_onto(swept, &*solid.shape, &solid.at, best)?;
                Some((met.0, (solid.id, met.1, met.2)))
            },
        );
        let (_, (distance, (part, point, normal))) = best?;
        Some(Met {
            part,
            distance,
            point,
            normal,
        })
    }

    /// As [`cast_shape`](Self::cast_shape), for a shape that grows on its way: `sized`
    /// gives it at a share of the way, 0 to 1. Found by trying places along the way.
    pub(crate) fn cast_growing(
        &self,
        swept: &Swept,
        sized: &dyn Fn(f32) -> SharedShape,
        sieve: &Sieve,
    ) -> Option<Met> {
        let place = |share: f32| swept.placed(share);
        let (first, last) = (sized(0.0), sized(1.0));
        let all = first
            .compute_aabb(&place(0.0))
            .merged(&last.compute_aabb(&place(1.0)))
            .merged(&first.compute_aabb(&place(1.0)))
            .loosened(swept.margin);
        let mut near: Vec<&Solid> = self
            .tree
            .leaves(|node: &BvhNode| node.aabb().intersects(&all))
            .filter_map(|slot| self.slots.get(slot as usize)?.as_ref())
            .filter(|solid| sieve.takes(solid, &self.groups))
            .collect();
        let meets =
            |solid: &Solid, share: f32| within(&*sized(share), &place(share), solid, swept.margin);
        near.retain(|solid| !meets(solid, 0.0));
        let any = |share: f32| near.iter().any(|solid| meets(solid, share));
        let [clear, share] = first_meeting(1.0, &any)?;
        let solid = near.iter().find(|solid| meets(solid, share))?;
        let contact = query::contact(
            &solid.at,
            &*solid.shape,
            &place(clear),
            &*sized(clear),
            f32::MAX,
        );
        let contact = contact.ok().flatten();
        Some(Met {
            part: solid.id,
            distance: swept.reach * share,
            point: contact.map_or(place(share).translation, |contact| contact.point1),
            normal: contact.map_or(-swept.way, |contact| contact.normal1),
        })
    }

    /// The parts whose solid, or with `boxes` whose box, shares space with a shape, or
    /// comes within `margin` of it if that is above zero.
    pub(crate) fn overlaps(
        &self,
        shape: &dyn Shape,
        at: &Pose,
        margin: f32,
        boxes: bool,
        sieve: &Sieve,
        most: usize,
    ) -> Vec<InstanceId> {
        let bounds = shape.compute_aabb(at).loosened(margin.max(0.0));
        if !(bounds.mins.is_finite() && bounds.maxs.is_finite()) {
            return Vec::new();
        }
        let near = self
            .tree
            .leaves(|node: &BvhNode| node.aabb().intersects(&bounds));
        near.filter_map(|slot| self.slots.get(slot as usize)?.as_ref())
            .filter(|solid| sieve.takes(solid, &self.groups))
            .filter(|solid| {
                if boxes {
                    let around = Cuboid::new(solid.box_half());
                    let place = pose(&solid.part.desc.cframe);
                    shares_space(shape, at, &around, &place, margin)
                } else {
                    within(shape, at, solid, margin)
                }
            })
            .map(|solid| solid.id)
            .take(most)
            .collect()
    }

    /// Every part whose solid shares space with a shape, as many as there are.
    pub(crate) fn overlaps_any(
        &self,
        shape: &dyn Shape,
        at: &Pose,
        sieve: &Sieve,
    ) -> Vec<InstanceId> {
        self.overlaps(shape, at, 0.0, false, sieve, usize::MAX)
    }

    /// The point of a part nearest to another point; the point itself inside it.
    pub(crate) fn nearest_point(&self, id: InstanceId, point: Vector) -> Option<Vector> {
        let solid = self.get(id)?;
        Some(solid.shape.project_point(&solid.at, point, true).point)
    }
}

fn within(shape: &dyn Shape, at: &Pose, solid: &Solid, margin: f32) -> bool {
    shares_space(shape, at, &*solid.shape, &solid.at, margin)
}

/// Whether two solids share space, more than by touching; or, for a margin above
/// zero, come within it of each other.
pub(crate) fn shares_space(
    one: &dyn Shape,
    at: &Pose,
    two: &dyn Shape,
    place: &Pose,
    margin: f32,
) -> bool {
    if margin > 0.0 {
        return query::distance(at, one, place, two).is_ok_and(|apart| apart.distance <= margin);
    }
    if !query::intersection_test(at, one, place, two).is_ok_and(|test| test.intersecting) {
        return false;
    }
    // Two that only touch no longer meet when one is a little smaller. How deep they are
    // is quicker to find, but is found too small for some with a corner in the other.
    let deep = query::contact(at, one, place, two, 0.0)
        .ok()
        .flatten()
        .is_some_and(|contact| contact.dist < -OVERLAP);
    deep || smaller(one).is_some_and(|one| {
        query::intersection_test(at, &*one, place, two).is_ok_and(|test| test.intersecting)
    })
}

/// A solid with its surface [`OVERLAP`] further in.
fn smaller(shape: &dyn Shape) -> Option<Box<dyn Shape>> {
    let half = shape.compute_local_aabb().half_extents();
    let by = |half: f32| (1.0 - OVERLAP / half.max(OVERLAP)).max(0.0);
    shape.scale_dyn(Vector::new(by(half.x), by(half.y), by(half.z)), 8)
}

/// How far a shape goes before it meets another, where, and which way that faces.
/// `None` if it does not within `reach`, or starts in it.
pub(crate) fn sweep_onto(
    swept: &Swept,
    onto: &dyn Shape,
    place: &Pose,
    reach: f32,
) -> Option<(f32, Vector, Vector)> {
    if shares_space(swept.shape, &swept.at, onto, place, swept.margin) {
        return None;
    }
    let options = ShapeCastOptions {
        max_time_of_impact: reach,
        target_distance: swept.margin,
        stop_at_penetration: false,
        compute_impact_geometry_on_penetration: true,
    };
    let hit = query::cast_shapes(
        place,
        Vector::ZERO,
        onto,
        &swept.at,
        swept.way,
        swept.shape,
        options,
    )
    .ok()??;
    let normal = place.rotation * hit.normal1;
    // One it slides along or leaves is not met.
    if normal.dot(swept.way) > -1.0e-4 {
        return None;
    }
    Some((hit.time_of_impact, place * hit.witness1, normal))
}
