//! Writing to a grid: the voxels it then holds, what it says changed, and its bytes.

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::Value;
use placewright_terrain::{mesh_chunk, ChunkMesh, Grid, Material, Voxel};

fn fixture_bytes() -> Vec<u8> {
    let (model, terrain) = placewright_testkit::places::terrain_place();
    let Value::Bytes(grid) = model.get(terrain, "SmoothGrid").unwrap() else {
        panic!("SmoothGrid is not bytes");
    };
    grid.to_vec()
}

/// Numbers that look random and are the same on every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: i32) -> i32 {
        (self.next() % limit as u64) as i32
    }

    fn voxel(&mut self) -> Voxel {
        match self.below(6) {
            0 => Voxel::EMPTY,
            1 => Voxel {
                material: Material::AIR,
                solid: 0,
                liquid: 1 + self.below(255) as u8,
            },
            2 => Voxel {
                material: Material(2 + self.below(21) as u8),
                solid: 1 + self.below(255) as u8,
                liquid: 1 + self.below(255) as u8,
            },
            3 => Voxel {
                material: Material(2 + self.below(21) as u8),
                solid: 1 + self.below(255) as u8,
                liquid: 0,
            },
            _ => Voxel::full(Material(2 + self.below(21) as u8)),
        }
    }
}

#[test]
fn a_grid_written_out_reads_back_the_same() {
    let bytes = fixture_bytes();
    let grid = Grid::decode(&bytes).unwrap();
    let written = grid.encode();
    assert_eq!(Grid::decode(&written).unwrap(), grid);
    // Not a byte more than Studio wrote for the same voxels.
    assert!(
        written.len() <= bytes.len(),
        "{} bytes against Studio's {}",
        written.len(),
        bytes.len()
    );
    assert_eq!(Grid::decode(&Grid::new().encode()).unwrap(), Grid::new());
}

#[test]
fn writes_hold_what_a_plain_map_holds() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let mut grid = Grid::new();
    let mut plain: BTreeMap<[i32; 3], Voxel> = BTreeMap::new();
    let put = |plain: &mut BTreeMap<[i32; 3], Voxel>, at: [i32; 3], voxel: Voxel| {
        if voxel == Voxel::EMPTY {
            plain.remove(&at);
        } else {
            plain.insert(at, voxel);
        }
    };
    for round in 0..300 {
        let low: [i32; 3] = std::array::from_fn(|_| dice.below(90) - 45);
        match round % 4 {
            0 => {
                let voxel = dice.voxel();
                grid.set(low, voxel);
                put(&mut plain, low, voxel);
            }
            1 | 2 => {
                // Some boxes are big enough to hold whole chunks.
                let reach = if round % 8 == 1 { 70 } else { 9 };
                let high: [i32; 3] = std::array::from_fn(|a| low[a] + dice.below(reach));
                let voxel = dice.voxel();
                grid.fill(low, high, voxel);
                for x in low[0]..=high[0] {
                    for y in low[1]..=high[1] {
                        for z in low[2]..=high[2] {
                            put(&mut plain, [x, y, z], voxel);
                        }
                    }
                }
            }
            _ => {
                let high: [i32; 3] = std::array::from_fn(|a| low[a] + dice.below(12));
                let swap = dice.voxel();
                let change = |at: [i32; 3], old: Voxel| {
                    if (at[0] + at[1] + at[2]) % 3 == 0 {
                        swap
                    } else {
                        old
                    }
                };
                grid.edit(low, high, change);
                for x in low[0]..=high[0] {
                    for y in low[1]..=high[1] {
                        for z in low[2]..=high[2] {
                            let at = [x, y, z];
                            let old = plain.get(&at).copied().unwrap_or(Voxel::EMPTY);
                            put(&mut plain, at, change(at, old));
                        }
                    }
                }
            }
        }
    }
    let check = |grid: &Grid| {
        let mut seen = 0;
        let (mut solid, mut liquid) = (0u32, 0u32);
        grid.read([-64; 3], [127; 3], |at, voxel| {
            assert_eq!(
                voxel,
                plain.get(&at).copied().unwrap_or(Voxel::EMPTY),
                "{at:?}"
            );
            assert_eq!(voxel, grid.voxel(at), "{at:?}");
            seen += usize::from(voxel != Voxel::EMPTY);
            solid += u32::from(voxel.is_solid());
            liquid += u32::from(voxel.is_liquid());
        });
        assert_eq!(seen, plain.len());
        let counted = grid.chunks().fold((0, 0), |sum, (_, chunk)| {
            assert!(!chunk.is_empty());
            (sum.0 + chunk.solid_voxels(), sum.1 + chunk.liquid_voxels())
        });
        assert_eq!(counted, (solid, liquid));
    };
    check(&grid);
    // Packed, and through bytes, it is the same grid.
    let mut packed = grid.clone();
    packed.pack();
    check(&packed);
    assert_eq!(packed, grid);
    assert_eq!(Grid::decode(&grid.encode()).unwrap(), grid);
    grid.fill([-200; 3], [200; 3], Voxel::EMPTY);
    assert!(grid.is_empty());
}

#[test]
fn a_write_marks_only_what_it_changes() {
    let grass = Voxel::full(Material::GRASS);
    let mut grid = Grid::new();
    grid.fill([0, 0, 0], [63, 31, 31], grass);
    let seen = grid.revision();
    assert_eq!(grid.changed_since(seen).count(), 0);
    assert_eq!(grid.meshes_changed_since(seen).count(), 0);

    // In the middle of a chunk: that chunk alone.
    grid.set([10, 10, 10], Voxel::EMPTY);
    assert_eq!(grid.changed_since(seen).collect::<Vec<_>>(), [[0, 0, 0]]);
    assert_eq!(
        grid.meshes_changed_since(seen).collect::<Vec<_>>(),
        [[0, 0, 0]]
    );

    // Writing what is there already changes nothing.
    let seen = grid.revision();
    grid.set([10, 10, 10], Voxel::EMPTY);
    grid.fill([32, 0, 0], [63, 31, 31], grass);
    grid.edit([0, 0, 0], [63, 31, 31], |_, old| old);
    assert_eq!(grid.changed_since(seen).count(), 0);
    assert_eq!(grid.meshes_changed_since(seen).count(), 0);

    // At a chunk's corner: the meshes of the eight chunks that meet there.
    grid.set([0, 0, 0], Voxel::EMPTY);
    assert_eq!(grid.changed_since(seen).collect::<Vec<_>>(), [[0, 0, 0]]);
    let meshes: BTreeSet<[i32; 3]> = grid.meshes_changed_since(seen).collect();
    assert_eq!(meshes.len(), 8);
    assert!(meshes.contains(&[-1, -1, -1]) && meshes.contains(&[0, 0, 0]));

    // Each later change has a later revision, and an older one is not told again.
    let seen = grid.revision();
    grid.set([40, 10, 10], Voxel::EMPTY);
    assert!(grid.revision() > seen);
    assert_eq!(grid.changed_since(seen).collect::<Vec<_>>(), [[1, 0, 0]]);
    // From the start it is every chunk, each once.
    let all: Vec<[i32; 3]> = grid.changed_since(0).collect();
    assert_eq!(all.len(), 2);
}

#[test]
fn meshing_only_changed_chunks_gives_the_whole_mesh() {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let mut grid = Grid::new();
    grid.fill([-40, -20, -40], [40, 3, 40], Voxel::full(Material::GRASS));
    let mut meshes: BTreeMap<[i32; 3], ChunkMesh> = BTreeMap::new();
    let mut seen = 0;
    for round in 0..40 {
        let now = grid.revision();
        for chunk in grid.meshes_changed_since(seen).collect::<Vec<_>>() {
            meshes.insert(chunk, mesh_chunk(&grid, chunk));
        }
        seen = now;
        // Every chunk's mesh is what meshing it afresh gives.
        if round % 8 == 7 {
            for x in -3..=2 {
                for y in -3..=2 {
                    for z in -3..=2 {
                        let fresh = mesh_chunk(&grid, [x, y, z]);
                        let kept = meshes.get(&[x, y, z]).cloned().unwrap_or_default();
                        assert_eq!(kept, fresh, "chunk {:?} in round {round}", [x, y, z]);
                    }
                }
            }
        }
        let low: [i32; 3] = [
            dice.below(80) - 40,
            dice.below(34) - 20,
            dice.below(80) - 40,
        ];
        let high: [i32; 3] = std::array::from_fn(|a| low[a] + dice.below(4));
        let voxel = dice.voxel();
        grid.fill(low, high, voxel);
    }
}

#[test]
fn changed_chunks_carry_a_grid_to_another() {
    let mut dice = Dice(0x1234_5678_9abc_def1);
    let mut server = Grid::decode(&fixture_bytes()).unwrap();
    let mut client = Grid::new();
    let mut sent = 0;
    let mut bytes_sent = Vec::new();
    for round in 0..6 {
        let now = server.revision();
        let changed: Vec<[i32; 3]> = server.changed_since(sent).collect();
        let bytes = server.encode_chunks(changed);
        sent = now;
        bytes_sent.push(bytes.len());
        client.apply(&bytes).unwrap();
        assert_eq!(client, server, "round {round}");
        let low: [i32; 3] = [
            dice.below(200) - 100,
            dice.below(20) - 14,
            dice.below(200) - 100,
        ];
        let high: [i32; 3] = std::array::from_fn(|a| low[a] + dice.below(40));
        let voxel = if round % 2 == 0 {
            Voxel::EMPTY
        } else {
            dice.voxel()
        };
        server.fill(low, high, voxel);
    }
    // The first carries the whole grid; a later one only what a write touched.
    assert!(
        bytes_sent[1..].iter().all(|n| *n * 4 < bytes_sent[0]),
        "{bytes_sent:?}"
    );
    // Bytes that cannot be read change nothing.
    let before = client.clone();
    let mut bad = server.encode();
    bad.truncate(bad.len() - 3);
    assert!(client.apply(&bad).is_err());
    assert_eq!(client, before);
    // A whole other grid: only the chunks that differ count as changed.
    let seen = client.revision();
    let mut other = client.clone();
    other.set([0, 0, 0], Voxel::full(Material(5)));
    other.set([500, 0, 0], Voxel::EMPTY);
    client.assign(other.clone());
    assert_eq!(client, other);
    assert!(client.changed_since(seen).count() <= 2);
}

#[test]
fn a_live_grid_reads_new_bytes_and_keeps_its_writes() {
    use placewright_terrain::Live;
    use std::rc::Rc;
    let first: Rc<[u8]> = fixture_bytes().into();
    let mut live = Live::default();
    live.sync(&first);
    assert_eq!(live.grid().chunk_count(), 512);
    // The same value again changes nothing: a write stays.
    live.grid_mut()
        .set([0, 100, 0], Voxel::full(Material::GRASS));
    let seen = live.grid().revision();
    live.sync(&first);
    assert_eq!(live.grid().changed_since(seen).count(), 0);
    assert!(live.grid().voxel([0, 100, 0]).is_solid());
    // Its bytes hold the write, are made once, and handed back change nothing.
    let bytes = live.bytes();
    assert!(Rc::ptr_eq(&bytes, &live.bytes()));
    assert_eq!(Grid::decode(&bytes).unwrap(), *live.grid());
    live.sync(&bytes);
    assert_eq!(live.grid().changed_since(seen).count(), 0);
    live.grid_mut()
        .set([0, 101, 0], Voxel::full(Material::GRASS));
    assert!(!Rc::ptr_eq(&bytes, &live.bytes()));
    // New bytes replace the grid; only chunks that differ count as changed.
    let seen = live.grid().revision();
    live.sync(&Rc::from(first.to_vec()));
    assert_eq!(
        live.grid().changed_since(seen).collect::<Vec<_>>(),
        [[0, 3, 0]]
    );
    assert!(!live.grid().voxel([0, 100, 0]).is_solid());
    // Bytes that cannot be read empty it and say why.
    live.sync(&Rc::from(vec![9u8, 9, 9]));
    assert!(live.grid().is_empty());
    assert!(live.take_error().is_some());
    assert!(live.take_error().is_none());
}

#[test]
fn a_mesh_with_less_detail_keeps_the_ground_where_it_is() {
    use placewright_terrain::Mesher;
    let mut grid = Grid::new();
    // A slab whose top voxels are at y 0 and 1, so the ground is at 10 studs, with a
    // hill on it.
    grid.fill([-64, -32, -64], [63, 1, 63], Voxel::full(Material::GRASS));
    grid.fill([8, 2, 8], [23, 9, 23], Voxel::full(Material(8)));
    let mut mesher = Mesher::new();
    assert_eq!(
        mesher.mesh_coarse(&grid, [0, 0, 0], 0),
        mesher.mesh(&grid, [0, 0, 0])
    );
    let full = mesher.mesh(&grid, [-1, 0, -1]).solid;
    let mut last = full.triangles();
    for level in 1..=3 {
        let coarse = mesher.mesh_coarse(&grid, [-1, 0, -1], level).solid;
        // Flat ground stays at its height, and takes far fewer triangles.
        let step = f32::from(1u8 << level) * 4.0;
        for place in &coarse.positions {
            let inside = (-100.0..0.0).contains(&place[0]) && (-100.0..0.0).contains(&place[2]);
            assert!(
                !inside || (place[1] - 10.0).abs() < 0.2,
                "level {level}: {place:?}"
            );
        }
        assert!(coarse.triangles() * 2 < last, "level {level}");
        last = coarse.triangles();
        // It laps one wide voxel over the chunk beside it.
        let reach = coarse.positions.iter().fold(f32::MIN, |m, p| m.max(p[0]));
        assert!(
            reach >= step * 0.5 && reach <= step * 1.5,
            "level {level}: {reach}"
        );
        // A chunk with nothing near has no mesh.
        assert!(mesher.mesh_coarse(&grid, [9, 9, 9], level).solid.is_empty());
        // The hill is still there, near its height of 42 studs.
        let hill = mesher.mesh_coarse(&grid, [0, 0, 0], level).solid;
        let top = hill.positions.iter().fold(f32::MIN, |m, p| m.max(p[1]));
        assert!((top - 42.0).abs() <= step * 0.5, "level {level}: {top}");
    }
}

#[test]
fn a_mesh_with_less_detail_shows_what_the_top_of_the_ground_is_made_of() {
    use placewright_terrain::Mesher;
    // Rock under two layers of grass, as hills often are.
    let mut grid = Grid::new();
    let rock = Material::from_name("Rock").unwrap();
    grid.fill([-64, -32, -64], [63, 5, 63], Voxel::full(rock));
    grid.fill([-64, 6, -64], [63, 7, 63], Voxel::full(Material::GRASS));
    let mut mesher = Mesher::new();
    for level in 1..=3 {
        let mesh = mesher.mesh_coarse(&grid, [0, 0, 0], level).solid;
        let tops: Vec<usize> = (0..mesh.triangles())
            .filter(|&t| {
                let corner = mesh.indices[3 * t] as usize;
                mesh.normals[corner][1] > 0.9 && mesh.positions[corner][1] > 20.0
            })
            .collect();
        assert!(!tops.is_empty(), "level {level}");
        for t in tops {
            assert_eq!(mesh.triangle_materials[t], Material::GRASS, "level {level}");
            for k in 0..3 {
                let corner = mesh.indices[3 * t + k] as usize;
                assert_eq!(mesh.materials[corner], Material::GRASS, "level {level}");
            }
        }
    }
}

#[test]
fn a_box_copied_and_pasted_is_as_voxel_by_voxel() {
    let mut dice = Dice(0x5eed);
    let mut grid = Grid::new();
    for _ in 0..60 {
        let low: [i32; 3] = std::array::from_fn(|_| dice.below(90) - 45);
        let high: [i32; 3] = std::array::from_fn(|a| low[a] + dice.below(40));
        let voxel = dice.voxel();
        grid.fill(low, high, voxel);
    }
    for round in 0..12 {
        let low: [i32; 3] = std::array::from_fn(|_| dice.below(80) - 45);
        let high: [i32; 3] = std::array::from_fn(|a| low[a] + dice.below(50));
        let to: [i32; 3] = std::array::from_fn(|_| dice.below(80) - 60);
        // Some reach past the terrain's edge, where nothing goes.
        let (reach, empties) = (50, round % 2 == 0);
        let copied = grid.copy(low, high);
        let before = grid.clone();
        grid.paste(&copied, low, high, to, reach, empties);
        for x in -64..64 {
            for y in -64..64 {
                for z in -64..64 {
                    let at = [x, y, z];
                    let from: [i32; 3] = std::array::from_fn(|a| at[a] - to[a] + low[a]);
                    let inside = (0..3).all(|a| {
                        low[a] <= from[a] && from[a] <= high[a] && (-reach..reach).contains(&at[a])
                    });
                    let new = before.voxel(from);
                    let wanted = if inside && (empties || new != Voxel::EMPTY) {
                        new
                    } else {
                        before.voxel(at)
                    };
                    assert_eq!(grid.voxel(at), wanted, "round {round} at {at:?}");
                }
            }
        }
    }
}
