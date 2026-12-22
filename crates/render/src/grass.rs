//! Blades of grass on terrain, and the work on them that needs no device.
//!
//! Blades grow on the upward faces of the grass material, chunk by chunk, from the
//! same triangles the ground is drawn with, in tufts. Each chunk's blades are worked
//! out when its mesh changes or the camera comes near enough to want more of them, and
//! kept on the device in cells; the vertex shader builds each blade, bends it in the
//! wind and shrinks it into the ground with distance. Nothing is done for each blade on
//! the processor in a frame.

use std::collections::HashMap;
use std::rc::Rc;

use crate::terrain::{TerrainChunk, TerrainMesh, TerrainTriangles, TERRAIN_CHUNK_STUDS};

/// The grass on a terrain, as the `Terrain` and `Workspace` state it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grass {
    /// `Terrain.GrassLength`, held to 0.1 to 1.
    pub length: f32,
    /// `Workspace.GlobalWind`: which way the wind blows, and how hard, in studs a
    /// second.
    pub wind: [f32; 3],
}

impl Default for Grass {
    /// The grass of a new place: `GrassLength` 0.7, no wind.
    fn default() -> Self {
        Grass {
            length: 0.7,
            wind: [0.0; 3],
        }
    }
}

/// The material blades grow on, by its number: grass, slot 2.
pub(crate) const GRASS_MATERIAL: u8 = 0;
/// The least a triangle's normal faces up for blades to grow on it: a slope of 45
/// degrees, as in Studio, well short of where the ground shows the sides' image.
const BLADES_UP: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Blades to a square stud of level ground, at their thickest, near the camera.
pub(crate) const BLADES_PER_STUD: f32 = 5.0;

/// Blades to a tuft, on average: a tuft has one to three.
const BLADES_PER_TUFT: f32 = 2.0;

/// How far from its tuft's middle a blade's root may be, in studs.
const TUFT_STUDS: f32 = 0.18;

/// How far grass is drawn, in studs from the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reach {
    /// Within this every blade shows; past it, the share of blades shown falls as the
    /// distance grows, so each blade has a reach of its own by its rank, from this out
    /// to `most`, and shrinks into the ground over the last part of it.
    pub full: f32,
    /// How far off the farthest blades still show, or 0 for no blades.
    pub most: f32,
}

/// The share of [`Reach::most`] from which the farthest blades start to go: each of
/// them goes at its own distance between this and all of it, so the grass thins out
/// with no edge. The ground's shade under the blades fades out over the same span.
pub(crate) const GRASS_THINS: f32 = 0.5;

/// How tall the tallest blade is at `GrassLength` 1, in studs. A blade is 0.35 to 1
/// times this, times 0.3 and 0.7 of `GrassLength`.
pub(crate) const BLADE_STUDS: f32 = 4.4;

/// How many chunks' blades are worked out in one frame at most.
pub(crate) const BUILDS_PER_FRAME: usize = 4;

/// How wide a cell of blades is, in studs: each is drawn by itself, its share of
/// blades set by its own distance.
pub(crate) const CELL_STUDS: f32 = 32.0;

/// How much nearer than it is a chunk's blades are worked out for, in studs, so that
/// a camera moving towards it does not have them worked out again at once.
const BUILD_AHEAD: f32 = 48.0;

/// Bytes in one blade on the device: where its root is, as three floats, and four
/// numbers from 0 to 1 as bytes: its rank, which way it faces, how tall it is and
/// how light.
pub(crate) const BLADE_BYTES: usize = 16;

/// A number from 0 to 1 from a whole number, the same each time.
fn hash(mut h: u32) -> f32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846c_a68b);
    h ^= h >> 16;
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// A whole number for a place, the same for the same place in any chunk's mesh.
fn place_seed(p: [f32; 3]) -> u32 {
    let q = p.map(|v| (v * 8.0).round() as i32 as u32);
    q[0].wrapping_mul(73_856_093) ^ q[1].wrapping_mul(19_349_663) ^ q[2].wrapping_mul(83_492_791)
}

/// A run of blades in one cell of a chunk, ranked, and the box round their roots.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cell {
    /// The first blade, counted in blades from the start of the chunk's.
    pub first: u32,
    pub count: u32,
    pub low: [f32; 3],
    pub high: [f32; 3],
}

/// The blades on a chunk's ground, as the device takes them, and the cells they are
/// in. Within a cell the blades are ranked: the first are drawn farthest off, so
/// drawing the first part of them thins the grass evenly.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sown {
    pub bytes: Vec<u8>,
    pub cells: Vec<Cell>,
    /// The ranks kept: those below this, out of 256.
    pub kept: u16,
}

impl Sown {
    /// How many blades there are.
    pub fn count(&self) -> usize {
        self.bytes.len() / BLADE_BYTES
    }

    /// How many of a cell's blades are drawn when it is `distance` studs from the
    /// camera.
    pub fn drawn(&self, cell: &Cell, distance: f32, reach: Reach) -> u32 {
        let all = cell.count as f32 * 256.0 / f32::from(self.kept.max(1));
        ((all * share_drawn(distance, reach)).ceil() as u32).min(cell.count)
    }
}

/// A blade as it is found: its cell, its rank, its root and its bytes.
type Found = ([i32; 3], u8, [f32; 3], [u8; BLADE_BYTES]);

/// The ranks a chunk `distance` studs from the camera draws: those below this, out of
/// 256.
pub(crate) fn ranks_wanted(distance: f32, reach: Reach) -> u16 {
    (share_drawn(distance, reach) * 256.0)
        .ceil()
        .clamp(0.0, 256.0) as u16
}

/// The blades on a chunk's ground of rank below `kept`, out of 256. Blades grow in
/// tufts on each triangle of grass no steeper than 45 degrees, as many as its
/// area holds, wherever the corner nearest them is grass too.
pub(crate) fn blades(triangles: &TerrainTriangles, kept: u16) -> Sown {
    let mut found: Vec<Found> = Vec::new();
    for (t, corners) in triangles.indices.chunks_exact(3).enumerate() {
        if triangles.triangle_materials.get(t).copied() != Some(GRASS_MATERIAL) {
            continue;
        }
        let p = [corners[0], corners[1], corners[2]].map(|c: u32| {
            triangles
                .positions
                .get(c as usize)
                .copied()
                .unwrap_or_default()
        });
        let e1: [f32; 3] = std::array::from_fn(|a| p[1][a] - p[0][a]);
        let e2: [f32; 3] = std::array::from_fn(|a| p[2][a] - p[0][a]);
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let twice = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if twice <= 1e-6 || n[1] / twice < BLADES_UP {
            continue;
        }
        let material = |k: usize| {
            let m = triangles
                .materials
                .get(corners[k] as usize)
                .copied()
                .unwrap_or(GRASS_MATERIAL);
            if usize::from(m) < crate::TERRAIN_MATERIALS {
                m
            } else {
                GRASS_MATERIAL
            }
        };
        let seed =
            place_seed(p[0]) ^ place_seed(p[1]).rotate_left(11) ^ place_seed(p[2]).rotate_left(22);
        let wanted = 0.5 * twice * BLADES_PER_STUD / BLADES_PER_TUFT;
        let tufts = (wanted + hash(seed)).floor() as u32;
        for i in 0..tufts {
            let s = seed.wrapping_add(i.wrapping_mul(0x9e37_79b9));
            let (mut u, mut v) = (hash(s ^ 0x1234_5678), hash(s ^ 0x0bad_cafe));
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let w = 1.0 - u - v;
            let nearest = if w >= u && w >= v {
                0
            } else if u >= v {
                1
            } else {
                2
            };
            if material(nearest) != GRASS_MATERIAL {
                continue;
            }
            let middle: [f32; 3] = std::array::from_fn(|a| p[0][a] + u * e1[a] + v * e2[a]);
            let many = 1 + (hash(s ^ 0x2468_ace0) * 2.0 * (BLADES_PER_TUFT - 1.0) + 0.5) as u32;
            for b in 0..many {
                let s = s ^ b.wrapping_mul(0x85eb_ca6b).wrapping_add(0x27d4_eb2f);
                let byte = |salt: u32| (hash(s ^ salt) * 255.0).round() as u8;
                let rank = byte(0x5151_5151);
                if u16::from(rank) >= kept {
                    continue;
                }
                let angle = hash(s ^ 0x0f0f_0f0f) * std::f32::consts::TAU;
                let off = TUFT_STUDS * hash(s ^ 0x7070_7070).sqrt();
                let at = [
                    middle[0] + off * angle.cos(),
                    middle[1],
                    middle[2] + off * angle.sin(),
                ];
                let mut bytes = [0u8; BLADE_BYTES];
                for (a, value) in at.iter().enumerate() {
                    bytes[4 * a..4 * a + 4].copy_from_slice(&value.to_le_bytes());
                }
                bytes[12..].copy_from_slice(&[
                    rank,
                    byte(0x7777_0001),
                    byte(0x3333_0002),
                    byte(0x1111_0003),
                ]);
                let cell = at.map(|v| (v / CELL_STUDS).floor() as i32);
                found.push((cell, rank, at, bytes));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut sown = Sown {
        bytes: Vec::with_capacity(found.len() * BLADE_BYTES),
        cells: Vec::new(),
        kept,
    };
    let mut last = None;
    for (i, (cell, _, root, bytes)) in found.iter().enumerate() {
        if last != Some(*cell) {
            last = Some(*cell);
            sown.cells.push(Cell {
                first: i as u32,
                count: 0,
                low: *root,
                high: *root,
            });
        }
        if let Some(c) = sown.cells.last_mut() {
            c.count += 1;
            for (a, v) in root.iter().enumerate() {
                c.low[a] = c.low[a].min(*v);
                c.high[a] = c.high[a].max(*v);
            }
        }
        sown.bytes.extend_from_slice(bytes);
    }
    sown
}

/// The share of blades drawn `distance` studs from the camera: those whose reach is
/// further. All within [`Reach::full`], then falling as the distance grows, to none at
/// [`Reach::most`].
pub(crate) fn share_drawn(distance: f32, reach: Reach) -> f32 {
    if distance >= reach.most {
        0.0
    } else {
        (reach.full / distance.max(1e-3)).min(1.0)
    }
}

/// How far a box is from a point, in studs: 0 inside it.
pub(crate) fn box_distance(low: [f32; 3], high: [f32; 3], eye: [f32; 3]) -> f32 {
    (0..3)
        .map(|a| (low[a] - eye[a]).max(eye[a] - high[a]).max(0.0).powi(2))
        .sum::<f32>()
        .sqrt()
}

/// What the terrain shader is told of the grass: the wind, then how long the grass is,
/// or 0 where it is not drawn.
pub(crate) fn grass_floats(grass: Option<Grass>) -> [f32; 4] {
    match grass {
        Some(Grass { length, wind }) => [wind[0], wind[1], wind[2], length.clamp(0.1, 1.0)],
        None => [0.0; 4],
    }
}

/// The box of a chunk, in studs.
fn chunk_box(at: [i32; 3]) -> ([f32; 3], [f32; 3]) {
    let low = at.map(|c| c as f32 * TERRAIN_CHUNK_STUDS);
    (low, low.map(|v| v + TERRAIN_CHUNK_STUDS))
}

/// What is kept of one chunk's grass: the chunk it was made from, the ranks made, and
/// what was made, if it has any grass.
struct Patch<T> {
    from: Rc<TerrainChunk>,
    kept: u16,
    made: Option<T>,
}

/// The grass kept for the chunks near the camera, each made from its chunk's ground
/// and made again only when the chunk changes or the camera comes near enough to want
/// more of its blades. `T` is what is made of a chunk's blades: buffers on the device,
/// or anything for a test.
pub(crate) struct Lawn<T> {
    patches: HashMap<[i32; 3], Patch<T>>,
}

impl<T> Default for Lawn<T> {
    fn default() -> Self {
        Lawn {
            patches: HashMap::new(),
        }
    }
}

impl<T> Lawn<T> {
    /// Brings the grass up to `mesh` seen from `eye`. A chunk of full detail within
    /// reach whose grass is not made, was made from another chunk or with fewer ranks
    /// than its distance now wants, is made with `make`, given the ranks to keep, at
    /// most [`BUILDS_PER_FRAME`] of them nearest first; one taken out of the mesh,
    /// changed to less detail or well out of reach is let go. Says how many chunks
    /// still want their grass made.
    pub fn follow(
        &mut self,
        mesh: &TerrainMesh,
        eye: [f32; 3],
        reach: Reach,
        make: impl FnMut([i32; 3], &TerrainChunk, u16) -> Option<T>,
    ) -> usize {
        let mut built = 0;
        let mut more = || {
            built += 1;
            built <= BUILDS_PER_FRAME
        };
        self.follow_within(mesh, eye, reach, &mut more, make)
    }

    /// [`follow`](Self::follow), making grass while `more` says so, asked before each
    /// chunk, in place of a few chunks.
    pub fn follow_within(
        &mut self,
        mesh: &TerrainMesh,
        eye: [f32; 3],
        reach: Reach,
        more: &mut dyn FnMut() -> bool,
        mut make: impl FnMut([i32; 3], &TerrainChunk, u16) -> Option<T>,
    ) -> usize {
        self.patches.retain(|at, _| {
            let (low, high) = chunk_box(*at);
            mesh.chunk(*at).is_some_and(|now| now.level == 0)
                && box_distance(low, high, eye) < reach.most + 64.0
        });
        let mut wanted: Vec<(f32, [i32; 3], &Rc<TerrainChunk>)> = Vec::new();
        for (at, chunk) in mesh.chunks() {
            if chunk.level != 0 {
                continue;
            }
            let (low, high) = chunk_box(at);
            let distance = box_distance(low, high, eye);
            if distance >= reach.most + 16.0 {
                continue;
            }
            let ranks = ranks_wanted(distance, reach).max(1);
            if !matches!(self.patches.get(&at), Some(patch) if Rc::ptr_eq(&patch.from, chunk) && patch.kept >= ranks)
            {
                wanted.push((distance, at, chunk));
            }
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut left = wanted.len();
        for (distance, at, chunk) in wanted {
            if !more() {
                break;
            }
            left -= 1;
            let kept = ranks_wanted((distance - BUILD_AHEAD).max(0.0), reach).max(1);
            let made = make(at, chunk, kept);
            self.patches.insert(
                at,
                Patch {
                    from: Rc::clone(chunk),
                    kept,
                    made,
                },
            );
        }
        left
    }

    /// Lets every chunk's grass go.
    pub fn clear(&mut self) {
        self.patches.clear();
    }

    /// What is made of each chunk with grass, by its place.
    pub fn made(&self) -> impl Iterator<Item = ([i32; 3], &T)> + '_ {
        self.patches
            .iter()
            .filter_map(|(at, patch)| patch.made.as_ref().map(|made| (*at, made)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAR: Reach = Reach {
        full: 26.0,
        most: 360.0,
    };

    /// A flat square of ground `side` studs across at height `y`, of a material,
    /// facing up or down.
    fn square(side: f32, y: f32, material: u8, up: bool) -> TerrainTriangles {
        let indices = if up {
            vec![0, 2, 1, 0, 3, 2]
        } else {
            vec![0, 1, 2, 0, 2, 3]
        };
        TerrainTriangles {
            positions: vec![
                [0.0, y, 0.0],
                [side, y, 0.0],
                [side, y, side],
                [0.0, y, side],
            ],
            normals: vec![[0.0, if up { 1.0 } else { -1.0 }, 0.0]; 4],
            ups: Vec::new(),
            materials: vec![material; 4],
            indices,
            triangle_materials: vec![material; 2],
        }
    }

    #[test]
    fn blades_grow_only_on_the_tops_of_grass() {
        let grass = blades(&square(40.0, 5.0, GRASS_MATERIAL, true), 256);
        let expected = 1600.0 * BLADES_PER_STUD;
        let n = grass.count() as f32;
        assert!((n - expected).abs() < expected * 0.1, "{n}");
        // Each root is on the square, give or take its tuft.
        for blade in grass.bytes.chunks_exact(BLADE_BYTES) {
            let f = |i: usize| f32::from_le_bytes(blade[4 * i..4 * i + 4].try_into().unwrap());
            let on = -TUFT_STUDS..=40.0 + TUFT_STUDS;
            assert!(on.contains(&f(0)) && on.contains(&f(2)));
            assert_eq!(f(1), 5.0);
        }
        // In cells of their own, which hold every blade once, each ranked, so the
        // first are the blades drawn farthest.
        assert!(grass.cells.len() >= 4);
        assert_eq!(
            grass.cells.iter().map(|c| c.count as usize).sum::<usize>(),
            grass.count()
        );
        for cell in &grass.cells {
            let blades = &grass.bytes[cell.first as usize * BLADE_BYTES..]
                [..cell.count as usize * BLADE_BYTES];
            let ranks: Vec<u8> = blades.chunks_exact(BLADE_BYTES).map(|b| b[12]).collect();
            assert!(ranks.windows(2).all(|w| w[0] <= w[1]));
            assert!(cell.high[0] - cell.low[0] <= CELL_STUDS);
        }
        // Not on the underside of grass, nor on leafy grass (17), nor a slot of a
        // place's own based on grass (21).
        assert_eq!(
            blades(&square(10.0, 5.0, GRASS_MATERIAL, false), 256).count(),
            0
        );
        assert_eq!(blades(&square(10.0, 5.0, 17, true), 256).count(), 0);
        assert_eq!(blades(&square(10.0, 5.0, 21, true), 256).count(), 0);
        // On a slope of up to 45 degrees and no steeper, as in Studio.
        let slope = |degrees: f32| {
            let mut ramp = square(10.0, 0.0, GRASS_MATERIAL, true);
            for p in &mut ramp.positions {
                p[1] = p[0] * degrees.to_radians().tan();
            }
            blades(&ramp, 256).count()
        };
        assert!(slope(44.0) > 0);
        assert_eq!(slope(46.0), 0);
        // The same ground gives the same blades.
        assert_eq!(grass, blades(&square(40.0, 5.0, GRASS_MATERIAL, true), 256));
        // Keeping fewer ranks keeps the first of them.
        let few = blades(&square(40.0, 5.0, GRASS_MATERIAL, true), 64);
        let share = few.count() as f32 / n;
        assert!((share - 0.25).abs() < 0.04, "{share}");
        assert!(few.bytes.chunks_exact(BLADE_BYTES).all(|b| b[12] < 64));
    }

    #[test]
    fn farther_grass_draws_fewer_blades() {
        assert_eq!(share_drawn(0.0, FAR), 1.0);
        assert_eq!(share_drawn(FAR.full, FAR), 1.0);
        assert!((share_drawn(FAR.full * 4.0, FAR) - 0.25).abs() < 1e-6);
        assert_eq!(share_drawn(FAR.most, FAR), 0.0);
        assert_eq!(ranks_wanted(0.0, FAR), 256);
        assert_eq!(ranks_wanted(FAR.full * 2.0, FAR), 128);
        // Drawn less far, half as many show past where all do, and none past its end.
        let near = Reach {
            full: FAR.full / 2.0,
            most: 180.0,
        };
        assert_eq!(ranks_wanted(FAR.full * 2.0, near), 64);
        assert_eq!(share_drawn(180.0, near), 0.0);
        // A cell made with half the ranks draws all it has at that distance, and
        // half of them twice as far.
        let sown = blades(&square(40.0, 5.0, GRASS_MATERIAL, true), 128);
        let cell = &sown.cells[0];
        assert_eq!(sown.drawn(cell, FAR.full * 2.0, FAR), cell.count);
        let half = sown.drawn(cell, FAR.full * 4.0, FAR) as f32 / cell.count as f32;
        assert!((half - 0.5).abs() < 0.02, "{half}");
    }

    #[test]
    fn the_wind_and_the_grass_s_length_reach_the_shader() {
        let windy = Grass {
            length: 0.4,
            wind: [12.0, 0.0, -5.0],
        };
        assert_eq!(grass_floats(Some(windy)), [12.0, 0.0, -5.0, 0.4]);
        // `GrassLength` scales the blades, held to its range.
        let long = Grass {
            length: 3.0,
            ..windy
        };
        assert_eq!(grass_floats(Some(long))[3], 1.0);
        // With `Decoration` off, the shader is told there is none.
        assert_eq!(grass_floats(None), [0.0; 4]);
    }

    /// A number the blade shader sets as a constant, read from its source.
    fn shader_number(name: &str) -> f32 {
        let source = include_str!("grass.wgsl");
        let line = source
            .lines()
            .find(|line| line.starts_with(&format!("const {name}: f32 = ")))
            .unwrap_or_else(|| panic!("no `{name}` in grass.wgsl"));
        line.split('=')
            .nth(1)
            .unwrap()
            .trim()
            .trim_end_matches(';')
            .parse()
            .unwrap()
    }

    /// How far the blade shader leans grass from upright, in degrees, in a wind of
    /// `speed` studs a second: the rule it follows, with its own numbers.
    fn wind_lean(speed: f32) -> f32 {
        let strength = 1.0 - (-speed / shader_number("LEAN_EASE")).exp();
        (shader_number("LEAN_MOST") * strength).to_degrees()
    }

    #[test]
    fn grass_leans_with_the_wind_as_far_as_it_does_in_studio() {
        // Studio's blades stand with no wind. Their lean grows fast and stops: about half
        // of it in 5 studs a second, nearly all in 15 and all in 30, no more in 60 or
        // 120, where the grass stands at about 0.6 of its height, a lean of about 54
        // degrees from upright.
        assert_eq!(wind_lean(0.0), 0.0);
        let most = wind_lean(1000.0);
        assert!((50.0..58.0).contains(&most), "{most}");
        let share = |speed| wind_lean(speed) / most;
        assert!((0.4..0.6).contains(&share(5.0)), "{}", share(5.0));
        assert!((0.85..0.95).contains(&share(15.0)), "{}", share(15.0));
        assert!(share(30.0) > 0.98, "{}", share(30.0));
        assert!(most - wind_lean(60.0) < 0.1);
        // On its own, with no wind, a blade sways about 9 degrees either way; in wind it
        // flutters by less than its lean.
        let calm = shader_number("CALM_SWAY").to_degrees();
        assert!((7.0..11.0).contains(&calm), "{calm}");
        assert!(shader_number("FLUTTER").to_degrees() < most / 3.0);
        assert!(shader_number("LEAN_LAST") < std::f32::consts::FRAC_PI_2);
    }

    fn chunk(material: u8) -> TerrainChunk {
        TerrainChunk {
            solid: square(10.0, 5.0, material, true),
            ..Default::default()
        }
    }

    #[test]
    fn grass_is_made_nearest_first_while_a_budget_lasts() {
        let mut mesh = TerrainMesh::new();
        for x in 0..3 {
            mesh.set([x, 0, 0], chunk(GRASS_MATERIAL));
        }
        let mut lawn: Lawn<()> = Lawn::default();
        let eye = [0.0, 10.0, 64.0];
        let mut made = Vec::new();
        let mut left = 2;
        let mut more = || {
            left -= 1;
            left >= 0
        };
        let waiting = lawn.follow_within(&mesh, eye, FAR, &mut more, |at, _, _| {
            made.push(at);
            Some(())
        });
        assert_eq!(made, [[0, 0, 0], [1, 0, 0]]);
        assert_eq!(waiting, 1);
        // With nothing to spend, nothing is made, and what waits is still told.
        assert_eq!(
            lawn.follow_within(&mesh, eye, FAR, &mut || false, |_, _, _| None),
            1
        );
        assert_eq!(lawn.follow(&mesh, eye, FAR, |_, _, _| Some(())), 0);
    }

    #[test]
    fn a_chunk_s_blades_are_made_again_only_when_its_mesh_changes_or_more_are_wanted() {
        let mut mesh = TerrainMesh::new();
        mesh.set([0, 0, 0], chunk(GRASS_MATERIAL));
        mesh.set([1, 0, 0], chunk(GRASS_MATERIAL));
        // Far off: no grass is made.
        mesh.set([9, 0, 0], chunk(GRASS_MATERIAL));
        // Of less detail: none either.
        let mut coarse = chunk(GRASS_MATERIAL);
        coarse.level = 1;
        mesh.set([0, 0, 1], coarse);
        let mut lawn: Lawn<usize> = Lawn::default();
        let made = std::cell::RefCell::new(Vec::new());
        let eye = [64.0, 10.0, 64.0];
        let mut make = |at: [i32; 3], chunk: &TerrainChunk, kept: u16| {
            made.borrow_mut().push((at, kept));
            Some(blades(&chunk.solid, kept).count())
        };
        lawn.follow(&mesh, eye, FAR, &mut make);
        lawn.follow(&mesh, eye, FAR, &mut make);
        assert_eq!(*made.borrow(), [([0, 0, 0], 256), ([1, 0, 0], 256)]);
        // One chunk changes: it alone is made again.
        mesh.set([1, 0, 0], chunk(GRASS_MATERIAL));
        lawn.follow(&mesh, eye, FAR, &mut make);
        assert_eq!(made.borrow().len(), 3);
        assert_eq!(lawn.made().count(), 2);
        // A chunk with no grass is made once, and has nothing to draw.
        mesh.set([0, 0, 0], chunk(17));
        lawn.follow(&mesh, eye, FAR, &mut make);
        lawn.follow(&mesh, eye, FAR, &mut make);
        assert_eq!(made.borrow().len(), 4);
        // The camera moves away: the grass is let go.
        lawn.follow(&mesh, [5000.0, 0.0, 0.0], FAR, &mut make);
        assert_eq!(lawn.made().count(), 0);
        // Seen from far off, a chunk keeps only the ranks its distance wants, and is
        // made again with more as the camera comes near.
        made.borrow_mut().clear();
        let ranks = || -> Vec<u16> {
            made.borrow()
                .iter()
                .filter(|(at, _)| *at == [1, 0, 0])
                .map(|(_, kept)| *kept)
                .collect()
        };
        let far = [192.0, 10.0, 128.0 + 200.0];
        lawn.follow(&mesh, far, FAR, &mut make);
        lawn.follow(&mesh, far, FAR, &mut make);
        let first = ranks();
        assert!(first.len() == 1 && first[0] < 256, "{first:?}");
        lawn.follow(&mesh, [192.0, 10.0, 128.0 + 30.0], FAR, &mut make);
        let then = ranks();
        assert!(then.len() == 2 && then[1] > first[0], "{then:?}");
    }
}
