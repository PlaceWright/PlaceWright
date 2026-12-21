//! The mesh of a terrain's surface.
//!
//! The surface is a net with one corner in every cell the surface passes through. A
//! cell is the cube between the centres of eight neighbouring voxels. Along each edge
//! of a cell that joins a voxel with something in it to an empty one, the surface
//! crosses at the full voxel's occupancy: at the empty voxel's centre for a full voxel,
//! nearer the full one's centre for less. The cell's corner is the mean of its
//! crossings. That is where Studio's ray casts find the surface: 2 studs outside a
//! full voxel's faces, with a bevel at each edge. Brick and wood planks are cubes
//! instead: their surface is at their voxels' faces however full the voxels are.
//!
//! Water is a second mesh, of the voxels that hold water, whatever solid they also
//! hold. It reaches half as far, so full water stops at its voxel's faces: Studio's
//! ray casts find a pond's top there. It has faces under the ground too, wherever
//! water meets a voxel with none.

use crate::grid::{Grid, Voxel, CHUNK, VOXEL_STUDS};
use crate::Material;

/// A mesh of triangles. Its corners are in studs, in the terrain's own space, and a
/// triangle's corners run anticlockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// Each corner's place.
    pub positions: Vec<[f32; 3]>,
    /// Each corner's normal, of length 1, pointing out of the terrain.
    pub normals: Vec<[f32; 3]>,
    /// Each corner's material: that of the fullest voxel at its cell.
    pub materials: Vec<Material>,
    /// Three corners for each triangle.
    pub indices: Vec<u32>,
    /// Each triangle's material: that of the voxel whose face it is.
    pub triangle_materials: Vec<Material>,
}

impl Mesh {
    /// Whether the mesh has no triangles.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// How many triangles the mesh has.
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
}

/// The meshes of one chunk: the faces between each of its voxels and the next voxel
/// along X, Y and Z.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkMesh {
    /// The solid ground.
    pub solid: Mesh,
    /// The water. Its triangles all have the material water.
    pub water: Mesh,
}

impl Grid {
    /// The chunks that have a mesh: each chunk that holds anything, and the chunk
    /// before it along each axis, which holds the faces between the two.
    pub fn meshed_chunks(&self) -> Vec<[i32; 3]> {
        let mut out = std::collections::BTreeSet::new();
        for (at, _) in self.chunks() {
            out.insert(at);
            for axis in 0..3 {
                let mut before = at;
                before[axis] -= 1;
                out.insert(before);
            }
        }
        out.into_iter().collect()
    }
}

/// How many voxels round the chunk the block holds. Two: a corner's normal comes from
/// the faces that meet at it, and those reach a cell further than the chunk's own.
const PAD: usize = 2;
/// Voxels along a side of the block a chunk is meshed from.
const SIDE: usize = CHUNK as usize + 2 * PAD;
/// Cells along a side of the block: a cell is named by its lowest voxel.
const CELLS: usize = SIDE - 1;
const NONE: u32 = u32::MAX;

struct Field {
    inside: fn(Voxel) -> bool,
    /// How far towards an empty neighbour's centre the surface is, from 0 to 1.
    reach: fn(Voxel) -> f32,
    /// Whether a voxel's faces are part of this mesh.
    faces: fn(Voxel) -> bool,
    material: fn(Voxel) -> Material,
}

const SOLID: Field = Field {
    inside: Voxel::is_solid,
    reach: |v| {
        if v.material.is_cubic() {
            0.5
        } else {
            v.solid_occupancy()
        }
    },
    faces: Voxel::is_solid,
    material: |v| v.material,
};

const WATER: Field = Field {
    inside: Voxel::is_liquid,
    reach: |v| v.liquid_occupancy() * 0.5,
    faces: |v| v.is_liquid(),
    material: |_| Material::WATER,
};

/// Meshes one chunk of a grid. `chunk` is its place among chunks.
pub fn mesh_chunk(grid: &Grid, chunk: [i32; 3]) -> ChunkMesh {
    let home = grid.chunk(chunk);
    let origin = chunk.map(|c| c * CHUNK);
    // The block: the chunk's voxels and those round it.
    let mut block = vec![Voxel::EMPTY; SIDE * SIDE * SIDE];
    let at = |x: usize, y: usize, z: usize| (y * SIDE + z) * SIDE + x;
    let (mut any_solid, mut any_liquid) = (false, false);
    let pad = PAD as i32;
    let outside = |v: usize| !(PAD..SIDE - PAD).contains(&v);
    for y in 0..SIDE {
        for z in 0..SIDE {
            for x in 0..SIDE {
                if !(outside(x) || outside(y) || outside(z)) {
                    continue;
                }
                let voxel = grid.voxel([
                    origin[0] + x as i32 - pad,
                    origin[1] + y as i32 - pad,
                    origin[2] + z as i32 - pad,
                ]);
                any_solid |= voxel.is_solid();
                any_liquid |= voxel.is_liquid();
                block[at(x, y, z)] = voxel;
            }
        }
    }
    if let Some(home) = home {
        any_solid |= home.solid_voxels() > 0;
        any_liquid |= home.liquid_voxels() > 0;
        home.for_each(|x, y, z, voxel| {
            block[at(x as usize + PAD, y as usize + PAD, z as usize + PAD)] = voxel;
        });
    }
    let mut out = ChunkMesh::default();
    // A chunk and its surroundings all full of one solid have no surface.
    let buried = home
        .and_then(|c| c.uniform())
        .is_some_and(|v| v.solid == 255)
        && block.iter().all(|v| v.is_solid());
    if any_solid && !buried {
        out.solid = Builder::new(&block, origin, &SOLID).build();
    }
    if any_liquid {
        out.water = Builder::new(&block, origin, &WATER).build();
    }
    out
}

/// A cell's corner of the net: where it is, and the material of its fullest voxel.
#[derive(Clone, Copy)]
struct Corner {
    place: [f32; 3],
    material: Material,
}

struct Builder<'a> {
    block: &'a [Voxel],
    origin: [i32; 3],
    field: &'a Field,
    /// Each cell's corner, once worked out. None for a cell the surface misses.
    corners: Vec<Option<Option<Corner>>>,
    /// Each cell's corner in the mesh, once it is there.
    indices: Vec<u32>,
    mesh: Mesh,
}

fn slot(cell: [usize; 3]) -> usize {
    (cell[1] * CELLS + cell[2]) * CELLS + cell[0]
}

impl<'a> Builder<'a> {
    fn new(block: &'a [Voxel], origin: [i32; 3], field: &'a Field) -> Builder<'a> {
        Builder {
            block,
            origin,
            field,
            corners: vec![None; CELLS * CELLS * CELLS],
            indices: vec![NONE; CELLS * CELLS * CELLS],
            mesh: Mesh::default(),
        }
    }

    fn voxel(&self, p: [usize; 3]) -> Voxel {
        self.block[(p[1] * SIDE + p[2]) * SIDE + p[0]]
    }

    /// The centre of a voxel of the block, in studs.
    fn centre(&self, p: [usize; 3]) -> [f32; 3] {
        std::array::from_fn(|a| {
            ((self.origin[a] + p[a] as i32 - PAD as i32) as f32 + 0.5) * VOXEL_STUDS
        })
    }

    /// The corner of a cell: the mean of where the surface crosses the cell's edges.
    fn corner(&mut self, cell: [usize; 3]) -> Option<Corner> {
        if let Some(known) = self.corners[slot(cell)] {
            return known;
        }
        let field = self.field;
        let at = |i: usize| {
            [
                cell[0] + (i & 1),
                cell[1] + ((i >> 1) & 1),
                cell[2] + ((i >> 2) & 1),
            ]
        };
        // Crossings from voxels whose faces are this mesh, and from the rest.
        let (mut sum, mut crossings) = ([0.0f32; 3], 0.0f32);
        let mut fullest = (0.0f32, Material::AIR);
        for i in 0..8 {
            let v = self.voxel(at(i));
            let inside = (field.inside)(v);
            let reach = if inside { (field.reach)(v) } else { 0.0 };
            if inside && (reach > fullest.0 || fullest.1 == Material::AIR) {
                fullest = (reach, (field.material)(v));
            }
            for axis in 0..3 {
                let bit = 1 << axis;
                // Each edge once, from its lower end.
                if i & bit != 0 {
                    continue;
                }
                let other = self.voxel(at(i | bit));
                if inside == (field.inside)(other) {
                    continue;
                }
                let (from, to, t) = if inside {
                    (self.centre(at(i)), self.centre(at(i | bit)), reach)
                } else {
                    (
                        self.centre(at(i | bit)),
                        self.centre(at(i)),
                        (field.reach)(other),
                    )
                };
                for a in 0..3 {
                    sum[a] += from[a] + (to[a] - from[a]) * t;
                }
                crossings += 1.0;
            }
        }
        let corner = (crossings > 0.0).then(|| Corner {
            place: sum.map(|s| s / crossings),
            material: fullest.1,
        });
        self.corners[slot(cell)] = Some(corner);
        corner
    }

    /// The four cells round the edge from voxel `p` to the next along `axis`, in the
    /// order that runs anticlockwise seen from outside, and the voxel whose face it
    /// is. None if the edge is not on the surface, or too near the block's side to
    /// have all four cells.
    fn face(&self, p: [usize; 3], axis: usize) -> Option<([[usize; 3]; 4], Voxel)> {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        if p[u] == 0 || p[v] == 0 || p[u] >= CELLS || p[v] >= CELLS || p[axis] + 1 >= SIDE {
            return None;
        }
        let here = self.voxel(p);
        let mut next = p;
        next[axis] += 1;
        let there = self.voxel(next);
        let here_inside = (self.field.inside)(here);
        if here_inside == (self.field.inside)(there) {
            return None;
        }
        let owner = if here_inside { here } else { there };
        if !(self.field.faces)(owner) {
            return None;
        }
        let cell = |du: usize, dv: usize| {
            let mut c = p;
            c[u] = c[u] - 1 + du;
            c[v] = c[v] - 1 + dv;
            c
        };
        let quad = [cell(0, 0), cell(1, 0), cell(1, 1), cell(0, 1)];
        let quad = if here_inside {
            quad
        } else {
            [quad[3], quad[2], quad[1], quad[0]]
        };
        Some((quad, owner))
    }

    /// A cell's normal: the sum of the faces that meet at its corner, each weighing by
    /// its area, so the ground is lit smoothly and two chunks agree about a corner
    /// they share.
    fn normal(&mut self, cell: [usize; 3]) -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        // The cell's twelve edges: from each of its voxels to the next along each axis.
        for i in 0..8 {
            let p = [
                cell[0] + (i & 1),
                cell[1] + ((i >> 1) & 1),
                cell[2] + ((i >> 2) & 1),
            ];
            for axis in 0..3 {
                if i & (1 << axis) != 0 {
                    continue;
                }
                let Some((quad, _)) = self.face(p, axis) else {
                    continue;
                };
                let mut places = [[0.0f32; 3]; 4];
                let mut whole = true;
                for (place, cell) in places.iter_mut().zip(quad) {
                    match self.corner(cell) {
                        Some(corner) => *place = corner.place,
                        None => whole = false,
                    }
                }
                if !whole {
                    continue;
                }
                let d1: [f32; 3] = std::array::from_fn(|a| places[2][a] - places[0][a]);
                let d2: [f32; 3] = std::array::from_fn(|a| places[3][a] - places[1][a]);
                sum[0] += d1[1] * d2[2] - d1[2] * d2[1];
                sum[1] += d1[2] * d2[0] - d1[0] * d2[2];
                sum[2] += d1[0] * d2[1] - d1[1] * d2[0];
            }
        }
        let length = sum.iter().map(|s| s * s).sum::<f32>().sqrt();
        if length > 1e-6 {
            sum.map(|s| s / length)
        } else {
            [0.0, 1.0, 0.0]
        }
    }

    /// The cell's corner in the mesh, added if it is new.
    fn index(&mut self, cell: [usize; 3]) -> u32 {
        if self.indices[slot(cell)] != NONE {
            return self.indices[slot(cell)];
        }
        let corner = self.corner(cell).unwrap_or(Corner {
            place: self.centre(cell),
            material: Material::AIR,
        });
        let normal = self.normal(cell);
        let index = self.mesh.positions.len() as u32;
        self.mesh.positions.push(corner.place);
        self.mesh.normals.push(normal);
        self.mesh.materials.push(corner.material);
        self.indices[slot(cell)] = index;
        index
    }

    fn build(mut self) -> Mesh {
        let chunk = CHUNK as usize;
        for y in PAD..PAD + chunk {
            for z in PAD..PAD + chunk {
                for x in PAD..PAD + chunk {
                    for axis in 0..3 {
                        let Some((cells, owner)) = self.face([x, y, z], axis) else {
                            continue;
                        };
                        let quad = cells.map(|cell| self.index(cell));
                        // Cut along the shorter diagonal.
                        let distance = |a: u32, b: u32| {
                            let (p, q) = (
                                self.mesh.positions[a as usize],
                                self.mesh.positions[b as usize],
                            );
                            (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f32>()
                        };
                        let triangles = if distance(quad[0], quad[2]) <= distance(quad[1], quad[3])
                        {
                            [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]
                        } else {
                            [quad[0], quad[1], quad[3], quad[1], quad[2], quad[3]]
                        };
                        self.mesh.indices.extend_from_slice(&triangles);
                        let material = (self.field.material)(owner);
                        self.mesh
                            .triangle_materials
                            .extend_from_slice(&[material, material]);
                    }
                }
            }
        }
        self.mesh
    }
}
