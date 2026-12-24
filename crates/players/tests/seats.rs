//! Sitting in seats, getting up, and driving.

mod support;

use placewright_core::humanoid::HumanoidState;
use placewright_core::Value;
use support::World;

const SEAT: &str = r#"
local seat = Instance.new("Seat")
seat.Name = "Chair"
seat.Anchored = true
seat.Size = Vector3.new(2, 1, 2)
seat.CFrame = CFrame.new(0, 1.5, -20) * CFrame.Angles(0, math.rad(90), 0)
seat.Parent = workspace
local humanoid = game.Players.LocalPlayer.Character.Humanoid
humanoid.Seated:Connect(function(active, part) print("Seated", active, part) end)
seat:GetPropertyChangedSignal("Occupant"):Connect(function() print("Occupant", seat.Occupant) end)
"#;

#[test]
fn a_character_that_touches_a_seat_sits_until_it_jumps() {
    let world = World::joined();
    world.steps(30);
    world.run(SEAT);
    world.run("game.Players.LocalPlayer.Character.Humanoid:MoveTo(Vector3.new(0, 0, -20))");
    world.steps(90);
    assert_eq!(world.state(), HumanoidState::Seated);
    assert_eq!(world.get(world.humanoid(), "Sit"), Value::Bool(true));
    world.run(
        r#"
        local seat, character = workspace.Chair, game.Players.LocalPlayer.Character
        local root = character.HumanoidRootPart
        print(character.Humanoid.SeatPart, seat.SeatWeld.Part1)
        print(root.Position, root.CFrame.LookVector:Dot(seat.CFrame.LookVector) > 0.999)
        "#,
    );
    // The seat takes it along.
    world.run("workspace.Chair.Position = Vector3.new(0, 10, -30)");
    world.steps(2);
    assert_eq!(world.position(), [0.0, 12.0, -30.0]);
    world.clear_output();
    world.run("game.Players.LocalPlayer.Character.Humanoid.Jump = true");
    world.steps(5);
    assert!(world.position()[1] > 13.0);
    assert_eq!(world.printed(), ["Seated false nil", "Occupant nil"]);
    world.run("print(workspace.Chair:FindFirstChild('SeatWeld'))");
    // It is not taken again at once, though it falls back on it.
    world.steps(60);
    assert_ne!(world.state(), HumanoidState::Seated);
}

#[test]
fn a_seat_takes_who_it_is_told_and_lets_go_when_it_is_off() {
    let world = World::joined();
    world.steps(30);
    world.run(SEAT);
    world.run("workspace.Chair:Sit(game.Players.LocalPlayer.Character.Humanoid)");
    world.steps(3);
    assert_eq!(world.state(), HumanoidState::Seated);
    assert_eq!(world.position(), [0.0, 3.5, -20.0]);
    world.run("workspace.Chair.Disabled = true");
    world.steps(3);
    assert_ne!(world.state(), HumanoidState::Seated);
    assert_eq!(
        world.get(world.humanoid(), "SeatPart"),
        Value::Instance(None)
    );
    // One that may not sit does not.
    world.run(
        r#"
        workspace.Chair.Disabled = false
        local humanoid = game.Players.LocalPlayer.Character.Humanoid
        humanoid:SetStateEnabled(Enum.HumanoidStateType.Seated, false)
        workspace.Chair:Sit(humanoid)
        "#,
    );
    world.steps(3);
    assert_ne!(world.state(), HumanoidState::Seated);
}

#[test]
fn the_driver_of_a_vehicle_seat_works_its_pedals() {
    let world = World::joined();
    world.steps(30);
    world.run(
        r#"
        local seat = Instance.new("VehicleSeat")
        seat.Name = "Driver"
        seat.CFrame = CFrame.new(40, 5, 0) * CFrame.Angles(0, math.rad(90), 0)
        seat.Anchored = true
        seat.Parent = workspace
        seat:Sit(game.Players.LocalPlayer.Character.Humanoid)
        "#,
    );
    world.steps(3);
    let drive = |how: &str| {
        world.run(&format!(
            "game.Players.LocalPlayer.Character.Humanoid:Move({how})"
        ));
        world.steps(2);
        world.run(
            r#"
            local seat = workspace.Driver
            print(seat.Throttle, seat.Steer, seat.ThrottleFloat, seat.SteerFloat)
            "#,
        );
    };
    drive("Vector3.new(0, 0, -1), true");
    drive("Vector3.new(-1, 0, 1), true");
    // The seat looks along -X.
    drive("Vector3.new(-1, 0, 0)");
    world.run("game.Players.LocalPlayer.Character.Humanoid.Sit = false");
    world.steps(3);
    world.run("print(workspace.Driver.Throttle, workspace.Driver.Occupant)");
    assert_eq!(
        world.printed(),
        ["1 0 1 0", "-1 -1 -1 -1", "1 0 1 0", "0 nil"]
    );
}

/// What a character that stands still does once a seat a stud wide, of a shape, hangs
/// `at` a place, seen from the ground between its feet.
fn beside(at: &str, shape: &str) -> HumanoidState {
    let world = World::joined();
    placewright_simulation::attach(&world.runtime, |_, _| true);
    world.steps(30);
    world.run(&format!(
        r#"
        local root = game.Players.LocalPlayer.Character.HumanoidRootPart
        root.CFrame = CFrame.new(0, root.Position.Y, 20)
        local seat = Instance.new("Seat")
        seat.Name, seat.Anchored, seat.CanCollide = "Chair", true, false
        seat.Shape = Enum.PartType.{shape}
        seat.Size = Vector3.new(1, 1, 1)
        seat.Position = Vector3.new(0, 0, 20) + {at}
        seat.Parent = workspace
        "#
    ));
    world.steps(5);
    world.state()
}

#[test]
fn a_seat_is_touched_by_a_limb_and_not_by_the_room_round_the_body() {
    // An arm reaches 2 studs to the side, and the root part 1.
    assert_eq!(
        beside("Vector3.new(2.4, 3, 0)", "Block"),
        HumanoidState::Seated
    );
    // Beside a shin there is nothing, though it is within the reach of the arms.
    assert_ne!(
        beside("Vector3.new(1.8, 0.8, 0)", "Block"),
        HumanoidState::Seated
    );
}

#[test]
fn a_round_seat_is_touched_by_its_surface_and_not_by_its_box() {
    // Past the edge of an upper arm, by less than half a stud each way.
    let corner = "Vector3.new(2.42, 3.6, 0.95)";
    assert_eq!(beside(corner, "Block"), HumanoidState::Seated);
    assert_ne!(beside(corner, "Ball"), HumanoidState::Seated);
    let above = "Vector3.new(0, 5.9, 0)";
    assert_eq!(beside(above, "Ball"), HumanoidState::Seated);
}
