//! Times joining three versions of a large terrain. Run with
//! `cargo run --release -p placewright-terrain --example join`, and a number of chunks
//! along a side to change the size from 32.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Timing needs a clock.

use std::time::Instant;

use placewright_terrain::join::{join, Side, Version};
use placewright_terrain::{Grid, Material, SlotLook, Slots, Voxel, CHUNK, NEW_PLACE_COLORS};

fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = work();
    println!(
        "{name:<44}{:>10.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    out
}

/// Digs and heaps `count` balls of 16 voxels across over part of the ground along X.
fn sculpt(version: &mut Version, seed: u64, count: usize, from: i32, to: i32, depth: i32) {
    let mut state = seed;
    let mut below = |limit: i32| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % limit as u64) as i32
    };
    for index in 0..count {
        let c = [from + below(to - from), 10 + below(24), below(depth)];
        let voxel = match index % 2 {
            0 => Voxel::EMPTY,
            _ => Voxel::full(Material(23)),
        };
        version
            .grid
            .edit(c.map(|v| v - 8), c.map(|v| v + 8), |at, old| {
                let far = (0..3).map(|a| (at[a] - c[a]).pow(2)).sum::<i32>();
                if far <= 64 {
                    voxel
                } else {
                    old
                }
            });
    }
}

fn main() {
    let side: i32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(32);
    let voxels = side * CHUNK;
    println!("{side} chunks a side: {} studs", voxels * 4);
    let mut common = Version {
        grid: Grid::new(),
        slots: Slots::default(),
        colors: NEW_PLACE_COLORS,
    };
    common
        .grid
        .edit([0, -16, 0], [voxels - 1, 47, voxels - 1], |at, _| {
            let (x, z) = (at[0] as f32, at[2] as f32);
            let top = 20.0
                + 14.0 * (x * 0.021).sin() * (z * 0.017).cos()
                + 5.0 * (x * 0.09 + z * 0.07).sin();
            let fill = (top - at[1] as f32).clamp(0.0, 1.0);
            Voxel {
                material: Material(if at[1] as f32 > top - 3.0 { 2 } else { 8 }),
                solid: (fill * 255.0) as u8,
                liquid: if fill < 1.0 && at[1] < 16 { 255 } else { 0 },
            }
        });
    common.grid.pack();
    println!("  chunks: {}", common.grid.chunk_count());

    // Each side works over two thirds of the ground, with a material of its own in one
    // slot, so they meet in the middle third.
    let (mut ours, mut theirs) = (common.clone(), common.clone());
    let count = (side * side * 2) as usize;
    for (version, seed, from, to, color) in [
        (&mut ours, 11, 0, voxels * 2 / 3, [200, 10, 10]),
        (&mut theirs, 12, voxels / 3, voxels, [10, 10, 200]),
    ] {
        version.slots.set(
            23,
            SlotLook {
                base: Material(8),
                variant: String::new(),
                color,
            },
        );
        sculpt(version, seed, count, from, to, voxels);
        version.grid.pack();
        println!("  balls: {count}");
    }

    let mut joining = timed("join", || join(&common, &ours, &theirs));
    let asked: usize = joining.areas().iter().map(|area| area.count()).sum();
    println!(
        "  areas: {}, voxels in them: {asked}, slots moved: {}",
        joining.areas().len(),
        joining.moved().len()
    );
    for index in 0..joining.areas().len() {
        joining.answer_area(index, [Side::Ours, Side::Theirs][index % 2]);
    }
    let joined = timed("the joined terrain", || joining.joined().unwrap());
    let borders = timed("borders", || joining.borders());
    println!("  borders: {}", borders.len());
    let bytes = timed("encode", || joined.grid.encode());
    println!("  bytes: {}", bytes.len());
    assert!(Grid::decode(&bytes).unwrap() == joined.grid);
}
