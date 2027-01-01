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

/// As a game's hoverboard does: the character is left to physics and welded over a board,
/// and the older movers in the board carry both.
#[test]
fn older_movers_in_a_board_welded_under_it_carry_it() {
    passes(
        r#"
        humanoid:ChangeState(Enum.HumanoidStateType.Physics)
        local model = Instance.new("Model")
        model.Name = "Board"
        model.Parent = workspace.Walker
        local board = part { Name = "Main", Anchored = false, CanCollide = false, Size = Vector3.new(2, 0.4, 5), CFrame = root.CFrame * CFrame.new(0, -3.2, 0), Parent = model }
        local weld = Instance.new("Weld")
        weld.Part0, weld.Part1, weld.C0 = board, root, CFrame.new(0, 3.2, 0)
        weld.Parent = board
        local start = board.Position
        local along = Instance.new("BodyVelocity")
        along.MaxForce, along.P = Vector3.new(1.5e4, 0, 1.5e4), 800
        along.Velocity = Vector3.new(0, 0, 36)
        along.Parent = board
        local up = Instance.new("BodyPosition")
        up.MaxForce, up.P = Vector3.new(0, 9e6, 0), 10000
        up.Position = Vector3.new(0, start.Y + 2, 0)
        up.Parent = board
        local level = Instance.new("BodyGyro")
        level.MaxTorque, level.CFrame = Vector3.new(9e6, 0, 9e6), CFrame.new()
        level.Parent = board
        task.wait(1)
        check("goes along", board.Position.Z - start.Z > 25, true)
        near("the board is at its height", board.Position.Y, start.Y + 2, 0.3)
        near("and the rider over it", root.Position.Y - board.Position.Y, 3.2, 0.05)
        near("upright", root.CFrame.UpVector.Y, 1, 0.02)
        print("done")
        "#,
        90,
    );
}

/// One on its feet is pushed by a mover in what it wears just as by one in its root part,
/// however many welds there are between, whichever way round each is.
#[test]
fn a_mover_in_what_it_wears_pushes_one_on_its_feet_as_one_in_its_root_part_does() {
    passes(
        r#"
        local function worn(name, off)
            return part { Name = name, Anchored = false, CanCollide = false, Massless = true, Size = Vector3.one, CFrame = root.CFrame * CFrame.new(0, 0, off), Parent = workspace.Walker }
        end
        local strap, pack = worn("Strap", 1.5), worn("Pack", 2.5)
        local first = Instance.new("Weld")
        first.Part0, first.Part1, first.C0 = root, strap, CFrame.new(0, 0, 1.5)
        first.Parent = strap
        local second = Instance.new("Weld")
        second.Part0, second.Part1, second.C0 = pack, strap, CFrame.new(0, 0, -1)
        second.Parent = pack
        task.wait(0.5)
        check("on its feet", humanoid:GetState(), Enum.HumanoidStateType.Running)
        local ground = root.Position.Y
        local function lifted(by)
            local lift = Instance.new("BodyVelocity")
            lift.MaxForce, lift.P = Vector3.one * math.huge, 1e5
            lift.Velocity = Vector3.new(0, 20, 0)
            lift.Parent = by
            task.wait(0.5)
            local height = root.Position.Y - ground
            lift:Destroy()
            task.wait(1.5)
            near("down again", root.Position.Y, ground, 0.1)
            return height
        end
        local own = lifted(root)
        check("lifted", own > 5, true)
        near("as much by the pack", lifted(pack), own, 0.3)
        print("done")
        "#,
        310,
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
