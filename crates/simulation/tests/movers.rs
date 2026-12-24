//! The older body movers and the joints that turn.

mod support;

use support::passes;

#[test]
fn the_older_movers_move_parts() {
    passes(
        r#"
        local function mover(class, props)
            local held = part { Position = Vector3.new(part_x, 50, 0) }
            part_x += 20
            local made = Instance.new(class)
            for key, value in props do made[key] = value end
            made.Parent = held
            return held, made
        end
        part_x = 0
        local all = Vector3.one * math.huge
        local flying = mover("BodyVelocity", { Velocity = Vector3.new(0, 5, 0), MaxForce = all, P = 1e5 })
        local weak = mover("BodyVelocity", { Velocity = Vector3.new(0, 5, 0), MaxForce = Vector3.zero })
        local there, placing = mover("BodyPosition", { Position = Vector3.new(40, 60, 10), MaxForce = all, P = 1e5, D = 5e3 })
        local reached = 0
        placing.ReachedTarget:Connect(function() reached += 1 end)
        local afloat = mover("BodyForce", { Force = Vector3.new(0, 64 * 0.7 * workspace.Gravity, 0) })
        local facing = mover("BodyGyro", { CFrame = CFrame.Angles(0, math.rad(90), 0), MaxTorque = all })
        local spinning = mover("BodyAngularVelocity", { AngularVelocity = Vector3.new(0, 3, 0), MaxTorque = all, P = 1e5 })
        local thrust = mover("BodyThrust", { Force = Vector3.new(0, 64 * 0.7 * workspace.Gravity * 1.5, 0) })
        task.wait(3)
        near("velocity", flying.Position.Y, 65, 1)
        check("too weak", weak.Position.Y < 10, true)
        near("position", there.Position, Vector3.new(40, 60, 10), 0.3)
        check("told it is there", reached >= 1, true)
        near("force", afloat.Position.Y, 50, 1)
        near("gyro", facing.CFrame.LookVector, Vector3.new(-1, 0, 0), 0.05)
        near("turning", spinning.AssemblyAngularVelocity, Vector3.new(0, 3, 0), 0.5)
        check("thrust", thrust.Position.Y > 100, true)
        print("done")
        "#,
        200,
    );
}

#[test]
fn a_rocket_flies_to_its_target_and_says_so() {
    passes(
        r#"
        local target = part { Name = "Target", Anchored = true, CanCollide = false, Position = Vector3.new(0, 60, -120) }
        local rocket = part { Name = "Rocket", Size = Vector3.new(1, 1, 4), Position = Vector3.new(0, 40, 0) }
        local engine = Instance.new("RocketPropulsion")
        engine.Target = target
        engine.TargetRadius = 8
        engine.MaxSpeed = 60
        engine.Parent = rocket
        local reached = false
        engine.ReachedTarget:Connect(function() reached = true end)
        engine:Fire()
        for _ = 1, 480 do
            task.wait()
            if reached then break end
        end
        check("reached", reached, true)
        check("near it", (rocket.Position - target.Position).Magnitude < 12, true)
        print("done")
        "#,
        500,
    );
}

#[test]
fn a_motor_turns_what_it_holds() {
    passes(
        r#"
        local base = part { Anchored = true, Position = Vector3.new(0, 20, 0) }
        local arm = part { Position = Vector3.new(0, 24, 0) }
        local motor = Instance.new("Motor6D")
        motor.Part0, motor.Part1 = base, arm
        motor.C0 = CFrame.new(0, 4, 0)
        motor.MaxVelocity = 0.05
        motor.DesiredAngle = 1
        motor.Parent = base
        task.wait(1)
        near("turned", motor.CurrentAngle, 1, 0.01)
        near("and the arm", math.abs(arm.CFrame.RightVector:Dot(Vector3.xAxis)), math.cos(1), 0.01)
        print("done")
        "#,
        70,
    );
}

/// The numbers are Studio's: each mover was given to a small block and a large one, which
/// went the same way.
#[test]
fn the_older_movers_move_a_heavy_part_as_a_light_one() {
    passes(
        r#"
        local all = Vector3.one * math.huge
        for n, size in { 2, 6 } do
            local function mover(z, class, props)
                local held = part { Size = Vector3.one * size, Position = Vector3.new(n * 20, 100, z) }
                local made = Instance.new(class)
                for key, value in props do made[key] = value end
                made.Parent = held
                return held
            end
            local held = mover(0, "BodyPosition", { Position = Vector3.new(n * 20, 110, 0), MaxForce = all, P = 100, D = 10 })
            local stopped = mover(20, "BodyVelocity", { Velocity = Vector3.new(0, 0, 40), MaxForce = all, P = 2 })
            local spun = mover(40, "BodyAngularVelocity", { AngularVelocity = Vector3.new(0, 10, 0), MaxTorque = all, P = 2 })
            local turned = mover(60, "BodyGyro", { CFrame = CFrame.Angles(0, math.rad(10), 0), MaxTorque = all, P = 20, D = 4 })
            local weak = mover(80, "BodyVelocity", { Velocity = Vector3.zero, MaxForce = Vector3.new(1, 0, 1) * size ^ 3 * 0.7 * 98.1 })
            weak.AssemblyLinearVelocity = Vector3.new(0, 0, 60)
            local highest, widest = 0, 0
            task.spawn(function()
                for _ = 1, 110 do
                    game:GetService("RunService").Heartbeat:Wait()
                    highest = math.max(highest, held.Position.Y)
                    widest = math.max(widest, math.deg(select(2, turned.CFrame:ToOrientation())))
                end
            end)
            task.wait(0.3)
            near("stopping", weak.AssemblyLinearVelocity.Z, 60 - 98.1 * 0.3, 2)
            near("at speed", stopped.AssemblyLinearVelocity, Vector3.new(0, 0, 40), 0.1)
            near("spinning", spun.AssemblyAngularVelocity, Vector3.new(0, 10, 0), 0.1)
            task.wait(1.7)
            near("past its goal", highest, 111.5, 0.1)
            near("held", held.Position.Y, 110, 0.05)
            near("turned past", widest, 14.7, 0.5)
            near("stopped", weak.AssemblyLinearVelocity.Z, 0, 0.01)
        end
        print("done")
        "#,
        300,
    );
}

#[test]
fn a_seat_stands_for_what_it_is_part_of() {
    passes(
        r#"
        local function root(class, of)
            local small = Instance.new(class)
            small.Position = Vector3.new(0, 80, 0)
            local large = part { Size = Vector3.one * 8, Position = Vector3.new(0, 86, 0) }
            for key, value in of do large[key] = value end
            local weld = Instance.new("WeldConstraint")
            weld.Part0, weld.Part1 = small, large
            weld.Parent = small
            small.Parent = workspace
            return large.AssemblyRootPart == small
        end
        check("a seat", root("Seat", {}), true)
        check("a vehicle's", root("VehicleSeat", {}), true)
        check("not a part", root("WedgePart", {}), false)
        check("not over a priority", root("Seat", { RootPriority = 1 }), false)
        print("done")
        "#,
        10,
    );
}
