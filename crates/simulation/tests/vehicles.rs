//! The hinges a `VehicleSeat` finds, and how it turns them.

mod support;

use support::passes;

/// A car that looks along -Z: a seat welded to a beam with a wheel at each corner. The
/// wheels on the left hang from the beam and those on the right hold it, so that each
/// way round of a hinge is met.
const CAR: &str = r#"
local beam = part({ Size = Vector3.new(4, 1, 8), Position = Vector3.new(0, 2, 0) })
local seat = part({ Size = Vector3.new(2, 1, 2), Position = Vector3.new(0, 3, 0) }, "VehicleSeat")
local weld = Instance.new("WeldConstraint")
weld.Part0, weld.Part1 = beam, seat
weld.Parent = beam
local wheels = {}
for _, corner in { Vector3.new(-3, 0, -3), Vector3.new(3, 0, -3), Vector3.new(-3, 0, 3), Vector3.new(3, 0, 3) } do
    local wheel = part({ Size = Vector3.new(1, 3, 3), Shape = Enum.PartType.Cylinder,
        Position = beam.Position + corner })
    local hinge = Instance.new("Rotate")
    local side = CFrame.Angles(0, math.pi / 2, 0)
    if corner.X < 0 then
        hinge.Part0, hinge.Part1 = beam, wheel
        hinge.C0, hinge.C1 = CFrame.new(corner) * side, side
    else
        hinge.Part0, hinge.Part1 = wheel, beam
        hinge.C0, hinge.C1 = side, CFrame.new(corner) * side
    end
    hinge.Parent = beam
    table.insert(wheels, wheel)
end
"#;

fn drives(source: &str, steps: usize) {
    passes(&format!("{CAR}{source}"), steps);
}

#[test]
fn it_counts_the_hinges_on_what_it_is_part_of() {
    drives(
        r#"
        check("the wheels", seat.AreHingesDetected, 4)
        -- One on a wheel is not on what the seat is part of.
        local far = part({ Position = Vector3.new(-8, 2, -3) })
        local hinge = Instance.new("Rotate")
        hinge.Part0, hinge.Part1 = wheels[1], far
        hinge.Parent = far
        check("still four", seat.AreHingesDetected, 4)
        weld:Destroy()
        check("none of its own", seat.AreHingesDetected, 0)
        print("done")
        "#,
        5,
    );
}

#[test]
fn throttle_drives_it_to_its_top_speed_as_fast_as_its_torque() {
    drives(
        r#"
        seat.MaxSpeed = 20
        seat.Torque = 20
        task.wait(1)
        near("stands", seat.AssemblyLinearVelocity, Vector3.zero, 0.2)
        seat.ThrottleFloat = 1
        task.wait(0.5)
        near("half way", -seat.AssemblyLinearVelocity.Z, 10, 2.5)
        task.wait(1.5)
        near("there", seat.AssemblyLinearVelocity, Vector3.new(0, 0, -20), 1.5)
        seat.ThrottleFloat = -1
        task.wait(3)
        near("backwards", seat.AssemblyLinearVelocity.Z, 20, 1.5)
        seat.Disabled = true
        task.wait(1)
        seat.ThrottleFloat = 1
        local before = seat.AssemblyLinearVelocity.Z
        task.wait(0.5)
        assert(seat.AssemblyLinearVelocity.Z > before - 3, "one that is off drives nothing")
        print("done")
        "#,
        470,
    );
}

#[test]
fn steering_turns_it() {
    drives(
        r#"
        seat.TurnSpeed = 2
        seat.Torque = 40
        task.wait(1)
        seat.SteerFloat = 1
        task.wait(1.5)
        assert(seat.AssemblyAngularVelocity.Y < -0.3, `to the right: {seat.AssemblyAngularVelocity}`)
        seat.SteerFloat = -1
        task.wait(2)
        assert(seat.AssemblyAngularVelocity.Y > 0.3, `to the left: {seat.AssemblyAngularVelocity}`)
        print("done")
        "#,
        300,
    );
}
