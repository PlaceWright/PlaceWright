//! The terrain, read from trees built by hand and from the terrain place.

#![allow(clippy::disallowed_methods)] // A test reads its fixture from disk.

use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::{Color, Water, DEFAULT_TERRAIN_COLORS};
use placewright_scene::terrain::image_id;
use placewright_scene::TerrainCache;

/// A stored grid of one chunk at the origin: its bottom layer of voxels grass, the
/// layer over it `second`, and the rest air.
fn grid(second: u8) -> Vec<u8> {
    let mut bytes = vec![1, 5];
    bytes.extend([0; 12]);
    // A run of 256 voxels of a material: the material with a count byte of 255.
    let runs = |bytes: &mut Vec<u8>, material: u8, voxels: u32| {
        for _ in 0..voxels / 256 {
            bytes.extend([material | 0x80, 255]);
        }
    };
    runs(&mut bytes, 2, 1024);
    runs(&mut bytes, second, 1024);
    runs(&mut bytes, 0, 32 * 32 * 30);
    bytes
}

fn model(smooth_grid: Vec<u8>) -> (DataModel, InstanceId) {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    model
        .set(terrain, "SmoothGrid", Value::Bytes(smooth_grid.into()))
        .unwrap();
    (model, terrain)
}

#[test]
fn the_terrain_is_meshed_into_ground_and_water() {
    // Grass under water.
    let (model, _) = model(grid(1));
    let terrain = TerrainCache::new().read(&model).unwrap();
    let (ground, water) = terrain.mesh.triangles();
    assert!(ground > 0 && water > 0, "{ground} {water}");
    let used = terrain.mesh.used_materials();
    assert!(used[0]);
    assert_eq!(used.iter().filter(|used| **used).count(), 1);
    assert_eq!(terrain.materials.len(), 21);
    assert_eq!(&*terrain.materials[0].image, "placewright://terrain/grass");
    assert_eq!(
        &*terrain.materials[20].image,
        "placewright://terrain/pavement"
    );
    // Unset, the water is as the class has it.
    assert_eq!(terrain.water.transparency, Water::default().transparency);
}

#[test]
fn the_mesh_is_made_again_only_when_the_grid_changes() {
    let (mut model, id) = model(grid(2));
    let mut cache = TerrainCache::new();
    let first = cache.read(&model).unwrap();
    let again = cache.read(&model).unwrap();
    assert!(Rc::ptr_eq(&first.mesh, &again.mesh));
    // The same bytes held anew are the same terrain.
    model
        .set(id, "SmoothGrid", Value::Bytes(grid(2).into()))
        .unwrap();
    assert!(Rc::ptr_eq(&first.mesh, &cache.read(&model).unwrap().mesh));
    assert_eq!(cache.meshed(), 1);
    // Brick over the grass is new.
    model
        .set(id, "SmoothGrid", Value::Bytes(grid(5).into()))
        .unwrap();
    let changed = cache.read(&model).unwrap();
    assert!(!Rc::ptr_eq(&first.mesh, &changed.mesh));
    assert!(changed.mesh.used_materials()[3]);
    assert_eq!(cache.meshed(), 2);
}

#[test]
fn a_grid_that_does_not_read_is_warned_of_and_draws_nothing() {
    let (model, _) = model(vec![9, 9, 9]);
    let mut cache = TerrainCache::new();
    assert!(cache.read(&model).is_none());
    assert!(cache.take_warning().unwrap().contains("terrain"));
    assert!(cache.take_warning().is_none());
    // No terrain at all.
    let mut empty = DataModel::new(Rc::new(placewright_classdata::class_db()));
    empty.create_service("Workspace").unwrap();
    assert!(cache.read(&empty).is_none());
}

#[test]
fn material_colors_and_the_water_are_read() {
    let (mut model, id) = model(grid(1));
    let mut colors = vec![0u8; 6];
    for i in 0..21u8 {
        colors.extend([i, 100, 200]);
    }
    model
        .set(
            id,
            "MaterialColors",
            placewright_classdata::wire::decode_other("MaterialColors", &colors).unwrap(),
        )
        .unwrap();
    model
        .set(id, "WaterColor", Value::Color3([0.1, 0.2, 0.3]))
        .unwrap();
    model
        .set(id, "WaterTransparency", Value::Number(0.5))
        .unwrap();
    model
        .set(id, "WaterReflectance", Value::Number(0.25))
        .unwrap();
    model.set(id, "WaterWaveSize", Value::Number(0.75)).unwrap();
    model
        .set(id, "WaterWaveSpeed", Value::Number(20.0))
        .unwrap();
    let terrain = TerrainCache::new().read(&model).unwrap();
    assert_eq!(
        terrain.materials[3].color,
        Color::new(3.0 / 255.0, 100.0 / 255.0, 200.0 / 255.0)
    );
    assert_eq!(
        terrain.water,
        Water {
            color: Color::new(0.1, 0.2, 0.3),
            transparency: 0.5,
            reflectance: 0.25,
            wave_size: 0.75,
            wave_speed: 20.0,
        }
    );
}

#[test]
fn the_terrain_place_is_grass_brick_and_ice_with_a_pond() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/places/04-terrain/Terrain.rbxlx"
    );
    let classes = Rc::new(placewright_classdata::class_db());
    let model = placewright_place::load(&std::fs::read(path).unwrap(), &classes).unwrap();
    let terrain = TerrainCache::new().read(&model).unwrap();
    let used = terrain.mesh.used_materials();
    let names: Vec<_> = (0..21)
        .filter(|&i| used[i])
        .map(|i| terrain.materials[i].image.to_string())
        .collect();
    assert_eq!(
        names,
        [image_id("Grass"), image_id("Brick"), image_id("Ice")]
    );
    let (ground, water) = terrain.mesh.triangles();
    assert!(ground > 100_000 && water > 0, "{ground} {water}");
    // The place keeps the default colours and a water of its own.
    assert_eq!(
        terrain
            .materials
            .iter()
            .map(|m| m.color)
            .collect::<Vec<_>>(),
        DEFAULT_TERRAIN_COLORS.to_vec()
    );
    assert_eq!(terrain.water.transparency, 0.3);
    assert_eq!(terrain.water.wave_speed, 10.0);
}
