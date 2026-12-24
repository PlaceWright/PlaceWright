//! The hulls of the meshes the running game makes. Those are here with the tree, so a
//! part made of one collides as it from its first step.

use std::rc::Rc;

use placewright_core::made::{split, Made, SCHEME};
use placewright_core::DataModel;
use placewright_mesh::Mesh as MeshFile;

use super::describe::FIDELITY_BOX;
use super::{Mesh, Solids};
use crate::shape::{Fit, HullId, MeshShape};

/// The most triangles of a mesh that is looked at for hollows by its faces. One of more
/// is cut whether or not it has any.
const MOST_LOOKED_AT: usize = 512;

/// How far before a face a corner may be of a mesh without hollows, as a share of the
/// size of the mesh.
const FLAT: f32 = 1e-4;

impl Solids {
    /// Lets go of the hulls of the meshes the running game made and has let go of.
    pub(super) fn drop_gone(&mut self, model: &DataModel) {
        let made = Made::of(model);
        if self.drops == made.drops() {
            return;
        }
        self.drops = made.drops();
        let hulls = &self.hulls;
        self.meshes.retain(|(content, _), mesh| {
            // A box's name ends in what says so.
            let name = content.split_once('#').map_or(&**content, |(name, _)| name);
            let stays = !name.starts_with(SCHEME) || made.has(name);
            if let (false, Mesh::Told(Some(id))) = (stays, &*mesh) {
                hulls.forget(*id);
            }
            stays
        });
    }

    /// The hulls of a part whose mesh the game made, `Some(None)` for one that collides as
    /// its own box. `None` for a mesh of the game's pack.
    pub(super) fn made_hulls(
        &mut self,
        model: &DataModel,
        content: &Rc<str>,
        fit: Option<Fit>,
    ) -> Option<Option<HullId>> {
        let (_, middle) = split(content);
        let is_box = fit.is_none();
        if is_box && middle == [0.0; 3] {
            return None;
        }
        let made = Made::of(model);
        let bytes = made.file(content)?;
        let key: Rc<str> = if is_box {
            format!("{content}#{FIDELITY_BOX}").into()
        } else {
            Rc::clone(content)
        };
        let key = (key, fit.unwrap_or(Fit::Hull));
        if let Some(Mesh::Told(hulls)) = self.meshes.get(&key) {
            return Some(*hulls);
        }
        let hulls = placewright_mesh::read(&bytes).ok().and_then(|mesh| {
            let corners: Vec<[f32; 3]> = if is_box {
                let (low, high) = mesh.bounds();
                let corner = |n: usize| {
                    [0, 1, 2].map(|axis| {
                        if n >> axis & 1 == 1 {
                            high[axis]
                        } else {
                            low[axis]
                        }
                    })
                };
                (0..8).map(corner).collect()
            } else {
                mesh.vertices.iter().map(|vertex| vertex.position).collect()
            };
            let fit = if is_convex(&mesh) { Fit::Hull } else { key.1 };
            let shape = MeshShape {
                corners: &corners,
                triangles: &mesh.triangles,
            };
            let hulls = self.hulls.make(shape, fit)?;
            self.hulls.shift(hulls, middle.map(|share| share * 2.0));
            Some(hulls)
        });
        self.meshes.insert(key, Mesh::Told(hulls));
        Some(hulls)
    }
}

/// Whether a mesh has no hollows, so that one hull is all of it.
fn is_convex(mesh: &MeshFile) -> bool {
    if mesh.triangles.len() > MOST_LOOKED_AT {
        return false;
    }
    let (low, high) = mesh.bounds();
    let size = (0..3)
        .map(|axis| high[axis] - low[axis])
        .fold(0.0, f32::max);
    mesh.triangles.iter().all(|triangle| {
        let [a, b, c] = triangle.map(|n| mesh.vertices[n as usize].position);
        let sub = placewright_core::value::vector::sub::<3>;
        let normal = placewright_core::value::vector::cross(sub(b, a), sub(c, a));
        let long = placewright_core::value::vector::length(normal);
        let before = |at: [f32; 3]| placewright_core::value::vector::dot(sub(at, a), normal);
        let mut corners = mesh.vertices.iter().map(|vertex| vertex.position);
        corners.all(|at| before(at) <= FLAT * size * long)
    })
}

#[cfg(test)]
mod tests {
    use placewright_core::Value;

    use super::*;

    fn cube() -> Vec<u8> {
        let mut mesh = MeshFile::default();
        for n in 0..8 {
            mesh.vertices.push(placewright_mesh::Vertex {
                position: [n & 1, n >> 1 & 1, n >> 2].map(|n| n as f32),
                normal: [0.0, 1.0, 0.0],
                uv: [0.0; 2],
                color: [255; 4],
            });
        }
        for [a, b, c, d] in [
            [4, 5, 7, 6],
            [0, 2, 3, 1],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
        ] {
            mesh.triangles.extend([[a, b, c], [a, c, d]]);
        }
        mesh.write()
    }

    #[test]
    fn the_hulls_of_a_mesh_go_with_it() {
        let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
        let workspace = model.create_service("Workspace").unwrap();
        let name = Made::of(&model).add(cube());
        let part = model.create("MeshPart").unwrap();
        let content = Value::Content(Some(name.clone()));
        model.set_unchecked(part, "MeshContent", content).unwrap();
        model.set_parent(part, Some(workspace)).unwrap();
        let mut solids = Solids::default();
        solids.refresh(&model);
        let Some(Mesh::Told(Some(id))) = solids.meshes.values().next().copied() else {
            panic!("the part has no hulls");
        };
        assert_eq!(solids.hulls.count(id), 1);
        // Something else goes, and it stays.
        let other = Made::of(&model).add(vec![1]);
        Made::of(&model).remove(&other);
        solids.refresh(&model);
        assert_eq!((solids.meshes.len(), solids.hulls.count(id)), (1, 1));
        model.destroy(part).unwrap();
        Made::of(&model).remove(&name);
        solids.refresh(&model);
        assert_eq!((solids.meshes.len(), solids.hulls.count(id)), (0, 0));
    }
}
