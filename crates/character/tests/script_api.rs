//! The script API of a `Humanoid`, with nothing simulating it.

mod support;

use placewright_core::humanoid;
use support::World;

/// A world whose simulation never runs: only chunks are run.
fn world() -> World {
    World::new([0.0, 3.0, 0.0])
}

#[test]
fn a_humanoid_nothing_simulates_is_in_no_state() {
    let world = world();
    world.run(
        r#"
        local humanoid = Instance.new("Humanoid")
        print(humanoid:GetState())
        print(humanoid.Health, humanoid.MaxHealth, humanoid.WalkSpeed, humanoid.JumpPower)
        print(humanoid.MoveDirection, humanoid.FloorMaterial, humanoid.Jump)
        print(humanoid.HipHeight, humanoid.MaxSlopeAngle, humanoid.AutoRotate, humanoid.UseJumpPower)
        "#,
    );
    assert_eq!(
        world.printed(),
        [
            "Enum.HumanoidStateType.None",
            "100 100 16 50",
            "0, 0, 0 Enum.Material.Air false",
            "0 89 true true",
        ]
    );
}

#[test]
fn move_keeps_the_direction_and_refuses_what_is_no_direction() {
    let world = world();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        print(pcall(humanoid.Move, humanoid))
        print(pcall(humanoid.Move, humanoid, 1))
        print(pcall(humanoid.Move, humanoid, Vector3.new(1, 0, 0), "x"))
        print(pcall(humanoid.Move, workspace, Vector3.new(1, 0, 0)))
        print(pcall(function() return workspace.Move end))
        print(humanoid:Move(Vector3.new(3, 4, 0)))
        -- Nothing has simulated it: the direction it moves in is still none.
        print(humanoid.MoveDirection)
        print(pcall(function() humanoid.MoveDirection = Vector3.new(1, 0, 0) end))
        print(pcall(function() humanoid.FloorMaterial = Enum.Material.Grass end))
        "#,
    );
    assert_eq!(
        world.printed(),
        [
            "false Argument 1 missing or nil",
            "false Unable to cast double to Vector3",
            "false Unable to cast string to bool",
            "false Expected ':' not '.' calling member function Move",
            "false test:7: Move is not a valid member of Workspace \"Workspace\"",
            "",
            "0, 0, 0",
            "false test:11: Unable to assign property MoveDirection. Property is read only",
            "false test:12: Unable to assign property FloorMaterial. Property is read only",
        ]
    );
    let model = world.model.borrow();
    let asked = humanoid::walk_direction(&model, world.character.humanoid);
    assert_eq!(asked, [3.0, 4.0, 0.0]);
}

#[test]
fn a_direction_relative_to_the_camera_is_turned_by_the_cameras_turn() {
    let world = world();
    world.run(
        r#"
        local camera = Instance.new("Camera")
        camera.Parent = workspace
        workspace.CurrentCamera = camera
        -- Looking along +X and steeply down.
        camera.CFrame = CFrame.lookAt(Vector3.new(0, 50, 0), Vector3.new(10, 0, 0))
        workspace.Character.Humanoid:Move(Vector3.new(0, 0, -1), true)
        "#,
    );
    let humanoid = world.character.humanoid;
    let forward = humanoid::walk_direction(&world.model.borrow(), humanoid);
    assert!(
        (forward[0] - 1.0).abs() < 1e-5 && forward[2].abs() < 1e-5,
        "{forward:?}"
    );

    // To the camera's right, which is +Z when it looks along +X.
    world.run("workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0), true)");
    let right = humanoid::walk_direction(&world.model.borrow(), humanoid);
    assert!(
        right[0].abs() < 1e-5 && (right[2] - 1.0).abs() < 1e-5,
        "{right:?}"
    );

    world.run("workspace.Character.Humanoid:Move(Vector3.new(1, 0, 0), false)");
    let plain = humanoid::walk_direction(&world.model.borrow(), humanoid);
    assert_eq!(plain, [1.0, 0.0, 0.0]);
}

#[test]
fn change_state_takes_an_item_a_name_or_a_number() {
    let world = world();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        humanoid:ChangeState(Enum.HumanoidStateType.Physics)
        print(humanoid:GetState())
        humanoid:ChangeState("Seated")
        print(humanoid:GetState())
        humanoid:ChangeState(3)
        print(humanoid:GetState())
        humanoid:ChangeState()
        humanoid:ChangeState("Nope")
        print(humanoid:GetState())
        print(pcall(humanoid.ChangeState, humanoid, Enum.Material.Air))
        "#,
    );
    assert_eq!(
        world.printed(),
        [
            "Enum.HumanoidStateType.Physics",
            "Enum.HumanoidStateType.Seated",
            "Enum.HumanoidStateType.Jumping",
            "Enum.HumanoidStateType.Jumping",
            "false Unable to cast Material to HumanoidStateType",
        ]
    );
}

#[test]
fn every_signal_of_a_humanoid_can_be_connected_and_scripts_cannot_see_what_is_hidden() {
    let world = world();
    world.run(
        r#"
        local humanoid = workspace.Character.Humanoid
        local names = {
            "StateChanged", "Running", "Jumping", "FreeFalling", "Died", "HealthChanged",
            "MoveToFinished", "Seated", "Climbing", "Swimming", "GettingUp", "FallingDown",
            "PlatformStanding", "Ragdoll", "Strafing",
        }
        for _, name in names do
            humanoid[name]:Connect(function() end)
        end
        print(pcall(function() return workspace.Running end))
        print(pcall(function() return humanoid.WalkDirection end))
        print(pcall(function() return humanoid.NetworkHumanoidState end))
        "#,
    );
    assert_eq!(
        world.printed(),
        [
            "false test:11: Running is not a valid member of Workspace \"Workspace\"",
            "false test:12: WalkDirection is not a valid member of Humanoid \"Workspace.Character.Humanoid\"",
            "false test:13: NetworkHumanoidState is not a valid member of Humanoid \"Workspace.Character.Humanoid\"",
        ]
    );
}
