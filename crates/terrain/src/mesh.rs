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

/// How many voxels round the chunk the block holds. Two: a corner's normal comes from
/// the faces that meet at it, and those reach a cell further than the chunk's own.
const PAD: usize = MESH_PAD as usize;
/// Voxels along a side of the block a chunk is meshed from.
const SIDE: usize = CHUNK as usize + 2 * PAD;
const NONE: u32 = u32::MAX;

struct Field {
    inside: fn(Voxel) -> bool,
    /// How far towards an empty neighbour's centre the surface is, from 0 to 1, given
    /// which slots are laid as cubes.
    reach: fn(Voxel, u64) -> f32,
    material: fn(Voxel) -> Material,
    /// Whether an empty voxel's spill moves the surface: see `Mesher::spill`.
    spills: bool,
}

const SOLID: Field = Field {
    inside: Voxel::is_solid,
    reach: |v, cubic| {
        if cubic >> (v.material.0 & 63) & 1 == 1 {
            0.5
        } else {
            v.solid_occupancy()
        }
    },
    material: |v| v.material,
    spills: true,
};

const WATER: Field = Field {
    inside: Voxel::is_liquid,
    reach: |v, _| v.liquid_occupancy() * 0.5,
    material: |_| Material::WATER,
    spills: false,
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
    /// For a mesh with less detail: the solid in each wide voxel that counts as
    /// empty, in 255ths. The ground is that much further into it.
    spill: Vec<u8>,
    /// For a mesh with less detail: each wide voxel's sums and fullest voxel.
    sums: Vec<(u32, u32, Voxel)>,
    /// Which slots are laid as cubes, from the grid being meshed.
    cubic: u64,
    /// How many voxels a side the block being meshed has.
    side: usize,
}

/// A cell's place among the cells of a block `side` voxels a side.
fn slot(side: usize, cell: [usize; 3]) -> usize {
    let cells = side - 1;
    (cell[1] * cells + cell[2]) * cells + cell[0]
}

/// A voxel's place in a block `side` voxels a side.
fn at(side: usize, p: [usize; 3]) -> usize {
    (p[1] * side + p[2]) * side + p[0]
}

/// Where a block is and how big its voxels are.
#[derive(Clone, Copy)]
struct Frame {
    /// The place of the chunk's first voxel among voxels of the block's size.
    origin: [i32; 3],
    /// How wide a voxel of the block is, in studs.
    size: f32,
    /// How many voxels of the block the chunk has along a side.
    home: usize,
    /// How many voxels past the chunk's own, on every side, its faces are taken from.
    over: usize,
}

/// The centre of a voxel of the block, in studs.
fn centre(frame: Frame, p: [usize; 3]) -> [f32; 3] {
    std::array::from_fn(|a| {
        ((frame.origin[a] + p[a] as i32 - PAD as i32) as f32 + 0.5) * frame.size
    })
}

impl Mesher {
    /// A mesher.
    pub fn new() -> Mesher {
        Mesher::default()
    }

    /// Meshes one chunk of a grid. `chunk` is its place among chunks.
    pub fn mesh(&mut self, grid: &Grid, chunk: [i32; 3]) -> ChunkMesh {
        self.cubic = grid.cubic();
        self.side = SIDE;
        let origin = Frame {
            origin: chunk.map(|c| c * CHUNK),
            size: VOXEL_STUDS,
            home: CHUNK as usize,
            over: 0,
        };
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
        self.spill.clear();
        self.spill.resize(SIDE * SIDE * SIDE, 0);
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
                        let from = at(SIDE, [start, y, z]);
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

    /// Meshes one chunk of a grid with less detail, for ground far away: at `level` 1
    /// from voxels twice as wide, at 2 four times, at 3 eight times. Level 0 is
    /// [`Mesher::mesh`]. A wide voxel holds the mean of the voxels it stands for and
    /// the material of the fullest. Such a mesh reaches one wide voxel past the chunk
    /// on every side, so that it laps over the chunk beside it, whose mesh may be of
    /// another level, and leaves no gap. It is made from voxels as far as 16 studs times
    /// the width past the chunk.
    pub fn mesh_coarse(&mut self, grid: &Grid, chunk: [i32; 3], level: u8) -> ChunkMesh {
        if level == 0 {
            return self.mesh(grid, chunk);
        }
        self.cubic = grid.cubic();
        let step = 1i32 << level.min(3);
        let home = (CHUNK / step) as usize;
        let side = home + 2 * PAD;
        let frame = Frame {
            origin: chunk.map(|c| c * home as i32),
            size: VOXEL_STUDS * step as f32,
            home,
            over: 1,
        };
        let mut out = ChunkMesh::default();
        let low = chunk.map(|c| c * CHUNK - PAD as i32 * step);
        let high = low.map(|v| v + side as i32 * step - 1);
        let (from, to) = (
            low.map(|v| v.div_euclid(CHUNK)),
            high.map(|v| v.div_euclid(CHUNK)),
        );
        // The chunk's own faces lie between its wide voxels and the next along X, Y
        // and Z, as for the full mesh: with nothing in it or in the chunk after it
        // along each, it has none, and the chunks beside it draw their own ground
        // where it would lap over them.
        let holds = |near: [i32; 3]| {
            grid.chunk(std::array::from_fn(|a| chunk[a] + near[a]))
                .is_some_and(|found| !found.is_empty())
        };
        if ![[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1]]
            .into_iter()
            .any(holds)
        {
            return out;
        }
        self.block.clear();
        self.side = side;
        let volume = side * side * side;
        self.block.resize(volume, Voxel::EMPTY);
        // Each wide voxel's sums of solid and water, and its fullest voxel: the last of
        // those alike, so the highest, as the top of the ground is what shows. A wide
        // voxel lies in one chunk, whose voxels are taken a row at a time in the same
        // order whichever chunk is being meshed, so two meshes agree about it. A chunk
        // the grid does not hold adds nothing.
        self.sums.clear();
        self.sums.resize(volume, (0, 0, Voxel::EMPTY));
        let shift = u32::from(level.min(3));
        let mut row = [Voxel::EMPTY; CHUNK as usize];
        for cx in from[0]..=to[0] {
            for cy in from[1]..=to[1] {
                for cz in from[2]..=to[2] {
                    let Some(source) = grid.chunk([cx, cy, cz]) else {
                        continue;
                    };
                    let base = [cx, cy, cz].map(|c| c * CHUNK);
                    let lo: [i32; 3] = std::array::from_fn(|a| low[a].max(base[a]));
                    let hi: [i32; 3] = std::array::from_fn(|a| high[a].min(base[a] + CHUNK - 1));
                    // The box is whole wide voxels, so a chunk of one voxel throughout
                    // gives each of its wide voxels that voxel's whole share at once.
                    if let Some(voxel) = source.uniform() {
                        let wide = |a: usize, v: i32| ((v - low[a]) >> shift) as usize;
                        for wy in wide(1, lo[1])..=wide(1, hi[1]) {
                            for wz in wide(2, lo[2])..=wide(2, hi[2]) {
                                for wx in wide(0, lo[0])..=wide(0, hi[0]) {
                                    let sum = &mut self.sums[at(side, [wx, wy, wz])];
                                    sum.0 += u32::from(voxel.solid) << (3 * shift);
                                    sum.1 += u32::from(voxel.liquid) << (3 * shift);
                                    if voxel.solid >= sum.2.solid.max(1) {
                                        sum.2 = voxel;
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    let width = (hi[0] - lo[0] + 1) as usize;
                    let row = &mut row[..width];
                    for y in lo[1]..=hi[1] {
                        let wy = ((y - low[1]) >> shift) as usize;
                        for z in lo[2]..=hi[2] {
                            let wz = ((z - low[2]) >> shift) as usize;
                            source.row(lo[0] - base[0], y - base[1], z - base[2], row);
                            // The row is whole wide voxels: each is summed by itself,
                            // then added in.
                            let start = at(side, [((lo[0] - low[0]) >> shift) as usize, wy, wz]);
                            for (wx, group) in row.chunks_exact(step as usize).enumerate() {
                                let (mut solid, mut liquid) = (0u32, 0u32);
                                let mut fullest = Voxel::EMPTY;
                                for &voxel in group {
                                    solid += u32::from(voxel.solid);
                                    liquid += u32::from(voxel.liquid);
                                    if voxel.solid >= fullest.solid.max(1) {
                                        fullest = voxel;
                                    }
                                }
                                let sum = &mut self.sums[start + wx];
                                sum.0 += solid;
                                sum.1 += liquid;
                                if fullest.solid >= sum.2.solid.max(1) {
                                    sum.2 = fullest;
                                }
                            }
                        }
                    }
                }
            }
        }
        let count = (step * step * step) as u32;
        let (mut any_solid, mut any_liquid) = (false, false);
        // The ground is half a voxel past where its solid ends, and a wide voxel's
        // half is more than that. So a wide voxel counts as solid only by what it
        // holds above the difference, and one that holds less is empty and spills:
        // the ground stays where the full mesh has it.
        let lost = 255 * (step as u32 - 1) / (2 * step as u32);
        self.spill.clear();
        self.spill.resize(volume, 0);
        for ((voxel, spill), sum) in self.block.iter_mut().zip(&mut self.spill).zip(&self.sums) {
            let mean = (sum.0 + count / 2) / count;
            let solid = if self.cubic >> (sum.2.material.0 & 63) & 1 == 1 {
                // Cubes end at their faces, so half a wide voxel of them is solid.
                if mean >= 128 {
                    255
                } else {
                    0
                }
            } else if mean > lost {
                mean - lost
            } else {
                *spill = mean as u8;
                0
            };
            let liquid = (sum.1 / count) as u8;
            *voxel = Voxel {
                material: sum.2.material,
                solid: solid as u8,
                liquid: if sum.1 > 0 { liquid.max(1) } else { 0 },
            }
            .normalised();
            any_solid |= voxel.is_solid();
            any_liquid |= voxel.is_liquid();
        }
        if any_solid {
            out.solid = self.build(frame, &SOLID);
        }
        if any_liquid {
            out.water = self.build(frame, &WATER);
        }
        out
    }

    /// The corner of a cell the surface passes through: the mean of where the surface
    /// crosses the cell's edges. Gives its place among the corners.
    fn corner(&mut self, origin: Frame, field: &Field, cell: [usize; 3]) -> u32 {
        let known = self.cells[slot(self.side, cell)];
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
        let voxels: [Voxel; 8] = std::array::from_fn(|i| self.block[at(self.side, place(i))]);
        let inside: [bool; 8] = std::array::from_fn(|i| (field.inside)(voxels[i]));
        let reach: [f32; 8] = std::array::from_fn(|i| {
            if inside[i] {
                (field.reach)(voxels[i], self.cubic)
            } else if field.spills {
                f32::from(self.spill[at(self.side, place(i))]) / 255.0
            } else {
                0.0
            }
        });
        let (mut sum, mut crossings) = ([0.0f32; 3], 0.0f32);
        // The corner takes the material of its fullest voxel; with less detail, of its
        // least full, as a wide voxel full throughout lies under the ground and the
        // ground shows what the wide voxels at the surface are made of.
        let mut fullest = (0.0f32, Material::AIR);
        let wide = origin.over > 0;
        for i in 0..8 {
            let better = if wide {
                reach[i] < fullest.0
            } else {
                reach[i] > fullest.0
            };
            if inside[i] && (better || fullest.1 == Material::AIR) {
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
                    sum[a] += start[a] + (end[a] - start[a]) * (reach[from] + reach[to]);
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
        self.cells[slot(self.side, cell)] = index;
        index
    }

    /// Takes the face between voxel `p` and the next along `axis`, which differ: its
    /// corners' normals are added to, and it is kept if it is one of the chunk's own.
    fn face(&mut self, origin: Frame, field: &Field, p: [usize; 3], axis: usize) {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let here = self.block[at(self.side, p)];
        let here_inside = (field.inside)(here);
        let owner = if here_inside {
            here
        } else {
            let mut next = p;
            next[axis] += 1;
            self.block[at(self.side, next)]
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
        let own = |v: usize| (PAD - origin.over..PAD + origin.home + origin.over).contains(&v);
        if own(p[0]) && own(p[1]) && own(p[2]) {
            self.quads.push((quad, owner));
        }
    }

    fn build(&mut self, origin: Frame, field: &Field) -> Mesh {
        let side = self.side;
        self.inside.clear();
        let (mut any, mut all) = (0u64, u64::MAX);
        for row in self.block.chunks_exact(self.side) {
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
        if any == 0 || all == (1u64 << self.side) - 1 {
            return mesh;
        }
        self.cells.clear();
        let cells = self.side - 1;
        self.cells.resize(cells * cells * cells, NONE);
        self.corners.clear();
        self.normals.clear();
        self.quads.clear();
        // The faces that meet at a corner of one of the chunk's own faces: those
        // from a voxel a place before the chunk's own to a place after, with both
        // cells across the face's edge in the block. The order they are taken in is
        // the same in every chunk, so a corner two chunks share gets the same sum.
        let bits = |from: usize, to: usize| ((1u64 << (to + 1)) - 1) & !((1u64 << from) - 1);
        let (first, last) = (PAD - 1, PAD + origin.home);
        for y in first..=last {
            for z in first..=last {
                let row = self.inside[y * side + z];
                let mut along = (row ^ (row >> 1)) & bits(first, last - 1);
                while along != 0 {
                    let x = along.trailing_zeros() as usize;
                    along &= along - 1;
                    self.face(origin, field, [x, y, z], 0);
                }
                if y < last {
                    let mut up = (row ^ self.inside[(y + 1) * side + z]) & bits(first, last);
                    while up != 0 {
                        let x = up.trailing_zeros() as usize;
                        up &= up - 1;
                        self.face(origin, field, [x, y, z], 1);
                    }
                }
                if z < last {
                    let mut across = (row ^ self.inside[y * side + z + 1]) & bits(first, last);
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
