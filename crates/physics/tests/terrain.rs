//! The terrain of `fixtures/places/04-terrain` as a body: rays straight down find the
//! ground where Studio's did, a loose block rests on it, and its body is built again
//! only when its grid changes.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.
#![allow(clippy::disallowed_types)] // It times the build with the wall clock.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, Physics, PhysicsWorld};
use placewright_terrain::Material;

const DT: f64 = 1.0 / 60.0;

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/places/04-terrain")
}

/// The place, and its `Terrain`.
fn place() -> (DataModel, InstanceId) {
    let classes = Rc::new(placewright_classdata::class_db());
    let bytes = std::fs::read(folder().join("Terrain.rbxlx")).unwrap();
    let model = placewright_place::load(&bytes, &classes).unwrap();
    let workspace = model.service("Workspace").unwrap();
    let terrain = model
        .find_first_child_of_class(workspace, "Terrain")
        .unwrap()
        .unwrap();
    (model, terrain)
}

/// The physics of the place, synced and stepped once so that queries see it.
fn physics_of(model: &mut DataModel) -> Physics {
    let mut physics = Physics::new();
    let started = Instant::now();
    physics.sync(model);
    eprintln!("terrain sync took {:?}", started.elapsed());
    physics.step(model, DT);
    physics
}

/// Each row of Studio's record: x, z, the ground's height and its material.
fn rays() -> Vec<(f32, f32, f32, String)> {
    let record = std::fs::read_to_string(folder().join("record/rays.csv")).unwrap();
    record
        .lines()
        .skip(1)
        .map(|line| {
            let fields: Vec<&str> = line.split(',').collect();
            (
                fields[0].parse().unwrap(),
                fields[1].parse().unwrap(),
                fields[2].parse().unwrap(),
                fields[3].to_owned(),
            )
        })
        .collect()
}

#[test]
fn rays_down_find_the_ground_and_the_material_studio_found() {
    let (mut model, terrain) = place();
    let physics = physics_of(&mut model);
    assert!(physics.tracks(terrain));
    let rays = rays();
    let (mut off, mut named) = (0.0f32, 0);
    for (x, z, y, material) in &rays {
        let hit = physics
            .cast_ray([*x, 200.0, *z], [0.0, -400.0, 0.0], &|_| false)
            .unwrap_or_else(|| panic!("nothing under {x}, {z}"));
        assert_eq!(hit.part, terrain, "at {x}, {z}");
        let error = (hit.point[1] - y).abs();
        assert!(error <= 1.0, "at {x}, {z}: {} against {y}", hit.point[1]);
        off += error;
        assert!(hit.normal[1] > 0.0, "at {x}, {z}: {:?}", hit.normal);
        let found = hit
            .material
            .and_then(Material::from_enum_value)
            .map(Material::name);
        if found == Some(material.as_str()) {
            named += 1;
        }
    }
    let mean = off / rays.len() as f32;
    eprintln!(
        "mean error {mean}, {named} of {} materials right",
        rays.len()
    );
    assert!(mean <= 0.2, "{mean}");
    assert!(named * 10 >= rays.len() * 9, "{named} of {}", rays.len());
}

#[test]
fn a_loose_block_dropped_on_the_flat_rests_on_it() {
    let (mut model, _) = place();
    let workspace = model.service("Workspace").unwrap();
    let block = model.create("Part").unwrap();
    model
        .set(
            block,
            "CFrame",
            Value::CFrame(CFrame::from_position([300.0, 20.0, 300.0])),
        )
        .unwrap();
    model
        .set(block, "Size", Value::Vector3([4.0, 4.0, 4.0]))
        .unwrap();
    model.set_parent(block, Some(workspace)).unwrap();
    let mut physics = physics_of(&mut model);
    for _ in 0..180 {
        physics.step(&mut model, DT);
    }
    let Ok(Value::CFrame(now)) = model.get(block, "CFrame") else {
        panic!("the block is gone");
    };
    let bottom = now.position[1] - 2.0;
    assert!((bottom - 10.0).abs() < 0.05, "{:?}", now.position);
    assert!(physics.world().is_asleep(BodyId::Instance(block)));
}

#[test]
fn the_body_is_built_again_only_when_the_grid_changes() {
    let (mut model, terrain) = place();
    let mut physics = physics_of(&mut model);
    for _ in 0..3 {
        physics.step(&mut model, DT);
    }
    assert_eq!(physics.terrain_builds(), 1);
    let Ok(Value::Bytes(grid)) = model.get(terrain, "SmoothGrid") else {
        panic!("no grid");
    };

    // The same bytes again, in a new place: nothing to do.
    model
        .set(terrain, "SmoothGrid", Value::Bytes(Rc::from(&grid[..])))
        .unwrap();
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_builds(), 1);

    // Bytes that are no grid: no body, and no panic.
    model
        .set(
            terrain,
            "SmoothGrid",
            Value::Bytes(Rc::from(&[9u8, 9, 9][..])),
        )
        .unwrap();
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_builds(), 2);
    assert!(!physics.tracks(terrain));
    assert!(physics.terrain_materials().is_none());
    physics.step(&mut model, DT);
    assert!(physics
        .cast_ray([300.0, 200.0, 300.0], [0.0, -400.0, 0.0], &|_| false)
        .is_none());

    // The grid back: the body is back.
    model
        .set(terrain, "SmoothGrid", Value::Bytes(grid))
        .unwrap();
    physics.step(&mut model, DT);
    physics.step(&mut model, DT);
    assert_eq!(physics.terrain_builds(), 3);
    let hit = physics
        .cast_ray([300.0, 200.0, 300.0], [0.0, -400.0, 0.0], &|_| false)
        .unwrap();
    assert_eq!(hit.part, terrain);
    assert!((hit.point[1] - 10.0).abs() < 0.01, "{:?}", hit.point);

    // Gone from the tree: no body.
    model.destroy(terrain).unwrap();
    physics.step(&mut model, DT);
    assert!(!physics.tracks(terrain));
}
