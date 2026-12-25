//! The body of a place's voxel terrain: its solid ground as fixed surfaces of
//! triangles, one for each chunk and material, with flat ground merged into few
//! triangles.

pub(crate) mod body;
pub(crate) mod water;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::material::override_of;
use placewright_core::{DataModel, InstanceId};
use placewright_terrain::{Grid, Live, Material, Mesh, Slots, FIRST_CUSTOM, SLOTS, VOXEL_STUDS};

use crate::material;
use crate::solids::of_variant;
use crate::world::{BodyId, MeshDesc, Surface};

/// How far apart, in studs, two numbers may be and still count as the same place.
const SAME: f32 = 1e-3;

/// What a host asks of the terrain the physics world holds: which material is where.
/// Cheap to clone, and holds no borrow of the world. It reads the terrain's live
/// voxels, so it sees a write at once, before the body does.
#[derive(Clone, Debug)]
pub struct TerrainMaterials {
    id: InstanceId,
    live: Rc<RefCell<Live>>,
}

impl TerrainMaterials {
    pub(crate) fn new(id: InstanceId, live: Rc<RefCell<Live>>) -> Self {
        TerrainMaterials { id, live }
    }

    /// The `Terrain` instance.
    pub fn instance(&self) -> InstanceId {
        self.id
    }

    /// The number of the `Enum.Material` item of the terrain at a point on its
    /// surface, if `body` is the terrain's: the material of the nearest solid voxel.
    /// Nothing while the voxels are being written.
    pub fn material(&self, body: BodyId, point: [f32; 3]) -> Option<u32> {
        if body != BodyId::Instance(self.id) || !point.iter().all(|n| n.is_finite()) {
            return None;
        }
        let found = self.live.try_borrow().ok()?.grid().material_near(point);
        (found != Material::AIR).then(|| found.enum_value())
    }
}

/// Whether a chunk's mesh can hold any solid ground. Its faces lie between each of
/// its voxels and the next along X, Y and Z, so it holds none unless the chunk or the
/// one after it along an axis holds solid. A chunk whose mesh changed is often one
/// beside the ground that holds none, and this is far cheaper than meshing it.
pub(crate) fn may_have_ground(grid: &Grid, chunk: [i32; 3]) -> bool {
    let solid = |at: [i32; 3]| grid.chunk(at).is_some_and(|c| c.solid_voxels() > 0);
    solid(chunk)
        || (0..3).any(|axis| {
            let mut next = chunk;
            next[axis] += 1;
            solid(next)
        })
}

/// The surfaces of one chunk's solid ground, from its mesh: one for each material.
pub(crate) fn surfaces(solid: &Mesh, made_of: &SlotSurfaces) -> Vec<MeshDesc> {
    let mut by_material: BTreeMap<Material, Builder> = BTreeMap::new();
    let quads = solid.indices.chunks_exact(6);
    let rest = quads.remainder();
    for (index, quad) in quads.enumerate() {
        let materials = &solid.triangle_materials[index * 2..index * 2 + 2];
        if materials[0] == materials[1] {
            by_material
                .entry(materials[0])
                .or_default()
                .quad(solid, quad);
        } else {
            for (triangle, material) in quad.chunks_exact(3).zip(materials) {
                by_material
                    .entry(*material)
                    .or_default()
                    .triangle(solid, triangle);
            }
        }
    }
    let first_rest = solid.indices.len() / 6 * 2;
    for (offset, triangle) in rest.chunks_exact(3).enumerate() {
        if let Some(material) = solid.triangle_materials.get(first_rest + offset) {
            by_material
                .entry(*material)
                .or_default()
                .triangle(solid, triangle);
        }
    }
    by_material
        .into_iter()
        .map(|(material, builder)| {
            let slot = usize::from(material.0).min(SLOTS - 1);
            builder.finish(made_of[slot])
        })
        .collect()
}

/// How the ground of each material slot rubs and bounces.
pub(crate) type SlotSurfaces = [Surface; SLOTS];

/// How each slot rubs and bounces: as the material it is made from. A default slot
/// that names no variant takes the `CustomPhysicalProperties` of the `MaterialVariant`
/// that overrides its material in `MaterialService`. A slot of a place's own does not,
/// nor from the variant it names: Studio's do not yet, as its documentation says.
pub(crate) fn slot_surfaces(model: &DataModel, slots: &Slots) -> SlotSurfaces {
    std::array::from_fn(|slot| {
        let slot = slot as u8;
        let base = slots.base(Material(slot));
        let over = || {
            if slot >= FIRST_CUSTOM || !slots.look(slot)?.variant.is_empty() {
                return None;
            }
            let name = override_of(model, base.name())?;
            of_variant(model, base.enum_value(), &name)
        };
        over().map_or_else(|| material::surface(base.name()), Surface::from)
    })
}

/// A plane of flat ground across an axis: the axis, whether the ground faces along
/// it or against it, and the bits of where it crosses the axis.
type Plane = (usize, bool, u32);

/// Marks a corner of the chunk's mesh not yet taken.
const NOT_TAKEN: u32 = u32::MAX;

/// One chunk's surface of one material, as it is gathered.
#[derive(Default)]
struct Builder {
    positions: Vec<[f32; 3]>,
    /// The place in `positions` of each corner of the chunk's mesh, by its place in
    /// that mesh, or [`NOT_TAKEN`].
    taken: Vec<u32>,
    triangles: Vec<[u32; 3]>,
    /// The flat squares, one voxel wide, across each plane, by their lower corner in
    /// voxels along the plane's two other axes.
    flat: BTreeMap<Plane, Vec<(i32, i32)>>,
}

impl Builder {
    /// Takes two triangles that share an edge: as a flat square if they make one
    /// across an axis, or else as they are.
    fn quad(&mut self, mesh: &Mesh, quad: &[u32]) {
        if let Some((plane, cell)) = flat_square(mesh, quad) {
            self.flat.entry(plane).or_default().push(cell);
        } else {
            self.triangle(mesh, &quad[..3]);
            self.triangle(mesh, &quad[3..]);
        }
    }

    fn triangle(&mut self, mesh: &Mesh, triangle: &[u32]) {
        if self.taken.len() < mesh.positions.len() {
            self.taken.resize(mesh.positions.len(), NOT_TAKEN);
        }
        let mut corners = [0; 3];
        for (corner, &index) in corners.iter_mut().zip(triangle) {
            let Some(position) = mesh.positions.get(index as usize) else {
                return;
            };
            let taken = &mut self.taken[index as usize];
            if *taken == NOT_TAKEN {
                *taken = self.positions.len() as u32;
                self.positions.push(*position);
            }
            *corner = *taken;
        }
        self.triangles.push(corners);
    }

    /// The surface, with each plane's squares merged into as few rectangles as a
    /// greedy pass finds.
    fn finish(mut self, surface: Surface) -> MeshDesc {
        for ((axis, outward, bits), cells) in std::mem::take(&mut self.flat) {
            let level = f32::from_bits(bits);
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            // The squares as a dense field over the rectangle that holds them all.
            let low_i = cells.iter().map(|c| c.0).min().unwrap_or(0);
            let low_j = cells.iter().map(|c| c.1).min().unwrap_or(0);
            let wide = cells.iter().map(|c| c.0 - low_i + 1).max().unwrap_or(0) as usize;
            let tall = cells.iter().map(|c| c.1 - low_j + 1).max().unwrap_or(0) as usize;
            let mut field = vec![false; wide * tall];
            for (i, j) in &cells {
                field[(j - low_j) as usize * wide + (i - low_i) as usize] = true;
            }
            for start in 0..field.len() {
                if !field[start] {
                    continue;
                }
                let (i0, j0) = (start % wide, start / wide);
                let mut i1 = i0;
                while i1 + 1 < wide && field[j0 * wide + i1 + 1] {
                    i1 += 1;
                }
                let mut j1 = j0;
                while j1 + 1 < tall && (i0..=i1).all(|i| field[(j1 + 1) * wide + i]) {
                    j1 += 1;
                }
                for j in j0..=j1 {
                    field[j * wide + i0..=j * wide + i1].fill(false);
                }
                let at = |i: usize, j: usize| {
                    let mut p = [0.0; 3];
                    p[axis] = level;
                    p[u] = (low_i + i as i32) as f32 * VOXEL_STUDS;
                    p[v] = (low_j + j as i32) as f32 * VOXEL_STUDS;
                    p
                };
                let base = self.positions.len() as u32;
                self.positions.extend([
                    at(i0, j0),
                    at(i1 + 1, j0),
                    at(i1 + 1, j1 + 1),
                    at(i0, j1 + 1),
                ]);
                // Along u then v turns anticlockwise about the axis.
                if outward {
                    self.triangles
                        .extend([[base, base + 1, base + 2], [base, base + 2, base + 3]]);
                } else {
                    self.triangles
                        .extend([[base, base + 2, base + 1], [base, base + 3, base + 2]]);
                }
            }
        }
        MeshDesc {
            positions: self.positions,
            triangles: self.triangles,
            surface,
        }
    }
}

/// The plane and the square of two triangles that make one flat square a voxel wide
/// across an axis, on the grid of voxel corners, as flat ground does.
fn flat_square(mesh: &Mesh, quad: &[u32]) -> Option<(Plane, (i32, i32))> {
    let mut corners = [0u32; 4];
    let mut count = 0;
    for &index in quad {
        if !corners[..count].contains(&index) {
            if count == 4 {
                return None;
            }
            corners[count] = index;
            count += 1;
        }
    }
    if count != 4 {
        return None;
    }
    let mut points = [[0.0f32; 3]; 4];
    for (point, index) in points.iter_mut().zip(corners) {
        *point = *mesh.positions.get(index as usize)?;
    }
    let axis = (0..3).find(|&axis| {
        points
            .iter()
            .all(|p| (p[axis] - points[0][axis]).abs() <= SAME)
    })?;
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let low_u = points.iter().map(|p| p[u]).fold(f32::INFINITY, f32::min);
    let low_v = points.iter().map(|p| p[v]).fold(f32::INFINITY, f32::min);
    let (i, j) = ((low_u / VOXEL_STUDS).round(), (low_v / VOXEL_STUDS).round());
    if (low_u - i * VOXEL_STUDS).abs() > SAME || (low_v - j * VOXEL_STUDS).abs() > SAME {
        return None;
    }
    // The four corners of the square, each once.
    let mut seen = [false; 4];
    for p in &points {
        let step = |value: f32, low: f32| {
            let off = value - low;
            if off.abs() <= SAME {
                Some(0)
            } else if (off - VOXEL_STUDS).abs() <= SAME {
                Some(1)
            } else {
                None
            }
        };
        let corner = step(p[u], low_u)? + 2 * step(p[v], low_v)?;
        if std::mem::replace(&mut seen[corner], true) {
            return None;
        }
    }
    // Which way the first triangle faces.
    let at = |index: u32| mesh.positions[index as usize];
    let (a, b, c) = (at(quad[0]), at(quad[1]), at(quad[2]));
    let (e, f) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    let normal = e[u] * f[v] - e[v] * f[u];
    if normal == 0.0 {
        return None;
    }
    let plane = (axis, normal > 0.0, points[0][axis].to_bits());
    Some((plane, (i as i32, j as i32)))
}
