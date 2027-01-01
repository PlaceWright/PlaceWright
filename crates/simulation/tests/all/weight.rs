//! What a character weighs on and stops against: loose parts under and before it, its
//! seat, what it holds, and what scripts make of its collisions.

use crate::support::{playing, run};
use placewright_character::{build_character, CharacterSettings};
use placewright_core::value::CFrame;
use placewright_core::Value;
use placewright_testkit::world::World;

/// Plays a script beside a character of 2.8, the mass of its root part, that has landed
/// at the middle of the floor, and fails unless the script got to print `done`.
fn passes(source: &str, steps: usize) {
    let world = started(source, steps);
    assert_eq!(world.printed(), ["done"]);
}

fn started(source: &str, steps: usize) -> World {
    let world = playing();
    {
        let mut model = world.model.borrow_mut();
        let settings = CharacterSettings::default();
        let at = CFrame::from_position([0.0, 4.0, 0.0]);
        let character = build_character(&mut model, &settings, at).unwrap();
        let name = Value::string("Walker");
        model.set(character.model, "Name", name).unwrap();
    }
    world.steps(60);
    let start = r#"
        local walker = workspace.Walker
        local root = walker.HumanoidRootPart
        local humanoid = walker.Humanoid
        -- A light platform on a stiff, damped spring over the floor at `at`.
        local function sprung(at, class)
            local plate = part({ Size = Vector3.new(6, 1, 6), Position = at, Massless = false }, class)
            local base = part { Anchored = true, CanCollide = false, Size = Vector3.one, Position = at - Vector3.new(0, 4, 0) }
            local one, two = Instance.new("Attachment", base), Instance.new("Attachment", plate)
            one.CFrame = CFrame.Angles(0, 0, math.pi / 2)
            two.CFrame = CFrame.Angles(0, 0, math.pi / 2)
            local rail = Instance.new("PrismaticConstraint")
            rail.Attachment0, rail.Attachment1 = one, two
            rail.Parent = base
            local spring = Instance.new("SpringConstraint")
            spring.Attachment0, spring.Attachment1 = one, two
            spring.FreeLength, spring.Stiffness, spring.Damping = 4, 2000, 200
            spring.Parent = base
            return plate
        end
    "#;
    run(&world, &format!("{start}{source}"), steps);
    world
}

#[test]
fn it_weighs_on_what_it_stands_on() {
    passes(
        r#"
        local plate = sprung(Vector3.new(20, 8, 0))
        task.wait(1.5)
        local empty = plate.Position.Y
        root.CFrame = CFrame.new(20, empty + 4, 0)
        task.wait(3)
        check("stands", humanoid:GetState(), Enum.HumanoidStateType.Running)
        near("pressed down", empty - plate.Position.Y, root:GetMass() * workspace.Gravity / 2000, 0.02)
        near("stands on it", root.Position.Y - plate.Position.Y, 3.5, 0.05)
        root.CFrame = CFrame.new(0, 4, 0)
        task.wait(1.5)
        near("let up again", plate.Position.Y, empty, 0.02)
        print("done")
        "#,
        380,
    );
}

#[test]
fn it_tips_a_plank_and_a_heavy_one_holds() {
    passes(
        r#"
        for i, density in { 0.7, 20 } do
            local x = i * 40
            part { Anchored = true, Size = Vector3.new(10, 8, 10), Position = Vector3.new(x, 4, 0) }
            local plank = part {
                Name = "Plank" .. i, Size = Vector3.new(16, 1, 4), Position = Vector3.new(x + 4.8, 8.5, 0),
                CustomPhysicalProperties = PhysicalProperties.new(density, 0.3, 0),
            }
            task.wait(1)
            check("lies", math.abs(plank.CFrame.UpVector.Y) > 0.999, true)
            root.CFrame = CFrame.new(x + 12, 12.2, 0)
            task.wait(1)
            check("tips " .. i, plank.CFrame.UpVector.Y < 0.95, i == 1)
        end
        print("done")
        "#,
        250,
    );
}

#[test]
fn a_free_falling_plank_is_not_driven_down() {
    passes(
        r#"
        local plank = part { Size = Vector3.new(8, 1, 8), Position = Vector3.new(30, 200, 0) }
        root.CFrame = CFrame.new(30, 203.5, 0)
        root.AssemblyLinearVelocity = Vector3.zero
        task.wait(1)
        near("falls as anything does", plank.AssemblyLinearVelocity.Y, -workspace.Gravity, 12)
        print("done")
        "#,
        80,
    );
}

#[test]
fn it_weighs_on_its_seat() {
    let world = started(
        r#"
        local seat = sprung(Vector3.new(20, 8, 0), "Seat")
        local hold = Instance.new("Weld")
        hold.Name = "SeatWeld"
        hold.C0 = CFrame.new(0, 1.5, 0)
        hold.Part0, hold.Part1 = seat, root
        hold.Parent = seat
        "#,
        90,
    );
    let workspace = world.model.borrow().service("Workspace").unwrap();
    let seat = world.child(workspace, "Seat").unwrap();
    let walker = world.child(workspace, "Walker").unwrap();
    let humanoid = world.child(walker, "Humanoid").unwrap();
    let empty = world.cframe(seat).position[1];
    let sits = Value::Instance(Some(seat));
    let set = (world.model.borrow_mut()).set_unchecked(humanoid, "SeatPart", sits);
    set.unwrap();
    world.steps(120);
    let pressed = empty - world.cframe(seat).position[1];
    let wanted = 2.8 * 196.2 / 2000.0;
    assert!((pressed - wanted).abs() < 0.02, "{pressed}, not {wanted}");
}

/// A sled with a seat that slides over the floor along -Z at 20 studs a second, with the
/// character in it, whose head is 1.5 studs over the middle of its root part.
fn on_a_sled(source: &str) -> World {
    on_a("Seat", source)
}

/// The same with a seat of a class.
fn on_a(class: &str, source: &str) -> World {
    let world = started(
        &format!(
            r#"
        local head = part {{ Name = "Head", Size = Vector3.one, Position = root.Position + Vector3.new(0, 1.5, 0), Parent = walker, Massless = true }}
        local neck = Instance.new("Weld")
        neck.C0 = CFrame.new(0, 1.5, 0)
        neck.Part0, neck.Part1, neck.Parent = root, head, head
        local slippery = PhysicalProperties.new(0.7, 0, 0, 100, 100)
        local sled = part({{ Size = Vector3.new(4, 1, 6), Position = Vector3.new(0, 0.5, -20), CustomPhysicalProperties = slippery }}, "{class}")
        sled.Name = "Seat"
        local hold = Instance.new("Weld")
        hold.Name = "SeatWeld"
        hold.C0 = CFrame.new(0, 1.5, 0)
        hold.Part0, hold.Part1 = sled, root
        hold.Parent = sled
        task.wait(0.2)
        {source}
        task.wait(0.4)
        sled.AssemblyLinearVelocity = Vector3.new(0, 0, -20)
        "#
        ),
        10,
    );
    let workspace = world.model.borrow().service("Workspace").unwrap();
    let seat = world.child(workspace, "Seat").unwrap();
    let walker = world.child(workspace, "Walker").unwrap();
    let humanoid = world.child(walker, "Humanoid").unwrap();
    let sits = Value::Instance(Some(seat));
    let set = (world.model.borrow_mut()).set_unchecked(humanoid, "SeatPart", sits);
    set.unwrap();
    world.steps(110);
    world
}

fn sled(world: &World) -> CFrame {
    let workspace = world.model.borrow().service("Workspace").unwrap();
    world.cframe(world.child(workspace, "Seat").unwrap())
}

#[test]
fn a_mover_in_a_seat_carries_it_and_who_sits_there() {
    for class in ["Seat", "VehicleSeat"] {
        let world = on_a(
            class,
            r#"
        local along = Instance.new("BodyVelocity")
        along.MaxForce, along.P = Vector3.new(1e6, 0, 1e6), 1e4
        along.Velocity = Vector3.new(10, 0, 0)
        along.Parent = sled
        "#,
        );
        let at = sled(&world).position;
        // Along X alone: what the seat was thrown along Z by is held back.
        assert!(at[0] > 12.0, "{class} at {at:?}");
        assert!(at[2] > -22.0, "{class} at {at:?}");
        let workspace = world.model.borrow().service("Workspace").unwrap();
        let walker = world.child(workspace, "Walker").unwrap();
        let rider = world.cframe(world.child(walker, "HumanoidRootPart").unwrap());
        assert!(
            (rider.position[0] - at[0]).abs() < 0.05,
            "{class}: {rider:?}"
        );
        assert!(
            (rider.position[1] - at[1] - 1.5).abs() < 0.05,
            "{class}: {rider:?}"
        );
    }
}

#[test]
fn a_rider_stops_what_it_rides_on() {
    // A bar over the way, which clears the sled and the legs and meets the head.
    let bar = "part { Anchored = true, Size = Vector3.new(20, 1, 1), Position = Vector3.new(0, HEIGHT, -30) }";
    let clear = on_a_sled(&bar.replace("HEIGHT", "6"));
    assert!(sled(&clear).position[2] < -34.0, "{:?}", sled(&clear));
    let met = on_a_sled(&bar.replace("HEIGHT", "3.5"));
    let at = sled(&met).position[2];
    assert!(at > -30.5, "went on to {at}");
}

#[test]
fn a_rider_is_hit_and_moves_what_it_rides_on() {
    let world = on_a_sled(
        r#"
        local ball = part { Shape = Enum.PartType.Ball, Size = Vector3.one * 2, Position = Vector3.new(6, 4.3, -20),
            CustomPhysicalProperties = PhysicalProperties.new(5, 0, 0) }
        ball.AssemblyLinearVelocity = Vector3.new(-60, 0, 0)
        head.Touched:Once(function(other) print("hit", other == ball) end)
        "#,
    );
    let at = sled(&world).position[0];
    assert!(at < -0.5, "not pushed: {at}");
    assert_eq!(world.printed(), ["hit true"]);
}

#[test]
fn it_pushes_every_loose_part_it_meets() {
    passes(
        r#"
        local left = part { Size = Vector3.new(1.5, 3, 2), Position = Vector3.new(-0.8, 1.5, -5) }
        local right = part { Size = Vector3.new(1.5, 3, 2), Position = Vector3.new(0.8, 1.5, -5) }
        task.wait(0.2)
        humanoid:Move(Vector3.new(0, 0, -1))
        task.wait(1.5)
        check("both", left.Position.Z < -8 and right.Position.Z < -8, true)
        print("done")
        "#,
        110,
    );
}

#[test]
fn what_it_carries_stops_against_a_wall() {
    passes(
        r#"
        part { Anchored = true, Size = Vector3.new(20, 20, 1), Position = Vector3.new(0, 10, -20.5) }
        local pole = part { Size = Vector3.new(0.5, 0.5, 6), Position = root.Position + Vector3.new(0, 0.5, -4), Massless = true, CanCollide = false }
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1, weld.Parent = root, pole, pole
        humanoid:Move(Vector3.new(0, 0, -1))
        task.wait(2)
        near("the body stops", root.Position.Z, -19, 0.1)
        root.CFrame = CFrame.new(0, 3, 0)
        pole.CanCollide = true
        task.wait(2)
        near("the pole stops", root.Position.Z, -13, 0.15)
        check("still walks", humanoid:GetState(), Enum.HumanoidStateType.Running)
        print("done")
        "#,
        260,
    );
}

#[test]
fn a_body_that_does_not_collide_walks_through() {
    passes(
        r#"
        part { Anchored = true, Size = Vector3.new(20, 20, 1), Position = Vector3.new(0, 10, -10) }
        root.CanCollide = false
        local head = part { Name = "Head", Size = Vector3.one, Position = root.Position + Vector3.new(0, 1.5, 0), Parent = walker, CanCollide = false }
        local arm = part { Name = "LeftHand", Size = Vector3.one, Position = root.Position + Vector3.new(-1.5, 0, 0), Parent = walker }
        for _, limb in { head, arm } do
            local weld = Instance.new("WeldConstraint")
            weld.Part0, weld.Part1, weld.Parent = root, limb, limb
        end
        task.wait(0.1)
        check("the humanoid sees to its body", { head.CanCollide, arm.CanCollide }, { true, false })
        humanoid:Move(Vector3.new(0, 0, -1))
        task.wait(1)
        check("stopped", root.Position.Z > -9, true)
        local off = game:GetService("RunService").Stepped:Connect(function() head.CanCollide = false end)
        task.wait(0.5)
        check("through", root.Position.Z < -12, true)
        near("on the floor", root.Position.Y, 3, 0.1)
        off:Disconnect()
        print("done")
        "#,
        120,
    );
}
