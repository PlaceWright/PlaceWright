//! A character met by what pushes parts: velocities, conveyors, touches and movers.

use crate::support::{passes_in, walking};

fn passes(source: &str, steps: usize) {
    let start = "local root = workspace.Walker.HumanoidRootPart\n\
                 local humanoid = workspace.Walker.Humanoid\n";
    passes_in(&walking(), &format!("{start}{source}"), steps);
}

#[test]
fn a_velocity_or_a_push_throws_it() {
    passes(
        r#"
        local ground = root.Position.Y
        root.AssemblyLinearVelocity = Vector3.new(0, 80, 0)
        task.wait(0.3)
        check("up", root.Position.Y > ground + 10, true)
        check("falling free", humanoid:GetState(), Enum.HumanoidStateType.Freefall)
        task.wait(1.5)
        near("down again", root.Position.Y, ground, 0.1)
        root:ApplyImpulse(Vector3.new(0, 60, 0) * root.AssemblyMass)
        task.wait(0.2)
        check("pushed", root.Position.Y > ground + 5, true)
        print("done")
        "#,
        140,
    );
}

#[test]
fn it_is_carried_by_a_conveyor_without_walking() {
    passes(
        r#"
        local belt = part { Anchored = true, Size = Vector3.new(200, 1, 20), Position = Vector3.new(0, 0, 0) }
        belt.AssemblyLinearVelocity = Vector3.new(8, 0, 0)
        task.wait(1)
        near("carried", root.AssemblyLinearVelocity.X, 8, 0.1)
        local fastest = 0
        humanoid.Running:Connect(function(speed) fastest = math.max(fastest, speed) end)
        task.wait(0.5)
        near("stands", fastest, 0, 0.1)
        print("done")
        "#,
        110,
    );
}

#[test]
fn its_limbs_touch_what_it_walks_into_and_its_humanoid_says_which() {
    passes(
        r#"
        local pad = part { Name = "Pad", Anchored = true, CanCollide = false, Position = Vector3.new(0, 1, -8), Size = Vector3.new(6, 2, 2) }
        local by, limbs = {}, {}
        pad.Touched:Connect(function(limb) by[limb.Name] = limb.Parent end)
        humanoid.Touched:Connect(function(other, limb) if other == pad then limbs[limb.Name] = true end end)
        task.wait(0.1)
        check("not yet", next(by), nil)
        humanoid:Move(Vector3.new(0, 0, -1))
        task.wait(1)
        check("some limb", next(by) ~= nil, true)
        for name, parent in by do check(name, parent, workspace.Walker) end
        check("the humanoid too", next(limbs) ~= nil, true)
        print("done")
        "#,
        90,
    );
}

#[test]
fn an_older_mover_in_its_root_part_moves_it() {
    passes(
        r#"
        local lift = Instance.new("BodyVelocity")
        lift.MaxForce = Vector3.one * math.huge
        lift.P = 1e5
        lift.Velocity = Vector3.new(0, 20, 0)
        lift.Parent = root
        local ground = root.Position.Y
        task.wait(1)
        near("flies", root.Position.Y - ground, 20, 3)
        lift:Destroy()
        task.wait(1.5)
        near("and lands", root.Position.Y, ground, 0.1)
        print("done")
        "#,
        160,
    );
}

#[test]
fn what_its_group_does_not_meet_lets_it_through() {
    passes(
        r#"
        local groups = game:GetService("PhysicsService")
        groups:RegisterCollisionGroup("Walkers")
        groups:RegisterCollisionGroup("Doors")
        groups:CollisionGroupSetCollidable("Walkers", "Doors", false)
        for _, one in workspace.Walker:GetDescendants() do
            if one:IsA("BasePart") then one.CollisionGroup = "Walkers" end
        end
        part { Anchored = true, CollisionGroup = "Doors", Position = Vector3.new(0, 5, -6), Size = Vector3.new(20, 10, 1) }
        humanoid:Move(Vector3.new(0, 0, -1))
        task.wait(1)
        check("through", root.Position.Z < -10, true)
        print("done")
        "#,
        80,
    );
}

/// The wall a character slides down is beside it, whatever way the two turn out to touch:
/// it is no floor to be lifted onto, and does not hide the one below.
#[test]
fn one_that_falls_along_a_wall_lands_on_the_floor() {
    passes(
        r#"
        part { Anchored = true, Size = Vector3.new(1, 40, 60), Position = Vector3.new(23.5, 20, 0) }
        part { Anchored = true, Size = Vector3.new(60, 40, 1), Position = Vector3.new(0, 20, 23.5) }
        local ground = root.Position.Y
        local wrong = {}
        for try = 1, 60 do
            local turn = (try % 7 - 3) * 0.2 + (if try % 2 == 0 then math.pi / 2 else 0)
            humanoid:Move(Vector3.new(math.cos(turn), 0, math.sin(turn)))
            root.CFrame = if try % 2 == 0
                then CFrame.new(try % 11 - 5, ground + 4 + try * 0.137, 21.5)
                else CFrame.new(21.5, ground + 4 + try * 0.137, try % 11 - 5)
            root.Velocity = Vector3.zero
            local fell = false
            for _ = 1, 32 do
                task.wait()
                local off = root.Position.Y - ground
                fell = fell or off < 0.1
                -- A step's fall is all it may go past the floor.
                if fell and math.abs(off) > 0.1 then
                    table.insert(wrong, `try {try}: {off} off at {root.AssemblyLinearVelocity.Y}`)
                    break
                end
            end
            if not fell then
                table.insert(wrong, `try {try}: never down`)
            end
        end
        check("off the floor", table.concat(wrong, "\n"), "")
        print("done")
        "#,
        2200,
    );
}
