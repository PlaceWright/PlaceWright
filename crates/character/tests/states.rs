//! The states a character is put in, walking to a point, climbing and what carries it.

mod support;

use placewright_core::humanoid::HumanoidState;
use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_testkit::world::anchored;
use support::World;

/// The centre of the root part above the floor when standing.
const STANDING: f32 = 3.0;

fn standing() -> World {
    let world = World::new([0.0, STANDING, 0.0]);
    world.steps(10);
    world
}

fn block(world: &World, class: &str, at: [f32; 3], size: [f32; 3]) {
    let at = CFrame::from_position(at);
    anchored(&mut world.model.borrow_mut(), class, "Block", at, size);
}

#[test]
fn it_walks_to_a_point_and_says_when_it_is_there() {
    let world = standing();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        print(humanoid.RootPart, humanoid.Torso)
        humanoid.MoveToFinished:Connect(function(reached) print("finished", reached) end)
        humanoid:MoveTo(Vector3.new(16, 0, 12))
        print(humanoid.WalkToPoint, humanoid.WalkToPart)
        "#,
    );
    world.steps(60);
    assert_eq!(world.printed().len(), 2, "{:?}", world.printed());
    world.steps(60);
    let [x, _, z] = world.position();
    assert!((x - 16.0).abs() < 1.0 && (z - 12.0).abs() < 1.0, "{x} {z}");
    assert_eq!(world.velocity(), [0.0; 3]);
    let printed = world.printed();
    assert_eq!(printed[0], "HumanoidRootPart nil");
    assert_eq!(printed[1], "16, 0, 12 nil");
    assert_eq!(printed[2], "finished true");
}

#[test]
fn it_follows_a_part_and_gives_up_after_eight_seconds() {
    let world = standing();
    block(&world, "Part", [0.0, 1.0, -40.0], [2.0, 2.0, 2.0]);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.MoveToFinished:Connect(function(reached) print("finished", reached) end)
        humanoid.WalkSpeed = 4
        humanoid:MoveTo(Vector3.new(0, 1, -40), workspace.Block)
        print(humanoid.WalkToPoint)
        "#,
    );
    world.steps(60);
    world.run("workspace.Block.Position = Vector3.new(60, 1, 0)");
    world.steps(60 * 6);
    let [x, _, z] = world.position();
    assert!(x > 15.0 && z > -5.0, "{x} {z}");
    world.steps(70);
    assert_eq!(world.printed(), ["0, 0, 0", "finished false"]);
}

#[test]
fn a_move_another_way_ends_the_walk_and_a_still_one_does_not() {
    let world = standing();
    world.run(
        r#"
        workspace.Character.Humanoid:MoveTo(Vector3.new(0, 0, -50))
        workspace.Character.Humanoid:Move(Vector3.zero)
        "#,
    );
    world.steps(30);
    assert!(world.position()[2] < -4.0);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0))");
    world.steps(30);
    let at = world.position();
    world.run("workspace.Character.Humanoid:Move(Vector3.zero)");
    world.steps(60);
    assert!(at[0] > 4.0 && (world.position()[2] - at[2]).abs() < 1.0);
}

#[test]
fn a_platform_stand_lets_go_of_it_and_it_gets_up_after() {
    let world = standing();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        for _, name in { "PlatformStanding", "GettingUp" } do
            humanoid[name]:Connect(function(active) print(name, active) end)
        end
        humanoid.PlatformStand = true
        "#,
    );
    world.steps(2);
    assert_eq!(world.state(), HumanoidState::PlatformStanding);
    world.steps(120);
    // It lies on its front.
    let lying = world.root_cframe();
    assert!(lying.position[1] < 1.0, "{lying:?}");
    assert!(lying.up_vector()[1].abs() < 0.2, "{lying:?}");
    world.run("workspace.Character.Humanoid.PlatformStand = false");
    world.steps(2);
    assert_eq!(world.state(), HumanoidState::GettingUp);
    world.steps(40);
    assert_eq!(world.state(), HumanoidState::Running);
    let up = world.root_cframe();
    assert!((up.position[1] - STANDING).abs() < 0.02, "{up:?}");
    assert_eq!(up.up_vector(), [0.0, 1.0, 0.0]);
    assert_eq!(
        world.printed(),
        [
            "PlatformStanding true",
            "PlatformStanding false",
            "GettingUp true",
            "GettingUp false"
        ]
    );
}

#[test]
fn one_that_falls_down_gets_up_unless_it_may_not() {
    let world = standing();
    let fall = "workspace.Character.Humanoid:ChangeState(Enum.HumanoidStateType.FallingDown)";
    world.run(fall);
    world.steps(60);
    assert_eq!(world.state(), HumanoidState::FallingDown);
    assert!(world.root_cframe().up_vector()[1].abs() < 0.3);
    world.steps(60 * 3);
    assert_eq!(world.state(), HumanoidState::Running);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.StateEnabledChanged:Connect(function(state, on) print(state.Name, on) end)
        humanoid:SetStateEnabled("GettingUp", false)
        humanoid:SetStateEnabled("GettingUp", false)
        "#,
    );
    world.run(fall);
    world.steps(60 * 5);
    assert_eq!(world.state(), HumanoidState::FallingDown);
    assert_eq!(world.printed(), ["GettingUp false"]);
}

#[test]
fn a_state_that_is_off_is_not_entered() {
    let world = standing();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid:SetStateEnabled(Enum.HumanoidStateType.Jumping, false)
        humanoid:SetStateEnabled(Enum.HumanoidStateType.Ragdoll, false)
        humanoid.Jump = true
        "#,
    );
    world.steps(5);
    assert_eq!(world.state(), HumanoidState::Running);
    assert_eq!(world.humanoid("Jump"), Value::Bool(false));
    world.run("workspace.Character.Humanoid:ChangeState('Ragdoll')");
    world.steps(2);
    assert_eq!(world.state(), HumanoidState::Running);
}

#[test]
fn it_sits_on_the_ground_and_a_jump_gets_it_up() {
    let world = standing();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.Seated:Connect(function(active, seat) print("Seated", active, seat) end)
        humanoid.Sit = true
        humanoid:Move(Vector3.new(1, 0, 0))
        "#,
    );
    world.steps(60);
    assert_eq!(world.state(), HumanoidState::Seated);
    let [x, y, _] = world.position();
    assert!(x.abs() < 0.2 && (y - 1.5).abs() < 0.05, "{x} {y}");
    world.run("workspace.Character.Humanoid.Jump = true");
    world.steps(10);
    assert_eq!(world.humanoid("Sit"), Value::Bool(false));
    assert!(world.position()[1] > 3.0);
    assert_eq!(world.printed(), ["Seated true nil", "Seated false nil"]);
}

#[test]
fn it_climbs_a_truss_and_steps_onto_what_it_leads_to() {
    let world = standing();
    block(&world, "TrussPart", [0.0, 6.0, -4.0], [2.0, 12.0, 2.0]);
    block(&world, "Part", [0.0, 6.0, -10.0], [10.0, 12.0, 10.0]);
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.Climbing:Connect(function(speed) print("Climbing", math.round(speed * 10) / 10) end)
        humanoid:Move(Vector3.new(0, 0, -1))
        "#,
    );
    world.steps(45);
    assert_eq!(world.state(), HumanoidState::Climbing);
    assert!((world.velocity()[1] - 11.2).abs() < 0.01);
    world.run("workspace.Character.Humanoid:Move(Vector3.zero)");
    world.steps(5);
    let held = world.position();
    world.steps(30);
    assert!((world.position()[1] - held[1]).abs() < 1e-3);
    assert_eq!(world.state(), HumanoidState::Climbing);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, 1))");
    world.steps(10);
    assert!(world.position()[1] < held[1] - 1.0);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1))");
    world.steps(65);
    let top = world.position();
    assert!((top[1] - 15.0).abs() < 0.1, "{top:?}");
    assert_eq!(world.state(), HumanoidState::Running);
    let printed = world.printed();
    assert_eq!(printed[1], "Climbing 11.2");
    assert!(printed.contains(&"Climbing 0".to_owned()));
    assert!(printed.contains(&"Climbing -11.2".to_owned()));
}

#[test]
fn it_climbs_a_ladder_of_rungs_and_no_wall_or_stair() {
    let world = standing();
    for rung in 0..8 {
        let at = [0.0, 1.0 + 1.5 * rung as f32, -3.0];
        block(&world, "Part", at, [4.0, 0.5, 0.5]);
    }
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1))");
    world.steps(60);
    assert_eq!(world.state(), HumanoidState::Climbing);
    world.run("workspace.Character.Humanoid.Jump = true");
    world.steps(2);
    assert!(world.velocity()[2] > 5.0 && world.velocity()[1] > 20.0);

    let world = standing();
    block(&world, "Part", [0.0, 6.0, -3.0], [4.0, 12.0, 0.5]);
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1))");
    world.steps(60);
    assert_eq!(world.state(), HumanoidState::Running);

    let world = standing();
    for step in 0..8 {
        let at = [0.0, 0.5 + step as f32, -4.0 - 1.5 * step as f32];
        block(&world, "Part", at, [6.0, 1.0, 1.5]);
    }
    world.run("workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1))");
    for _ in 0..50 {
        world.steps(1);
        assert_ne!(world.state(), HumanoidState::Climbing);
    }
    assert!(world.position()[1] > 6.0, "{:?}", world.position());
}

#[test]
fn what_it_stands_on_carries_it() {
    let world = standing();
    world.run(
        r#"
        workspace.Floor.AssemblyLinearVelocity = Vector3.new(5, 0, 0)
        "#,
    );
    world.steps(60);
    let from = world.position();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid.Running:Connect(function(speed) print("Running", speed) end)
        print(humanoid:GetRelativeVelocityAtFloor(), humanoid:GetMoveVelocity())
        "#,
    );
    world.steps(60);
    let to = world.position();
    assert!((to[0] - from[0] - 5.0).abs() < 0.05, "{from:?} {to:?}");
    assert_eq!(world.printed(), ["0, 0, 0 0, 0, 0"]);
}

#[test]
fn a_velocity_a_script_gives_the_root_part_moves_it() {
    let world = standing();
    world
        .run("workspace.Character.HumanoidRootPart.AssemblyLinearVelocity = Vector3.new(0, 60, 0)");
    world.steps(15);
    assert_eq!(world.state(), HumanoidState::Freefall);
    assert!(world.position()[1] > 9.0, "{:?}", world.position());
}
