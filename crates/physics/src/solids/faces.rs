//! The surfaces of the parts near a place, for whoever makes something of its own of them,
//! as the search for ways does.

use placewright_core::part::PartShape;
use placewright_core::world::Faces;
use placewright_core::InstanceId;
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::bounding_volume::{Aabb, BoundingVolume};
use rapier3d::parry::partitioning::BvhNode;
use rapier3d::parry::shape::{Shape, TypedShape};

use super::{Solid, Solids};
use crate::rapier::{array, vector};

/// How many sides a round shape is given.
const SIDES: u32 = 16;

impl Solids {
    /// Hands over every part that collides and whose bounds meet a box, piece by piece.
    pub(crate) fn faces_between(
        &self,
        low: [f32; 3],
        high: [f32; 3],
        each: &mut dyn FnMut(InstanceId, Faces<'_>),
    ) {
        let bounds = Aabb::new(vector(low), vector(high));
        let mut near: Vec<u32> = self
            .tree
            .leaves(|node: &BvhNode| node.aabb().intersects(&bounds))
            .collect();
        // The order of the tree goes by how it grew.
        near.sort_unstable();
        let mut triangles = Vec::new();
        let near = near.iter();
        for solid in near.filter_map(|slot| self.slots.get(*slot as usize)?.as_ref()) {
            if solid.part.desc.collides {
                solid.faces(&mut triangles, each);
            }
        }
    }
}

impl Solid {
    fn faces(
        &self,
        triangles: &mut Vec<[[f32; 3]; 3]>,
        each: &mut dyn FnMut(InstanceId, Faces<'_>),
    ) {
        let desc = &self.part.desc;
        if desc.shape == PartShape::Block && desc.hulls.is_none() {
            return each(self.id, Faces::Box(&desc.cframe, desc.size));
        }
        let mut piece = |at: &Pose, shape: &dyn Shape| {
            triangles.clear();
            let (points, sides) = match shape.as_typed_shape() {
                TypedShape::Ball(ball) => ball.to_trimesh(SIDES, SIDES / 2),
                TypedShape::Cylinder(cylinder) => cylinder.to_trimesh(SIDES),
                TypedShape::ConvexPolyhedron(hull) => hull.to_trimesh(),
                TypedShape::Cuboid(cuboid) => cuboid.to_trimesh(),
                _ => return,
            };
            let corner = |n: u32| -> [f32; 3] {
                let point: Vector = points[n as usize];
                array(at * point)
            };
            triangles.extend(sides.iter().map(|side| side.map(corner)));
            each(self.id, Faces::Hull(triangles));
        };
        match self.shape.as_compound() {
            Some(compound) => {
                for (at, shape) in compound.shapes() {
                    piece(&(self.at * *at), &**shape);
                }
            }
            None => piece(&self.at, &*self.shape),
        }
    }
}
