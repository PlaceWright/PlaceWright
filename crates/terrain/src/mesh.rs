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

/// Voxels along a side of the block a chunk is meshed from: the chunk and one voxel
/// round it.
const SIDE: usize = CHUNK as usize + 2;
/// Cells along a side: one before the chunk's first voxel, to one at its last.
const CELLS: usize = CHUNK as usize + 1;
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
    // The block: the chunk's voxels and one more on every side.
    let mut block = vec![Voxel::EMPTY; SIDE * SIDE * SIDE];
    let at = |x: usize, y: usize, z: usize| (y * SIDE + z) * SIDE + x;
    let (mut any_solid, mut any_liquid) = (false, false);
    for y in 0..SIDE {
        for z in 0..SIDE {
            for x in 0..SIDE {
                let edge = |v: usize| v == 0 || v == SIDE - 1;
                if !(edge(x) || edge(y) || edge(z)) {
                    continue;
                }
                let voxel = grid.voxel([
                    origin[0] + x as i32 - 1,
                    origin[1] + y as i32 - 1,
                    origin[2] + z as i32 - 1,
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
            block[at(x as usize + 1, y as usize + 1, z as usize + 1)] = voxel;
        });
    }
    let mut out = ChunkMesh::default();
    // A chunk and its surroundings all full of one solid have no surface.
    let buried = home
        .and_then(|c| c.uniform())
        .is_some_and(|v| v.solid == 255)
        && block.iter().all(|v| v.is_solid());
    if any_solid && !buried {
        out.solid = build(&block, origin, &SOLID);
    }
    if any_liquid {
        out.water = build(&block, origin, &WATER);
    }
    out
}

fn build(block: &[Voxel], origin: [i32; 3], field: &Field) -> Mesh {
    let at = |p: [usize; 3]| (p[1] * SIDE + p[2]) * SIDE + p[0];
    let mut mesh = Mesh::default();
    let mut corners = vec![NONE; CELLS * CELLS * CELLS];
    // The centre of a voxel of the block, in studs.
    let centre = |p: [usize; 3]| -> [f32; 3] {
        std::array::from_fn(|a| ((origin[a] + p[a] as i32 - 1) as f32 + 0.5) * VOXEL_STUDS)
    };
    // The corner of the cell whose lowest voxel is `cell` in the block, made if new.
    let mut corner = |mesh: &mut Mesh, cell: [usize; 3]| -> u32 {
        let slot = (cell[1] * CELLS + cell[2]) * CELLS + cell[0];
        if corners[slot] != NONE {
            return corners[slot];
        }
        let voxel = |i: usize| {
            block[at([
                cell[0] + (i & 1),
                cell[1] + ((i >> 1) & 1),
                cell[2] + ((i >> 2) & 1),
            ])]
        };
        let place = |i: usize| {
            centre([
                cell[0] + (i & 1),
                cell[1] + ((i >> 1) & 1),
                cell[2] + ((i >> 2) & 1),
            ])
        };
        // Crossings from voxels whose faces are this mesh, and from the rest: a corner of
        // water is placed by the water alone where it has any, so the shore stays level.
        let (mut sum, mut crossings) = ([0.0f32; 3], 0.0f32);
        let (mut other_sum, mut other_crossings) = ([0.0f32; 3], 0.0f32);
        let mut gradient = [0.0f32; 3];
        let mut fullest = (0.0f32, Material::AIR);
        for i in 0..8 {
            let v = voxel(i);
            let inside = (field.inside)(v);
            let reach = if inside { (field.reach)(v) } else { 0.0 };
            if inside && (reach > fullest.0 || fullest.1 == Material::AIR) {
                fullest = (reach, (field.material)(v));
            }
            for (axis, slope) in gradient.iter_mut().enumerate() {
                let bit = 1 << axis;
                *slope += if i & bit != 0 { reach } else { -reach };
                // Each edge once, from its lower end.
                if i & bit != 0 {
                    continue;
                }
                let other = voxel(i | bit);
                let other_inside = (field.inside)(other);
                if inside == other_inside {
                    continue;
                }
                let (from, to, t, owner) = if inside {
                    (place(i), place(i | bit), reach, v)
                } else {
                    (place(i | bit), place(i), (field.reach)(other), other)
                };
                let (sum, crossings) = if (field.faces)(owner) {
                    (&mut sum, &mut crossings)
                } else {
                    (&mut other_sum, &mut other_crossings)
                };
                for a in 0..3 {
                    sum[a] += from[a] + (to[a] - from[a]) * t;
                }
                *crossings += 1.0;
            }
        }
        if crossings == 0.0 {
            (sum, crossings) = (other_sum, other_crossings);
        }
        let length = gradient.iter().map(|g| g * g).sum::<f32>().sqrt();
        let normal = if length > 1e-6 {
            gradient.map(|g| -g / length)
        } else {
            [0.0, 1.0, 0.0]
        };
        let index = mesh.positions.len() as u32;
        mesh.positions.push(sum.map(|s| s / crossings.max(1.0)));
        mesh.normals.push(normal);
        mesh.materials.push(fullest.1);
        corners[slot] = index;
        index
    };
    let chunk = CHUNK as usize;
    for y in 1..=chunk {
        for z in 1..=chunk {
            for x in 1..=chunk {
                let here = block[at([x, y, z])];
                let here_inside = (field.inside)(here);
                for axis in 0..3 {
                    let mut next = [x, y, z];
                    next[axis] += 1;
                    let there = block[at(next)];
                    let there_inside = (field.inside)(there);
                    if here_inside == there_inside {
                        continue;
                    }
                    let owner = if here_inside { here } else { there };
                    if !(field.faces)(owner) {
                        continue;
                    }
                    // The four cells round this edge. Cell `c` has its lowest voxel
                    // at `c` in the block, so the cells round the edge from [x, y, z]
                    // start one lower along the two other axes.
                    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                    let cell = |du: usize, dv: usize| {
                        let mut c = [x, y, z];
                        c[u] = c[u] - 1 + du;
                        c[v] = c[v] - 1 + dv;
                        c
                    };
                    let quad = [
                        corner(&mut mesh, cell(0, 0)),
                        corner(&mut mesh, cell(1, 0)),
                        corner(&mut mesh, cell(1, 1)),
                        corner(&mut mesh, cell(0, 1)),
                    ];
                    let quad = if here_inside {
                        quad
                    } else {
                        [quad[3], quad[2], quad[1], quad[0]]
                    };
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
            }
        }
    }
    mesh
}
