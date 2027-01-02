//! The slice's check: a script sets a move direction and a jump, and the character
//! walks and jumps.

use crate::support::{settings, World, WATCH};
use placewright_character::{CharacterSettings, ROOT_PART_SIZE};
use placewright_core::humanoid::HumanoidState;
use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_physics::BodyId;
use placewright_testworld::anchored;

/// The centre of the root part above the floor when standing: hip height 2 and half
/// of a root part 2 studs tall.
const STANDING: f32 = 3.0;

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn the_built_character_is_a_model_with_a_humanoid_and_a_root_part() {
    let world = World::new([0.0, 10.0, 0.0]);
    let model = world.model.borrow();
    let character = world.character;
    assert_eq!(&*model.class_name(character.model).unwrap(), "Model");
    assert_eq!(
        model.full_name(character.root_part).unwrap(),
        "Workspace.Character.HumanoidRootPart"
    );
    assert_eq!(
        model.get(character.model, "PrimaryPart").unwrap(),
        Value::Instance(Some(character.root_part))
    );
    assert_eq!(
        model.get(character.root_part, "Size").unwrap(),
        Value::Vector3(ROOT_PART_SIZE)
    );
    let get = |name| model.get(character.humanoid, name).unwrap();
    assert_eq!(get("WalkSpeed"), Value::Number(16.0));
    assert_eq!(get("HipHeight"), Value::Number(2.0));
    assert_eq!(get("MaxSlopeAngle"), Value::Number(89.0));
    assert_eq!(get("UseJumpPower"), Value::Bool(false));
    assert_eq!(get("Health"), Value::Number(100.0));
    assert_eq!(get("MaxHealth"), Value::Number(100.0));
    assert_eq!(get("AutoRotate"), Value::Bool(true));
    assert_eq!(get("Jump"), Value::Bool(false));
    assert_eq!(get("Sit"), Value::Bool(false));
    assert_eq!(get("PlatformStand"), Value::Bool(false));
    assert_eq!(get("MoveDirection"), Value::Vector3([0.0; 3]));
    assert_eq!(get("FloorMaterial"), Value::enum_item("Material", 1792));
    assert_eq!(settings().standing_height(), STANDING);
}

#[test]
fn it_falls_lands_and_stands_at_hip_height() {
    let world = World::new([0.0, 10.0, 0.0]);
    world.run(WATCH);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        print("before", humanoid:GetState().Name, humanoid.FloorMaterial.Name)
        workspace.Floor.Material = Enum.Material.Grass
        "#,
    );
    world.steps(2);
    assert_eq!(world.state(), HumanoidState::Freefall);
    assert!(world.position()[1] < 10.0);
    world.steps(120);

    let [x, y, z] = world.position();
    assert!(close(y, STANDING, 0.01), "y = {y}");
    assert!(close(x, 0.0, 1e-3) && close(z, 0.0, 1e-3), "{x}, {z}");
    assert_eq!(world.state(), HumanoidState::Running);
    assert_eq!(world.velocity(), [0.0; 3]);
    // Upright and still facing the way it was built.
    assert_eq!(world.root_cframe().rotation, CFrame::IDENTITY.rotation);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        print("after", humanoid:GetState().Name, humanoid.FloorMaterial.Name)
        "#,
    );
    assert_eq!(
        world.printed(),
        [
            "before None Air",
            "StateChanged None Freefall",
            "FreeFalling true",
            "FreeFalling false",
            "StateChanged Freefall Landed",
            "StateChanged Landed Running",
            "Running 0",
            "after Running Grass",
        ]
    );
}

#[test]
fn it_walks_at_walk_speed_the_way_it_was_told_and_faces_that_way() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world.run(WATCH);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0))");
    world.steps(60);
    let start = world.position();
    world.steps(60);
    let end = world.position();

    // One second at 16 studs a second. The body floats, so nothing slows it.
    assert!(close(end[0] - start[0], 16.0, 0.01), "{start:?} {end:?}");
    assert!(close(end[1], STANDING, 0.01) && close(end[2], 0.0, 1e-3));
    assert_eq!(
        world.humanoid("MoveDirection"),
        Value::Vector3([1.0, 0.0, 0.0])
    );
    let look = world.root_cframe().look_vector();
    assert!(
        close(look[0], 1.0, 1e-4) && close(look[2], 0.0, 1e-4),
        "{look:?}"
    );
    assert_eq!(world.root_cframe().up_vector(), [0.0, 1.0, 0.0]);
    assert_eq!(world.state(), HumanoidState::Running);

    // The speed is reported as it builds up, and then no more.
    let printed = world.printed();
    assert_eq!(printed.first().unwrap(), "Running 2");
    assert_eq!(printed.last().unwrap(), "Running 16");
    assert!(printed.len() <= 9, "{printed:?}");
    world.clear_output();

    world.run("workspace.Character.Humanoid:Move(Vector3.zero)");
    world.steps(30);
    let stopped = world.position();
    world.steps(30);
    assert_eq!(world.position(), stopped);
    assert_eq!(world.velocity(), [0.0; 3]);
    assert_eq!(world.humanoid("MoveDirection"), Value::Vector3([0.0; 3]));
    assert_eq!(world.printed().last().unwrap(), "Running 0");
    // It still faces the way it walked.
    assert!(close(world.root_cframe().look_vector()[0], 1.0, 1e-4));
}

#[test]
fn a_direction_longer_than_one_walks_no_faster_and_a_shorter_one_slower() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 5, -30))");
    world.steps(60);
    let velocity = world.velocity();
    assert!(
        close(velocity[2], -16.0, 1e-3) && velocity[1].abs() < 1e-3,
        "{velocity:?}"
    );
    assert_eq!(
        world.humanoid("MoveDirection"),
        Value::Vector3([0.0, 0.0, -1.0])
    );

    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -0.5))");
    world.steps(60);
    assert!(close(world.velocity()[2], -8.0, 1e-3));

    world.run("workspace.Character.Humanoid.WalkSpeed = 4");
    world.steps(60);
    assert!(close(world.velocity()[2], -2.0, 1e-3));
}

#[test]
fn it_does_not_turn_when_auto_rotate_is_off() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.AutoRotate = false
        humanoid:Move(Vector3.new(1, 0, 0))
        "#,
    );
    world.steps(60);
    assert!(world.position()[0] > 10.0);
    assert_eq!(world.root_cframe().rotation, CFrame::IDENTITY.rotation);
}

/// The highest the root part gets in `steps` steps.
fn highest(world: &World, steps: usize) -> f32 {
    let mut highest = f32::MIN;
    for _ in 0..steps {
        world.steps(1);
        highest = highest.max(world.position()[1]);
    }
    highest
}

#[test]
fn it_jumps_to_jump_height_and_lands_again() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world.run(WATCH);
    world.run("workspace.Character.Humanoid.Jump = true");
    let top = highest(&world, 60);

    // The rise is 7.2 studs. The world moves in steps of 1/240 of a second, which
    // costs the rise about 0.03 of a stud, and the top is read 60 times a second,
    // which can hide under 0.01 more.
    assert!(
        close(top - STANDING, 7.2, 0.05),
        "rise = {}",
        top - STANDING
    );
    assert!(close(world.position()[1], STANDING, 0.01));
    assert_eq!(world.state(), HumanoidState::Running);
    assert_eq!(world.humanoid("Jump"), Value::Bool(false));
    assert_eq!(
        world.printed(),
        [
            "StateChanged Running Jumping",
            "Jumping true",
            "Jumping false",
            "StateChanged Jumping Freefall",
            "FreeFalling true",
            "FreeFalling false",
            "StateChanged Freefall Landed",
            "StateChanged Landed Running",
            "Running 0",
        ]
    );
}

#[test]
fn it_jumps_with_jump_power_when_that_is_what_the_humanoid_uses() {
    let world = World::with(
        [0.0, STANDING, 0.0],
        &CharacterSettings::default(),
        [512.0, 16.0, 512.0],
    );
    world.steps(10);
    world.run("workspace.Character.Humanoid.Jump = true");
    let top = highest(&world, 60);
    // A start at 50 studs a second against 196.2: 50 * 50 / (2 * 196.2).
    assert!(
        close(top - STANDING, 6.371, 0.05),
        "rise = {}",
        top - STANDING
    );
}

#[test]
fn gravity_and_jump_height_set_the_jump() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world.run(
        r#"
        workspace.Gravity = 50
        workspace.Character.Humanoid.JumpHeight = 3
        workspace.Character.Humanoid.Jump = true
        "#,
    );
    let top = highest(&world, 120);
    assert!(
        close(top - STANDING, 3.0, 0.05),
        "rise = {}",
        top - STANDING
    );
}

#[test]
fn a_jump_in_the_air_waits_for_nothing_and_change_state_jumps_from_anywhere() {
    let world = World::new([0.0, 60.0, 0.0]);
    world.steps(5);
    assert_eq!(world.state(), HumanoidState::Freefall);
    world.run("workspace.Character.Humanoid.Jump = true");
    world.steps(1);
    // Nothing to jump from: the request is dropped, not kept for the landing.
    assert_eq!(world.humanoid("Jump"), Value::Bool(false));
    assert!(world.velocity()[1] < 0.0);

    world.run("workspace.Character.Humanoid:ChangeState(Enum.HumanoidStateType.Jumping)");
    world.steps(1);
    assert!(world.velocity()[1] > 40.0, "{:?}", world.velocity());
    assert_eq!(world.state(), HumanoidState::Jumping);
    world.steps(1);
    assert_eq!(world.state(), HumanoidState::Freefall);
    world.steps(240);
    assert_eq!(world.state(), HumanoidState::Running);
    assert!(close(world.position()[1], STANDING, 0.01));
}

#[test]
fn it_walks_off_the_edge_and_falls() {
    // A floor 40 studs across: its edge is at X = 20.
    let world = World::with([15.0, STANDING, 0.0], &settings(), [40.0, 16.0, 40.0]);
    world.steps(10);
    assert_eq!(world.state(), HumanoidState::Running);
    world.run(WATCH);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0))");
    world.steps(90);

    let [x, y, _] = world.position();
    assert!(x > 21.0 && y < -20.0, "{x}, {y}");
    assert_eq!(world.state(), HumanoidState::Freefall);
    assert_eq!(
        world.humanoid("FloorMaterial"),
        Value::enum_item("Material", 1792)
    );
    let printed = world.printed();
    let fall = printed
        .iter()
        .position(|line| line == "StateChanged Running Freefall")
        .expect("it should have left the floor");
    assert_eq!(printed[fall + 1], "FreeFalling true");
    assert_eq!(printed.len(), fall + 2, "{printed:?}");
}

#[test]
fn it_walks_up_a_low_step_and_down_again() {
    let world = World::new([0.0, STANDING, 0.0]);
    {
        // The size of the Baseplate's spawn location: one stud high.
        let at = CFrame::from_position([12.0, 0.5, 0.0]);
        anchored(
            &mut world.model.borrow_mut(),
            "Part",
            "Step",
            at,
            [12.0, 1.0, 12.0],
        );
    }
    world.steps(10);
    world.run(WATCH);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0))");
    world.steps(45);
    let [x, y, _] = world.position();
    assert!(x > 8.0 && x < 16.0, "x = {x}");
    assert!(close(y, STANDING + 1.0, 0.05), "y = {y}");
    world.steps(60);
    let [x, y, _] = world.position();
    assert!(x > 20.0 && close(y, STANDING, 0.05), "{x}, {y}");
    // It never left the floor on the way.
    assert!(world
        .printed()
        .iter()
        .all(|line| line.starts_with("Running")));
}

#[test]
fn it_stands_still_on_a_slope_it_can_walk_and_slides_down_one_it_cannot() {
    let world = World::new([0.0, 12.0, 0.0]);
    {
        // A ramp tilted 30 degrees about Z.
        let ramp = CFrame::from_orientation([0.0, 0.0, 30.0]).with_position([0.0, 2.0, 0.0]);
        anchored(
            &mut world.model.borrow_mut(),
            "Part",
            "Ramp",
            ramp,
            [40.0, 1.0, 40.0],
        );
    }
    world.steps(120);
    assert_eq!(world.state(), HumanoidState::Running);
    let rest = world.position();
    world.steps(120);
    assert_eq!(world.position(), rest);

    // Walking up it keeps the walk speed over the ground and climbs.
    world.run("workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0))");
    world.steps(30);
    let up = world.position();
    assert!(
        up[0] > rest[0] + 5.0 && up[1] > rest[1] + 2.5,
        "{rest:?} {up:?}"
    );
    assert_eq!(world.state(), HumanoidState::Running);
    world.run("workspace.Character.Humanoid:Move(Vector3.zero)");
    world.steps(30);

    // Too steep now: it is no floor, and the body slides down it.
    world.run("workspace.Character.Humanoid.MaxSlopeAngle = 20");
    let held = world.position();
    world.steps(20);
    let slid = world.position();
    assert!(
        slid[0] < held[0] - 1.0 && slid[1] < held[1] - 2.0,
        "{held:?} {slid:?}"
    );
    assert_eq!(world.state(), HumanoidState::Freefall);
}

#[test]
fn a_script_that_moves_the_root_part_moves_the_character() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world.run(
        r#"
        local root = workspace.Character.HumanoidRootPart
        root.CFrame = CFrame.new(100, 3, -50) * CFrame.Angles(0, math.rad(90), 0)
        "#,
    );
    world.steps(30);
    let [x, y, z] = world.position();
    assert!(close(x, 100.0, 1e-3) && close(y, STANDING, 0.01) && close(z, -50.0, 1e-3));
    // A quarter turn to the left looks along -X.
    let look = world.root_cframe().look_vector();
    assert!(close(look[0], -1.0, 1e-4), "{look:?}");
    assert_eq!(world.state(), HumanoidState::Running);
}

#[test]
fn moves_of_the_simulation_fire_no_changed_but_the_humanoid_tells_what_it_does() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world.run(
        r#"
        local character = workspace.Character
        character.HumanoidRootPart.Changed:Connect(function(name)
            print("root", name)
        end)
        character.Humanoid:GetPropertyChangedSignal("MoveDirection"):Connect(function()
            print("MoveDirection", character.Humanoid.MoveDirection)
        end)
        character.Humanoid:GetPropertyChangedSignal("FloorMaterial"):Connect(function()
            print("FloorMaterial", character.Humanoid.FloorMaterial.Name)
        end)
        character.Humanoid:GetPropertyChangedSignal("Jump"):Connect(function()
            print("Jump", character.Humanoid.Jump)
        end)
        character.Humanoid:Move(Vector3.new(0, 0, 1))
        character.Humanoid.Jump = true
        "#,
    );
    world.steps(60);
    assert_eq!(
        world.printed(),
        [
            "Jump true",
            "Jump false",
            "MoveDirection 0, 0, 1",
            "FloorMaterial Air",
            "FloorMaterial Plastic",
        ]
    );
}

#[test]
fn the_parts_of_a_character_are_no_boxes_of_their_own() {
    let world = World::new([0.0, STANDING, 0.0]);
    let limb = {
        let mut model = world.model.borrow_mut();
        let limb = model.create("Part").unwrap();
        let at = CFrame::from_position([0.0, 8.0, 0.0]);
        model.set(limb, "CFrame", Value::CFrame(at)).unwrap();
        model.set_parent(limb, Some(world.character.model)).unwrap();
        limb
    };
    world.steps(60);
    {
        let simulation = world.simulation.borrow();
        assert!(simulation.characters.controls(world.character.humanoid));
        assert!(!simulation.physics.tracks(limb));
        assert!(!simulation.physics.tracks(world.character.root_part));
        assert!(simulation.physics.is_claimed(limb));
    }
    // Nothing moved it: where it goes is the rig's business.
    let model = world.model.borrow();
    let at = CFrame::from_position([0.0, 8.0, 0.0]);
    assert_eq!(model.get(limb, "CFrame").unwrap(), Value::CFrame(at));
}

#[test]
fn a_character_that_leaves_the_workspace_leaves_the_world() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(5);
    let root = BodyId::Instance(world.character.root_part);
    {
        use placewright_physics::PhysicsWorld;
        assert!(world.simulation.borrow().physics.world().contains(root));
        world.run("workspace.Character:Destroy()");
        world.steps(1);
        let simulation = world.simulation.borrow();
        assert!(!simulation.physics.world().contains(root));
        assert!(simulation.characters.is_empty());
    }
}

#[test]
fn an_anchored_root_part_holds_the_character() {
    let world = World::new([0.0, 30.0, 0.0]);
    world.run(
        r#"
        workspace.Character.HumanoidRootPart.Anchored = true
        workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0))
        "#,
    );
    world.steps(60);
    assert_eq!(world.position(), [0.0, 30.0, 0.0]);
    world.run("workspace.Character.HumanoidRootPart.Anchored = false");
    world.steps(120);
    assert!(close(world.position()[1], STANDING, 0.01));
    assert!(world.position()[0] > 10.0);
}

#[test]
fn a_character_a_script_puts_together_is_moved_too() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.run(
        r#"
        local model = Instance.new("Model")
        model.Name = "Other"
        local root = Instance.new("Part")
        root.Name = "HumanoidRootPart"
        root.Size = Vector3.new(2, 2, 1)
        root.CFrame = CFrame.new(30, 10, 30)
        root.Parent = model
        local humanoid = Instance.new("Humanoid")
        humanoid.RigType = Enum.HumanoidRigType.R15
        humanoid.HipHeight = 1.5
        humanoid.Parent = model
        model.Parent = workspace
        humanoid:Move(Vector3.new(0, 0, 1))
        "#,
    );
    world.steps(120);
    world.run(
        r#"
        local other = workspace.Other
        local y = other.HumanoidRootPart.Position.Y
        print(other.Humanoid:GetState().Name, math.abs(y - 2.5) < 0.01)
        print(other.HumanoidRootPart.Position.Z > 50)
        "#,
    );
    assert_eq!(world.printed(), ["Running true", "true"]);
    assert_eq!(world.simulation.borrow().characters.len(), 2);
}

#[test]
fn a_change_under_a_character_counts_in_the_step_after_it() {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world.run(
        r#"
        local arm = Instance.new("Part")
        arm.Name = "LeftUpperArm"
        arm.Size = Vector3.new(1, 2, 1)
        arm.Position = Vector3.new(0, 30, 0)
        arm.Parent = workspace.Character
        "#,
    );
    world.steps(1);
    let read = |script: &str| {
        world.run(script);
        world.printed().pop().unwrap()
    };
    let arm = "local arm = workspace.Character.LeftUpperArm ";
    assert_eq!(
        read(&format!("{arm} print(arm.CanCollide, arm.Position.Y)")),
        "false 30"
    );
    // A script that wants it otherwise has its way until the next step, each time.
    for _ in 0..3 {
        world.run(&format!("{arm} arm.CanCollide = true"));
        world.steps(1);
        assert_eq!(read(&format!("{arm} print(arm.CanCollide)")), "false");
    }
    world.run(&format!("{arm} arm.Parent = workspace"));
    world.steps(2);
    let fell = read("print(workspace.LeftUpperArm.Position.Y < 30)");
    assert_eq!(fell, "true");
}
