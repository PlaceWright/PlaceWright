//! A character on the terrain of `fixtures/places/04-terrain`: it stands where it
//! spawns, walks up a hill as far as `MaxSlopeAngle` lets it, and its
//! `FloorMaterial` is the terrain's material under it.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

mod support;

use std::path::PathBuf;
use std::rc::Rc;

use placewright_character::build_character;
use placewright_core::humanoid::HumanoidState;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Value};
use support::{settings, World};

/// The centre of the root part above the ground when standing.
const STANDING: f32 = 3.0;

fn place() -> DataModel {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/04-terrain/Terrain.rbxlx");
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    placewright_place::load(&bytes, &classes).unwrap()
}

/// The place with a character whose root part starts at `at`.
fn world_at(at: [f32; 3]) -> World {
    let mut model = place();
    let character = build_character(&mut model, &settings(), CFrame::from_position(at)).unwrap();
    World::over(model, character)
}

fn floor_material(world: &World) -> String {
    match world.humanoid("FloorMaterial") {
        Value::Enum(item) => world
            .model
            .borrow()
            .class_db()
            .enum_item("Material", item.value)
            .map(|item| item.name.to_string())
            .unwrap_or_default(),
        other => panic!("FloorMaterial is {other:?}"),
    }
}

#[test]
fn it_stands_on_the_ground_where_it_spawns() {
    // Over the flat grass, whose top is 10 studs up, away from the spawn location.
    let world = world_at([200.0, 30.0, 200.0]);
    world.steps(120);
    let [x, y, z] = world.position();
    assert!((y - (10.0 + STANDING)).abs() < 0.05, "y = {y}");
    assert!((x - 200.0).abs() < 1e-3 && (z - 200.0).abs() < 1e-3);
    assert_eq!(world.state(), HumanoidState::Running);
    assert_eq!(floor_material(&world), "Grass");
}

#[test]
fn it_stands_on_the_spawn_location() {
    let world = world_at([0.0, 20.0, 0.0]);
    world.steps(120);
    let top = {
        let model = world.model.borrow();
        let workspace = model.service("Workspace").unwrap();
        let spawn = model
            .find_first_child_of_class(workspace, "SpawnLocation")
            .unwrap()
            .unwrap();
        let (Ok(Value::CFrame(cframe)), Ok(Value::Vector3(size))) =
            (model.get(spawn, "CFrame"), model.get(spawn, "Size"))
        else {
            panic!("no spawn location");
        };
        cframe.position[1] + size[1] / 2.0
    };
    let y = world.position()[1];
    assert!((y - (top + STANDING)).abs() < 0.05, "y = {y}, top = {top}");
    assert_eq!(world.state(), HumanoidState::Running);
}

#[test]
fn it_walks_up_a_hill_as_far_as_its_slope_allows() {
    // At the foot of the hill to the north, then up it: Studio finds the ground
    // at 14.7 here and at 27.7 sixteen studs further along -Z.
    let world = world_at([-10.3, 25.0, -23.7]);
    world.steps(90);
    let foot = world.position();
    assert_eq!(world.state(), HumanoidState::Running);
    assert!((foot[1] - (14.737 + STANDING)).abs() < 1.0, "{foot:?}");
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1))");
    world.steps(60);
    let up = world.position();
    assert!(up[2] < foot[2] - 12.0, "{foot:?} {up:?}");
    assert!(up[1] > foot[1] + 8.0, "{foot:?} {up:?}");
    assert_eq!(world.state(), HumanoidState::Running);
    assert_eq!(floor_material(&world), "Grass");

    // A character that may climb no slope steeper than 10 degrees gets nowhere
    // near as high.
    let world = world_at([-10.3, 25.0, -23.7]);
    world.run("workspace.Character.Humanoid.MaxSlopeAngle = 10");
    world.steps(90);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1))");
    world.steps(60);
    let held = world.position();
    assert!(held[1] < up[1] - 5.0, "{held:?} against {up:?}");
}

#[test]
fn the_floor_material_is_the_terrain_material_under_it() {
    // Studio finds ice at -65.3, -34.7 and brick at -32.3, 42.3.
    for (at, material) in [([-65.3, -34.7], "Ice"), ([-32.3, 42.3], "Brick")] {
        let world = world_at([at[0], 40.0, at[1]]);
        world.steps(120);
        assert_eq!(world.state(), HumanoidState::Running, "{material}");
        assert_eq!(floor_material(&world), material);
    }
}
