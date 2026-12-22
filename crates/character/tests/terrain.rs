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
use support::{anchored, settings, World};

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

/// How deep the root part's centre floats while a character treads water in Studio.
const FLOATING: f32 = 0.75;

/// A character in the middle of the pond with its root part's centre at `y`, still and
/// swimming.
fn in_the_pond(y: f32) -> World {
    let world = world_at([POND[0], y, POND[1]]);
    world.steps(2);
    assert_eq!(world.state(), HumanoidState::Swimming);
    world
}

fn swim_towards(world: &World, direction: [f32; 3]) {
    let mut model = world.model.borrow_mut();
    humanoid::set_walk_direction(&mut model, world.character.humanoid, direction);
}

/// The direction `degrees` above the level, along -X.
fn slope(degrees: f32) -> [f32; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [-cos, sin, 0.0]
}

fn assert_near(what: &str, ours: f32, studio: f32, within: f32) {
    assert!(
        (ours - studio).abs() <= within,
        "{what}: {ours} against {studio}"
    );
}

/// How far the body leans from upright, in degrees.
fn lean(world: &World) -> f32 {
    world.root_cframe().up_vector()[1].acos().to_degrees()
}

#[test]
fn it_swims_in_the_pond_and_walks_out_of_it() {
    let world = world_at([POND[0], 20.0, POND[1]]);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.StateChanged:Connect(function(old, new)
            print(old.Name, new.Name)
        end)
        humanoid.Swimming:Connect(function(speed)
            print("Swimming", speed >= 0)
        end)
        "#,
    );
    world.steps(300);
    assert_eq!(world.state(), HumanoidState::Swimming);
    let afloat = world.position();
    assert_near("afloat", afloat[1], SURFACE - FLOATING, 0.1);
    assert!(world.velocity().iter().all(|v| v.abs() < 0.1));
    assert!(lean(&world) < 0.1);
    // Nothing holds a swimmer up, by `FloorMaterial`.
    assert_eq!(floor_material(&world), "Air");
    let printed = world.printed();
    assert!(
        printed.contains(&"Freefall Swimming".to_owned()),
        "{printed:?}"
    );
    assert!(printed.contains(&"Swimming true".to_owned()), "{printed:?}");

    // It swims west, lying at the surface, then climbs the bank, gets up and runs.
    swim_towards(&world, [-1.0, 0.0, 0.0]);
    world.steps(60);
    assert_near("surface speed", -world.velocity()[0], 12.4, 0.3);
    assert_near("lying", world.position()[1], SURFACE, 0.15);
    assert_near("lean", lean(&world), 90.0, 1.0);
    let up = world.root_cframe().up_vector();
    assert!(up[0] < -0.99, "its head leads: {up:?}");
    world.steps(300);
    let out = world.position();
    assert_eq!(world.state(), HumanoidState::Running, "{out:?}");
    assert!(out[0] < 20.0, "{out:?}");
    assert!((out[1] - (10.1 + STANDING)).abs() < 0.3, "{out:?}");
    assert_eq!(lean(&world), 0.0);
    assert_eq!(floor_material(&world), "Grass");
    let printed = world.printed();
    let changes: Vec<_> = printed
        .iter()
        .filter(|line| !line.starts_with("Swimming true"))
        .collect();
    let left = changes
        .iter()
        .rposition(|line| *line == "Swimming GettingUp");
    assert_eq!(
        changes[left.unwrap() + 1],
        "GettingUp Running",
        "{changes:?}"
    );
}

#[test]
fn it_swims_where_the_water_reaches_its_root_part() {
    // On a flat floor under water, standing on a hip height of 2: in Studio one in 1.5
    // studs of water stands, and one in 2.5 swims, held off the floor by its legs.
    for (deep, state) in [
        (1.5, HumanoidState::Running),
        (2.5, HumanoidState::Swimming),
    ] {
        let mut model = place();
        let floor = CFrame::from_position([POND[0], SURFACE - deep - 0.5, POND[1]]);
        anchored(&mut model, "Shelf", floor, [16.0, 1.0, 16.0]);
        let at = CFrame::from_position([POND[0], SURFACE - deep + STANDING + 0.1, POND[1]]);
        let character = build_character(&mut model, &settings(), at).unwrap();
        let world = World::over(model, character);
        world.steps(90);
        assert_eq!(world.state(), state, "{deep}");
        assert_near(
            "height",
            world.position()[1] - SURFACE,
            STANDING - deep,
            0.15,
        );
    }
}

#[test]
fn under_water_it_moves_as_fast_as_in_studio() {
    // Seen in Studio at a WalkSpeed of 16, 8 and 32: along -X here, along +X there.
    let cases: [(f32, f32, [f32; 2]); 12] = [
        (0.0, 16.0, [11.5, 1.46]),
        (0.0, 8.0, [5.8, 1.46]),
        (0.0, 32.0, [23.1, 1.5]),
        (-15.0, 16.0, [11.5, 1.45]),
        (25.0, 16.0, [11.5, 1.45]),
        (-30.0, 16.0, [9.96, -4.31]),
        (-60.0, 16.0, [5.85, -8.51]),
        (-90.0, 16.0, [0.0, -10.1]),
        (-90.0, 32.0, [0.0, -21.6]),
        (30.0, 16.0, [9.96, 7.16]),
        (45.0, 16.0, [8.1, 9.6]),
        (90.0, 16.0, [0.0, 10.3]),
    ];
    for (degrees, walk, studio) in cases {
        let world = in_the_pond(if degrees > 0.0 { -18.0 } else { -4.0 });
        world.run(&format!("workspace.Character.Humanoid.WalkSpeed = {walk}"));
        swim_towards(&world, slope(degrees));
        world.steps(30);
        let [x, y, _] = world.velocity();
        let what = format!("{degrees} at {walk}");
        assert_near(&what, -x, studio[0], 0.2);
        assert_near(&what, y, studio[1], 0.3);
        // `MoveDirection` is what was asked for, swum or not.
        let Value::Vector3(asked) = world.humanoid("MoveDirection") else {
            panic!("no MoveDirection");
        };
        assert_near(&what, asked[1], degrees.to_radians().sin(), 1e-4);
    }
}

#[test]
fn its_body_leans_along_the_way_it_swims() {
    // How far above the level the top of the body points in Studio.
    for (degrees, studio) in [
        (0.0, 0.0),
        (-20.0, 0.0),
        (-30.0, -22.0),
        (-60.0, -47.0),
        (30.0, 21.0),
        (60.0, 42.0),
        (90.0, 65.0),
        (-90.0, -68.0),
    ] {
        let world = in_the_pond(if degrees > 0.0 { -18.0 } else { -4.0 });
        swim_towards(&world, slope(-20.0));
        world.steps(30);
        swim_towards(&world, slope(degrees));
        world.steps(40);
        let up = world.root_cframe().up_vector();
        assert_near("body", up[1].asin().to_degrees(), studio, 4.0);
        assert!(up[0] < -0.2, "its head leads: {up:?}");
        // Upright again soon after it stops.
        swim_towards(&world, [0.0; 3]);
        world.steps(40);
        assert!(lean(&world) < 2.0);
    }
}

#[test]
fn it_turns_the_way_it_swims_with_autorotate_off() {
    let world = in_the_pond(-4.0);
    world.run("workspace.Character.Humanoid.AutoRotate = false");
    swim_towards(&world, slope(0.0));
    world.steps(50);
    let up = world.root_cframe().up_vector();
    assert!(up[0] < -0.99, "{up:?}");
}

#[test]
fn move_relative_to_the_camera_follows_where_it_looks_in_water() {
    let world = in_the_pond(-4.0);
    // Looking 45 degrees down along -X, as measured in Studio.
    world.run(
        r#"
        local camera = Instance.new("Camera")
        camera.CFrame = CFrame.lookAt(Vector3.new(15, 15, 0), Vector3.zero)
        camera.Parent = workspace
        workspace.CurrentCamera = camera
        workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1), true)
        "#,
    );
    world.steps(30);
    let Value::Vector3(way) = world.humanoid("MoveDirection") else {
        panic!("no MoveDirection");
    };
    assert_near("across", way[0], -std::f32::consts::FRAC_1_SQRT_2, 1e-3);
    assert_near("down", way[1], -std::f32::consts::FRAC_1_SQRT_2, 1e-3);
    assert_near("across", world.velocity()[0], -8.37, 0.3);
    assert_near("down", world.velocity()[1], -6.74, 0.3);
}

#[test]
fn it_starts_and_stops_as_soon_as_in_studio() {
    let world = in_the_pond(-10.0);
    world.steps(30);
    // Asked for no way, it rises, whatever its WalkSpeed.
    assert_near("rise", world.velocity()[1], 4.9, 0.1);
    swim_towards(&world, slope(0.0));
    world.steps(5);
    assert!(world.velocity()[0] < -10.0, "{:?}", world.velocity());
    world.steps(30);
    swim_towards(&world, [0.0; 3]);
    world.steps(9);
    assert!(world.velocity()[0] > -2.0, "{:?}", world.velocity());
}

#[test]
fn a_fall_carries_it_as_deep_as_in_studio() {
    // From 40 and 5 studs above the surface, let go at rest.
    for (above, studio) in [(40.0, 8.4), (5.0, 2.5)] {
        let world = world_at([POND[0], SURFACE + above, POND[1]]);
        let mut lowest = f32::MAX;
        for _ in 0..240 {
            world.steps(1);
            lowest = lowest.min(world.position()[1]);
        }
        assert_near("deepest", SURFACE - lowest, studio, 0.7);
        assert_near("afloat", world.position()[1], SURFACE - FLOATING, 0.1);
    }
}

#[test]
fn a_jump_leaps_from_the_water_near_the_surface_and_swims_up_below() {
    let world = in_the_pond(SURFACE - FLOATING);
    world.steps(30);
    world.run("workspace.Character.Humanoid.Jump = true");
    world.steps(1);
    assert_eq!(world.state(), HumanoidState::Jumping);
    let mut highest = f32::MIN;
    for _ in 0..60 {
        world.steps(1);
        highest = highest.max(world.position()[1]);
    }
    assert_near("one jump", highest - SURFACE, 6.1, 0.5);
    world.steps(120);
    assert_eq!(world.state(), HumanoidState::Swimming);

    // Held, it swims up from the deep and leaps once within a voxel of the surface,
    // and again while still in the water, so that it goes higher.
    let world = in_the_pond(-12.0);
    let hold = || world.run("workspace.Character.Humanoid.Jump = true");
    let (mut leapt, mut highest) = (None, f32::MIN);
    for step in 0..120 {
        hold();
        world.steps(1);
        let y = world.position()[1];
        if step == 30 {
            assert_near("swims up", world.velocity()[1], 13.4, 0.5);
            assert!(lean(&world) < 1.0);
        }
        if leapt.is_none() && world.state() == HumanoidState::Jumping {
            leapt = Some(y);
        }
        highest = highest.max(y);
    }
    assert_near("leaps from", SURFACE - leapt.unwrap(), 3.4, 0.7);
    assert_near("held", highest - SURFACE, 9.6, 0.7);
}

#[test]
fn swimming_up_does_not_leave_the_water() {
    let world = in_the_pond(0.0);
    swim_towards(&world, slope(45.0));
    world.steps(90);
    assert_eq!(world.state(), HumanoidState::Swimming);
    assert_near("breach", world.position()[1], SURFACE + 0.4, 0.2);
}

#[test]
fn swimming_tells_its_speed_by_twentieths_and_none_below_a_half() {
    let world = in_the_pond(-10.0);
    world.run(r#"workspace.Character.Humanoid.Swimming:Connect(function(speed) print(speed) end)"#);
    world.steps(300);
    let told: Vec<f32> = world
        .printed()
        .iter()
        .map(|line| line.parse().unwrap())
        .collect();
    assert!(told.len() > 5, "{told:?}");
    assert_eq!(told.last(), Some(&0.0));
    for pair in told.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        assert!(to == 0.0 || to >= 0.5, "{told:?}");
        assert!((to - from).abs() > from * 0.05, "{told:?}");
    }
}

#[test]
fn with_swimming_disabled_it_sinks_and_walks_on_the_bottom() {
    let world = world_at([POND[0], 7.0, POND[1]]);
    humanoid::set_state_enabled(
        &world.model.borrow(),
        world.character.humanoid,
        HumanoidState::Swimming,
        false,
    );
    world.steps(80);
    // Studio lets it fall, slowed by the water to 12.5 studs a second.
    assert_eq!(world.state(), HumanoidState::Freefall);
    assert_near("sinks", world.velocity()[1], -12.5, 0.4);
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
    world.steps(420);
    assert_eq!(world.state(), HumanoidState::Swimming);
    assert_near("afloat", world.position()[1], SURFACE - FLOATING, 0.1);
}

#[test]
fn told_to_swim_on_land_it_gets_up_and_runs() {
    let world = world_at([200.0, 13.0, 200.0]);
    world.steps(30);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.StateChanged:Connect(function(old, new) print(old.Name, new.Name) end)
        humanoid:ChangeState(Enum.HumanoidStateType.Swimming)
        "#,
    );
    world.steps(5);
    assert_eq!(
        world.printed(),
        [
            "Running Swimming",
            "Swimming GettingUp",
            "GettingUp Running"
        ]
    );
}

#[test]
fn a_script_that_moves_a_swimmer_keeps_the_lean_it_gives() {
    let world = in_the_pond(-10.0);
    swim_towards(&world, slope(0.0));
    world.steps(40);
    world.run(
        "local root = workspace.Character.HumanoidRootPart root.CFrame += Vector3.new(0, 2, 0)",
    );
    world.steps(1);
    assert_near("lean", lean(&world), 90.0, 1.0);
    assert!(world.root_cframe().up_vector()[0] < -0.99);
}
