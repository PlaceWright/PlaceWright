//! A character on the terrain of `fixtures/places/04-terrain`: it stands where it
//! spawns, walks up a hill as far as `MaxSlopeAngle` lets it, and its
//! `FloorMaterial` is the terrain's material under it.
#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

mod support;

use std::path::PathBuf;
use std::rc::Rc;

use placewright_character::build_character;
use placewright_core::humanoid::{self, HumanoidState};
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

/// Over the deep middle of the pond: its bottom is at -26 and its top at 4.
const POND: [f32; 2] = [55.7, -12.7];

/// The pond's surface.
const SURFACE: f32 = 4.0;

#[test]
fn it_swims_in_the_pond_and_walks_out_of_it() {
    let world = world_at([POND[0], 20.0, POND[1]]);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.StateChanged:Connect(function(old, new)
            print("StateChanged", old.Name, new.Name)
        end)
        humanoid.Swimming:Connect(function(speed)
            print("Swimming", speed >= 0)
        end)
        "#,
    );
    world.steps(300);
    assert_eq!(world.state(), HumanoidState::Swimming);
    // It floats with its root part a stud under the surface, still.
    let afloat = world.position();
    assert!((afloat[1] - (SURFACE - 1.0)).abs() < 0.2, "{afloat:?}");
    assert!(
        world.velocity().iter().all(|v| v.abs() < 0.5),
        "{:?}",
        world.velocity()
    );
    assert_eq!(floor_material(&world), "Water");
    let printed = world.printed();
    assert!(
        printed.contains(&"StateChanged Freefall Swimming".to_owned()),
        "{printed:?}"
    );
    assert!(printed.contains(&"Swimming true".to_owned()), "{printed:?}");

    // It swims west at its walking speed, then climbs the bank and runs on the grass.
    world.run("workspace.Character.Humanoid:Move(Vector3.new(-1, 0, 0))");
    world.steps(30);
    assert_eq!(world.state(), HumanoidState::Swimming);
    let speed = -world.velocity()[0];
    assert!((speed - 16.0).abs() < 0.5, "{speed}");
    world.steps(270);
    let out = world.position();
    assert_eq!(world.state(), HumanoidState::Running, "{out:?}");
    assert!(out[0] < 20.0, "{out:?}");
    assert!((out[1] - (10.1 + STANDING)).abs() < 0.3, "{out:?}");
    assert_eq!(floor_material(&world), "Grass");
    let printed = world.printed();
    assert!(
        printed
            .iter()
            .any(|line| line.starts_with("StateChanged Swimming")),
        "{printed:?}"
    );
}

#[test]
fn it_swims_down_and_up_and_jumps_out_at_the_surface() {
    let world = world_at([POND[0], 20.0, POND[1]]);
    world.steps(180);
    assert_eq!(world.state(), HumanoidState::Swimming);
    let set_walk = |direction: [f32; 3]| {
        let mut model = world.model.borrow_mut();
        humanoid::set_walk_direction(&mut model, world.character.humanoid, direction);
    };
    set_walk([0.0, -1.0, 0.0]);
    world.steps(60);
    let deep = world.position();
    assert!(deep[1] < SURFACE - 8.0, "{deep:?}");
    assert_eq!(world.state(), HumanoidState::Swimming);
    // Let go, it floats back up.
    set_walk([0.0; 3]);
    world.steps(180);
    assert!((world.position()[1] - (SURFACE - 1.0)).abs() < 0.2);
    // A jump at the surface leaves the water, and it falls back in to swim again.
    world.run("workspace.Character.Humanoid.Jump = true");
    world.steps(1);
    assert_eq!(world.state(), HumanoidState::Jumping);
    world.steps(10);
    assert!(
        world.position()[1] > SURFACE + 2.0,
        "{:?}",
        world.position()
    );
    world.steps(180);
    assert_eq!(world.state(), HumanoidState::Swimming);
}

#[test]
fn with_swimming_disabled_it_sinks_and_walks_on_the_bottom() {
    let world = world_at([POND[0], 20.0, POND[1]]);
    humanoid::set_state_enabled(
        &world.model.borrow(),
        world.character.humanoid,
        HumanoidState::Swimming,
        false,
    );
    world.steps(180);
    assert_eq!(world.state(), HumanoidState::Running);
    // Studio finds the pond's bottom at -26 here.
    let bottom = world.position();
    assert!((bottom[1] - (-26.0 + STANDING)).abs() < 1.0, "{bottom:?}");
    assert_eq!(floor_material(&world), "Grass");
    // Enabled again, it swims up.
    humanoid::set_state_enabled(
        &world.model.borrow(),
        world.character.humanoid,
        HumanoidState::Swimming,
        true,
    );
    world.steps(240);
    assert_eq!(world.state(), HumanoidState::Swimming);
    assert!((world.position()[1] - (SURFACE - 1.0)).abs() < 0.2);
}
