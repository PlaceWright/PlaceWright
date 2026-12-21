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

use crate::grid::{Grid, Voxel, CHUNK, MESH_PAD, VOXEL_STUDS};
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
const PAD: usize = MESH_PAD as usize;
/// Voxels along a side of the block a chunk is meshed from.
const SIDE: usize = CHUNK as usize + 2 * PAD;
/// Cells along a side of the block: a cell is named by its lowest voxel.
const CELLS: usize = SIDE - 1;
const NONE: u32 = u32::MAX;

struct Field {
    inside: fn(Voxel) -> bool,
    /// How far towards an empty neighbour's centre the surface is, from 0 to 1.
    reach: fn(Voxel) -> f32,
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
    material: |v| v.material,
};

const WATER: Field = Field {
    inside: Voxel::is_liquid,
    reach: |v| v.liquid_occupancy() * 0.5,
    material: |_| Material::WATER,
};

/// Meshes one chunk of a grid. `chunk` is its place among chunks. To mesh many, keep
/// a [`Mesher`], which does not ask for memory each time.
pub fn mesh_chunk(grid: &Grid, chunk: [i32; 3]) -> ChunkMesh {
    Mesher::new().mesh(grid, chunk)
}

/// A cell's corner of the net: where it is, and the material of its fullest voxel.
#[derive(Clone, Copy, Debug)]
struct Corner {
    place: [f32; 3],
    material: Material,
}

/// Meshes chunks, keeping what it works in from one to the next.
#[derive(Clone, Debug, Default)]
pub struct Mesher {
    /// The chunk's voxels and those round it.
    block: Vec<Voxel>,
    /// For each row of the block along X, a bit for each voxel that is inside.
    inside: Vec<u64>,
    /// Each cell's corner among `corners`, once worked out.
    cells: Vec<u32>,
    corners: Vec<Corner>,
    /// Each corner's normal so far: the sum of the faces that meet at it.
    normals: Vec<[f32; 3]>,
    /// The chunk's own faces: their four corners and the voxel whose face it is.
    quads: Vec<([u32; 4], Voxel)>,
    /// Each corner's place in the mesh, once it is there.
    placed: Vec<u32>,
}

fn slot(cell: [usize; 3]) -> usize {
    (cell[1] * CELLS + cell[2]) * CELLS + cell[0]
}

fn at(p: [usize; 3]) -> usize {
    (p[1] * SIDE + p[2]) * SIDE + p[0]
}

/// The centre of a voxel of the block, in studs.
fn centre(origin: [i32; 3], p: [usize; 3]) -> [f32; 3] {
    std::array::from_fn(|a| ((origin[a] + p[a] as i32 - PAD as i32) as f32 + 0.5) * VOXEL_STUDS)
}

impl Mesher {
    /// A mesher.
    pub fn new() -> Mesher {
        Mesher::default()
    }

    /// Meshes one chunk of a grid. `chunk` is its place among chunks.
    pub fn mesh(&mut self, grid: &Grid, chunk: [i32; 3]) -> ChunkMesh {
        let origin = chunk.map(|c| c * CHUNK);
        // Each row of the block lies in three chunks along X: two voxels of the one
        // before, the chunk's own 32 and two of the one after.
        let side = |v: usize| -> (i32, i32) {
            let local = v as i32 - PAD as i32;
            (local.div_euclid(CHUNK), local.rem_euclid(CHUNK))
        };
        let mut around = [None; 27];
        let (mut any_solid, mut any_liquid) = (false, false);
        for (slot, place) in around.iter_mut().enumerate() {
            let slot = slot as i32;
            let near = [slot % 3 - 1, slot / 9 - 1, (slot / 3) % 3 - 1];
            *place = grid.chunk(std::array::from_fn(|a| chunk[a] + near[a]));
            // A chunk's faces lie between its voxels and the next along each axis, so
            // only it and the chunk after it along X, Y or Z can give it any.
            let after = near.iter().all(|n| *n >= 0) && near.iter().sum::<i32>() <= 1;
            if let Some(found) = place.filter(|_| after) {
                any_solid |= found.solid_voxels() > 0;
                any_liquid |= found.liquid_voxels() > 0;
            }
        }
        let mut out = ChunkMesh::default();
        if !any_solid && !any_liquid {
            return out;
        }
        self.block.clear();
        self.block.resize(SIDE * SIDE * SIDE, Voxel::EMPTY);
        let spans = [
            (0usize, PAD, -1i32, CHUNK - PAD as i32),
            (PAD, CHUNK as usize, 0, 0),
            (PAD + CHUNK as usize, PAD, 1, 0),
        ];
        for y in 0..SIDE {
            let (cy, ly) = side(y);
            for z in 0..SIDE {
                let (cz, lz) = side(z);
                for (start, length, cx, lx) in spans {
                    let slot = ((cy + 1) * 9 + (cz + 1) * 3 + cx + 1) as usize;
                    if let Some(source) = around[slot] {
                        let from = at([start, y, z]);
                        source.row(lx, ly, lz, &mut self.block[from..from + length]);
                    }
                }
            }
        }
        if any_solid {
            out.solid = self.build(origin, &SOLID);
        }
        if any_liquid {
            out.water = self.build(origin, &WATER);
        }
        out
    }

    /// The corner of a cell the surface passes through: the mean of where the surface
    /// crosses the cell's edges. Gives its place among the corners.
    fn corner(&mut self, origin: [i32; 3], field: &Field, cell: [usize; 3]) -> u32 {
        let known = self.cells[slot(cell)];
        if known != NONE {
            return known;
        }
        let place = |i: usize| {
            [
                cell[0] + (i & 1),
                cell[1] + ((i >> 1) & 1),
                cell[2] + ((i >> 2) & 1),
            ]
        };
        let voxels: [Voxel; 8] = std::array::from_fn(|i| self.block[at(place(i))]);
        let inside: [bool; 8] = std::array::from_fn(|i| (field.inside)(voxels[i]));
        let reach: [f32; 8] = std::array::from_fn(|i| {
            if inside[i] {
                (field.reach)(voxels[i])
            } else {
                0.0
            }
        });
        let (mut sum, mut crossings) = ([0.0f32; 3], 0.0f32);
        let mut fullest = (0.0f32, Material::AIR);
        for i in 0..8 {
            if inside[i] && (reach[i] > fullest.0 || fullest.1 == Material::AIR) {
                fullest = (reach[i], (field.material)(voxels[i]));
            }
            for axis in 0..3 {
                let bit = 1 << axis;
                // Each edge once, from its lower end.
                if i & bit != 0 || inside[i] == inside[i | bit] {
                    continue;
                }
                let (from, to) = if inside[i] {
                    (i, i | bit)
                } else {
                    (i | bit, i)
                };
                let (start, end) = (centre(origin, place(from)), centre(origin, place(to)));
                for a in 0..3 {
                    sum[a] += start[a] + (end[a] - start[a]) * reach[from];
                }
                crossings += 1.0;
            }
        }
        let corner = if crossings > 0.0 {
            Corner {
                place: sum.map(|s| s / crossings),
                material: fullest.1,
            }
        } else {
            Corner {
                place: centre(origin, cell),
                material: Material::AIR,
            }
        };
        let index = self.corners.len() as u32;
        self.corners.push(corner);
        self.normals.push([0.0; 3]);
        self.cells[slot(cell)] = index;
        index
    }

    /// Takes the face between voxel `p` and the next along `axis`, which differ: its
    /// corners' normals are added to, and it is kept if it is one of the chunk's own.
    fn face(&mut self, origin: [i32; 3], field: &Field, p: [usize; 3], axis: usize) {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let here = self.block[at(p)];
        let here_inside = (field.inside)(here);
        let owner = if here_inside {
            here
        } else {
            let mut next = p;
            next[axis] += 1;
            self.block[at(next)]
        };
        let cell = |du: usize, dv: usize| {
            let mut c = p;
            c[u] = c[u] - 1 + du;
            c[v] = c[v] - 1 + dv;
            c
        };
        // The four cells round the edge, anticlockwise seen from outside.
        let cells = [cell(0, 0), cell(1, 0), cell(1, 1), cell(0, 1)];
        let cells = if here_inside {
            cells
        } else {
            [cells[3], cells[2], cells[1], cells[0]]
        };
        let quad = cells.map(|cell| self.corner(origin, field, cell));
        // A corner's normal is the sum of the faces that meet at it, each weighing by
        // its area, so the ground is lit smoothly and two chunks agree about a
        // corner they share.
        let places = quad.map(|corner| self.corners[corner as usize].place);
        let d1: [f32; 3] = std::array::from_fn(|a| places[2][a] - places[0][a]);
        let d2: [f32; 3] = std::array::from_fn(|a| places[3][a] - places[1][a]);
        let normal = [
            d1[1] * d2[2] - d1[2] * d2[1],
            d1[2] * d2[0] - d1[0] * d2[2],
            d1[0] * d2[1] - d1[1] * d2[0],
        ];
        for corner in quad {
            let sum = &mut self.normals[corner as usize];
            for a in 0..3 {
                sum[a] += normal[a];
            }
        }
        let own = |v: usize| (PAD..PAD + CHUNK as usize).contains(&v);
        if own(p[0]) && own(p[1]) && own(p[2]) {
            self.quads.push((quad, owner));
        }
    }

    fn build(&mut self, origin: [i32; 3], field: &Field) -> Mesh {
        self.inside.clear();
        let (mut any, mut all) = (0u64, u64::MAX);
        for row in self.block.chunks_exact(SIDE) {
            let mut bits = 0u64;
            for (x, voxel) in row.iter().enumerate() {
                bits |= u64::from((field.inside)(*voxel)) << x;
            }
            any |= bits;
            all &= bits;
            self.inside.push(bits);
        }
        let mut mesh = Mesh::default();
        // With nothing inside, or nothing outside, there is no surface.
        if any == 0 || all == (1u64 << SIDE) - 1 {
            return mesh;
        }
        self.cells.clear();
        self.cells.resize(CELLS * CELLS * CELLS, NONE);
        self.corners.clear();
        self.normals.clear();
        self.quads.clear();
        // The faces that meet at a corner of one of the chunk's own faces: those
        // from a voxel a place before the chunk's own to a place after, with both
        // cells across the face's edge in the block. The order they are taken in is
        // the same in every chunk, so a corner two chunks share gets the same sum.
        let bits = |from: usize, to: usize| ((1u64 << (to + 1)) - 1) & !((1u64 << from) - 1);
        let (first, last) = (PAD - 1, PAD + CHUNK as usize);
        for y in first..=last {
            for z in first..=last {
                let row = self.inside[y * SIDE + z];
                let mut along = (row ^ (row >> 1)) & bits(first, last - 1);
                while along != 0 {
                    let x = along.trailing_zeros() as usize;
                    along &= along - 1;
                    self.face(origin, field, [x, y, z], 0);
                }
                if y < last {
                    let mut up = (row ^ self.inside[(y + 1) * SIDE + z]) & bits(first, last);
                    while up != 0 {
                        let x = up.trailing_zeros() as usize;
                        up &= up - 1;
                        self.face(origin, field, [x, y, z], 1);
                    }
                }
                if z < last {
                    let mut across = (row ^ self.inside[y * SIDE + z + 1]) & bits(first, last);
                    while across != 0 {
                        let x = across.trailing_zeros() as usize;
                        across &= across - 1;
                        self.face(origin, field, [x, y, z], 2);
                    }
                }
            }
        }
        self.placed.clear();
        self.placed.resize(self.corners.len(), NONE);
        for index in 0..self.quads.len() {
            let (corners, owner) = self.quads[index];
            let quad = corners.map(|corner| {
                let corner = corner as usize;
                if self.placed[corner] == NONE {
                    self.placed[corner] = mesh.positions.len() as u32;
                    let sum = self.normals[corner];
                    let length = sum.iter().map(|s| s * s).sum::<f32>().sqrt();
                    mesh.positions.push(self.corners[corner].place);
                    mesh.normals.push(if length > 1e-6 {
                        sum.map(|s| s / length)
                    } else {
                        [0.0, 1.0, 0.0]
                    });
                    mesh.materials.push(self.corners[corner].material);
                }
                self.placed[corner]
            });
            // Cut along the shorter diagonal.
            let distance = |a: u32, b: u32| {
                let (p, q) = (mesh.positions[a as usize], mesh.positions[b as usize]);
                (0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f32>()
            };
            let triangles = if distance(quad[0], quad[2]) <= distance(quad[1], quad[3]) {
                [quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]]
            } else {
                [quad[0], quad[1], quad[3], quad[1], quad[2], quad[3]]
            };
            mesh.indices.extend_from_slice(&triangles);
            let material = (field.material)(owner);
            mesh.triangle_materials
                .extend_from_slice(&[material, material]);
        }
        mesh
    }
}
