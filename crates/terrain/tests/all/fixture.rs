//! The terrain fixture, held to what Studio reads and ray casts in the same place.
//! `fixtures/places/04-terrain/record` holds Studio's side: `voxels.csv` from
//! `Terrain:ReadVoxelChannels`, `rays.csv` from `Workspace:Raycast` straight down.

use placewright_core::Value;
use placewright_terrain::{mesh_chunk, Grid, Material, Mesh};
use placewright_testkit::places::{self, TerrainRay};

/// What the place's `Terrain` keeps in a property of bytes.
pub fn stored(property: &str) -> Vec<u8> {
    let (model, terrain) = places::terrain_place();
    match model.get(terrain, property) {
        Ok(Value::Bytes(bytes)) => bytes.to_vec(),
        other => panic!("{property} is not bytes: {other:?}"),
    }
}

pub fn grid() -> Grid {
    Grid::decode(&stored("SmoothGrid")).unwrap()
}

#[test]
fn voxels_are_what_studio_reads() {
    let grid = grid();
    let record = places::text("04-terrain/record/voxels.csv");
    let mut chunks = 0;
    for line in record.lines().skip(1) {
        let n: Vec<i64> = line.split(',').map(|f| f.parse().unwrap()).collect();
        let at = [n[0] as i32, n[1] as i32, n[2] as i32];
        let chunk = grid.chunk(at).unwrap_or_else(|| panic!("no chunk {at:?}"));
        let (mut solid_voxels, mut solid, mut liquid, mut hash, mut index) =
            (0i64, 0i64, 0i64, 0i64, 0i64);
        chunk.for_each(|_, _, _, v| {
            solid_voxels += i64::from(v.is_solid());
            solid += i64::from(v.solid);
            liquid += i64::from(v.liquid);
            let material = i64::from(v.material.enum_value());
            hash =
                (hash * 31 + material + i64::from(v.solid) * 7 + i64::from(v.liquid) * 13 + index)
                    % 1_000_003;
            index += 1;
        });
        assert_eq!([solid_voxels, solid, liquid, hash], n[3..7], "chunk {at:?}");
        chunks += 1;
    }
    assert_eq!(chunks, 512);
    assert_eq!(grid.chunks().count(), 512);
}

#[test]
fn bad_bytes_are_errors_and_never_panics() {
    assert!(Grid::decode(&[]).unwrap().is_empty());
    assert!(Grid::decode(&[2, 5]).is_err());
    assert!(Grid::decode(&[1, 4]).is_err());
    assert!(Grid::decode(&[1, 5, 0, 0, 0]).is_err());
    // Every cut of a real grid's start, and the same with a byte changed.
    let grid = stored("SmoothGrid");
    for cut in (0..2000).step_by(7) {
        let _ = Grid::decode(&grid[..cut]);
        let mut changed = grid[..4000].to_vec();
        changed[cut] ^= 0xff;
        let _ = Grid::decode(&changed);
    }
}

/// Where a ray straight down from far above first meets a mesh, if it does.
fn drop_onto(mesh: &Mesh, x: f32, z: f32) -> Option<f32> {
    let mut best: Option<f32> = None;
    for t in mesh.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize]);
        let area = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
        if area.abs() < 1e-9 {
            continue;
        }
        let u = ((x - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (z - a[2])) / area;
        let v = ((b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2])) / area;
        if u < 0.0 || v < 0.0 || u + v > 1.0 {
            continue;
        }
        let y = a[1] + u * (b[1] - a[1]) + v * (c[1] - a[1]);
        if best.is_none_or(|best| y > best) {
            best = Some(y);
        }
    }
    best
}

#[test]
fn the_surface_is_where_studio_ray_casts_find_it() {
    let grid = grid();
    let meshes: Vec<_> = grid
        .meshes_changed_since(0)
        .filter(|c| (-2..=1).contains(&c[0]) && (-2..=1).contains(&c[2]))
        .map(|c| mesh_chunk(&grid, c))
        .collect();
    let (mut worst, mut sum, mut count, mut same_material) = (0.0f32, 0.0f32, 0, 0);
    // Within a voxel of ice, which is rough: our corners move as far as Studio's, but
    // not the same ways.
    let (mut rough_worst, mut rough_count) = (0.0f32, 0);
    for ray in places::terrain_rays() {
        let TerrainRay {
            x, z, ground: y, ..
        } = ray;
        let ours = meshes
            .iter()
            .filter_map(|m| drop_onto(&m.solid, x, z))
            .fold(f32::MIN, f32::max);
        let off = (ours - y).abs();
        let rough = (-1..=1).any(|i| {
            (-1..=1).any(|j| {
                (-1..=1).any(|k| {
                    let at = [
                        x + 4.0 * i as f32,
                        ours + 4.0 * j as f32,
                        z + 4.0 * k as f32,
                    ];
                    grid.voxel_at(at).material.name() == "Ice"
                })
            })
        });
        if rough {
            rough_worst = rough_worst.max(off);
            rough_count += 1;
        } else {
            worst = worst.max(off);
            sum += off;
            count += 1;
        }
        assert!(
            off < if rough { 1.0 } else { 0.02 },
            "at {x}, {z} Studio's ground is at {y} and ours at {ours}"
        );
        same_material += usize::from(grid.material_near([x, ours - 0.5, z]).name() == ray.material);
        let wet = meshes
            .iter()
            .filter_map(|m| drop_onto(&m.water, x, z))
            .fold(f32::MIN, f32::max);
        match ray.water {
            Some(water) => assert!(
                (wet - water).abs() < 0.25,
                "at {x}, {z} Studio's water is at {water} and ours at {wet}"
            ),
            None => assert!(
                wet < ours,
                "at {x}, {z} Studio finds no water and ours is at {wet}, over ground at {ours}"
            ),
        }
    }
    println!(
        "worst {worst}, mean {}, rough worst {rough_worst} of {rough_count}, same material \
         {same_material}",
        sum / count as f32
    );
    // Where two materials meet, Studio blends them and names one; ours can name the other.
    assert!(same_material * 100 >= (count + rough_count) * 95);
    assert!(sum / (count as f32) < 0.005);
}

#[test]
fn the_slab_has_flat_faces_two_studs_outside_its_voxels() {
    let grid = grid();
    // A chunk in the flat: its top is at 10, where Studio's ray casts find it.
    let top = mesh_chunk(&grid, [3, 0, 3]);
    assert!(top.water.is_empty());
    assert_eq!(top.solid.triangles(), 32 * 32 * 2);
    assert!(top.solid.positions.iter().all(|p| p[1] == 10.0));
    assert!(top.solid.normals.iter().all(|n| *n == [0.0, 1.0, 0.0]));
    assert!(top
        .solid
        .triangle_materials
        .iter()
        .all(|m| *m == Material::GRASS));
    // Every triangle faces up: anticlockwise seen from above.
    for t in top.solid.indices.chunks(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| top.solid.positions[i as usize]);
        let up = (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]);
        assert!(up > 0.0);
    }
    // The chunk before the slab's first holds the slab's side, at -1026.
    let side = mesh_chunk(&grid, [-9, -1, 3]);
    assert!(!side.solid.is_empty());
    assert!(side
        .solid
        .positions
        .iter()
        .all(|p| p[0] >= -1026.0 && p[0] <= -1024.0));
    // The bottom is at -58.
    let bottom = mesh_chunk(&grid, [3, -1, 3]);
    assert!(bottom.solid.positions.iter().all(|p| p[1] == -58.0));
}

/// `Terrain.Materials` in the terrain place: the 21 defaults in Studio's colours, which
/// `GetMaterialSlot` gave for slots 2 to 22 there, and nothing else. Written again, it
/// is the same bytes.
#[test]
fn the_stored_slots_are_the_defaults() {
    let stored = stored("Materials");
    let slots = placewright_terrain::Slots::decode(&stored).unwrap();
    assert_eq!(slots, placewright_terrain::Slots::default());
    assert_eq!(slots.look(2).unwrap().color, [111, 126, 62]);
    assert_eq!(slots.look(22).unwrap().color, [143, 144, 135]);
    assert!(slots.look(23).is_none());
    assert_eq!(&slots.encode()[..], &stored[..]);
}
