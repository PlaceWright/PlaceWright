//! Times the grid on a large terrain: making it, its bytes, its meshes, and many
//! writes. Run with `cargo run --release -p placewright-terrain --example bench`,
//! and a number of chunks along a side to change the size from 32.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Timing needs a clock.

use std::time::Instant;

use placewright_terrain::{mesh_chunk, Grid, Material, Voxel, CHUNK};

struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as i32
    }
}

fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = work();
    println!(
        "{name:<44}{:>10.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    out
}

/// Meshes every chunk whose mesh changed since a revision, and says how many
/// triangles they have.
fn mesh_changed(grid: &Grid, since: u64) -> (usize, usize) {
    let chunks: Vec<[i32; 3]> = grid.meshes_changed_since(since).collect();
    let mut triangles = 0;
    for chunk in &chunks {
        let mesh = mesh_chunk(grid, *chunk);
        triangles += mesh.solid.triangles() + mesh.water.triangles();
    }
    (chunks.len(), triangles)
}

fn main() {
    let side: i32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(32);
    let voxels = side * CHUNK;
    println!("{side} chunks a side: {} studs", voxels * 4);
    let height = |x: i32, z: i32| {
        let (x, z) = (x as f32, z as f32);
        20.0 + 14.0 * (x * 0.021).sin() * (z * 0.017).cos() + 5.0 * (x * 0.09 + z * 0.07).sin()
    };
    let mut grid = Grid::new();
    timed("make hills with edit", || {
        grid.edit([0, -16, 0], [voxels - 1, 47, voxels - 1], |at, _| {
            let top = height(at[0], at[2]);
            let fill = (top - at[1] as f32).clamp(0.0, 1.0);
            let water = if at[1] < 16 { 255 } else { 0 };
            Voxel {
                material: if at[1] as f32 > top - 3.0 {
                    Material::GRASS
                } else {
                    Material(8)
                },
                solid: (fill * 255.0) as u8,
                liquid: if fill < 1.0 { water } else { 0 },
            }
        });
    });
    timed("pack", || grid.pack());
    println!("  chunks: {}", grid.chunk_count());
    let bytes = timed("encode", || grid.encode());
    println!("  bytes: {}", bytes.len());
    let decoded = timed("decode", || Grid::decode(&bytes).unwrap());
    assert!(decoded == grid);
    let (chunks, triangles) = timed("mesh every chunk", || mesh_changed(&grid, 0));
    println!("  meshes: {chunks}, triangles: {triangles}");

    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let seen = grid.revision();
    timed("100,000 balls of 3 voxels across", || {
        for _ in 0..100_000 {
            let c = [dice.below(voxels), 10 + dice.below(24), dice.below(voxels)];
            let voxel = if dice.below(2) == 0 {
                Voxel::EMPTY
            } else {
                Voxel::full(Material(6))
            };
            grid.edit(c.map(|v| v - 1), c.map(|v| v + 1), |at, old| {
                let far = (0..3).map(|a| (at[a] - c[a]).pow(2)).sum::<i32>();
                if far <= 1 {
                    voxel
                } else {
                    old
                }
            });
        }
    });
    println!("  chunks changed: {}", grid.changed_since(seen).count());
    let (chunks, triangles) = timed("mesh what they changed", || mesh_changed(&grid, seen));
    println!("  meshes: {chunks}, triangles: {triangles}");

    // Many writes in one place, as a tool digging does, seen after each.
    let mut seen = grid.revision();
    let mut meshed = 0;
    timed("1,000 digs in one chunk, meshed each time", || {
        for _ in 0..1000 {
            let c = [
                40 + dice.below(20),
                14 + dice.below(10),
                40 + dice.below(20),
            ];
            grid.fill(c.map(|v| v - 2), c.map(|v| v + 2), Voxel::EMPTY);
            let now = grid.revision();
            meshed += mesh_changed(&grid, seen).0;
            seen = now;
        }
    });
    println!("  meshes: {meshed}");
    let seen = grid.revision();
    timed("1,000,000 single voxels in 16 chunks", || {
        for _ in 0..1_000_000 {
            let at = [dice.below(128), dice.below(32), dice.below(128)];
            grid.set(at, Voxel::full(Material(3 + dice.below(4) as u8)));
        }
    });
    let changed: Vec<[i32; 3]> = grid.changed_since(seen).collect();
    let part = timed("encode the chunks they changed", || {
        grid.encode_chunks(changed.iter().copied())
    });
    println!("  chunks: {}, bytes: {}", changed.len(), part.len());
    timed("fill the whole grid with air", || {
        grid.fill([-8, -16, -8], [voxels + 8, 47, voxels + 8], Voxel::EMPTY)
    });
    assert!(grid.is_empty());
}
