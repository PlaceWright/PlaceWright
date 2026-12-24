//! Who is told of a touch, and when.

mod support;

use support::{passes, playing, run};

/// Has every touch of a part kept in a list, as `+Other` and `-Other`.
const LOG: &str = r#"
local function log(one)
    local told = {}
    one.Touched:Connect(function(other) table.insert(told, "+" .. other.Name) end)
    one.TouchEnded:Connect(function(other) table.insert(told, "-" .. other.Name) end)
    return told
end
-- What bounces touches again: only the first few are told of.
local function list(told, first)
    return table.concat(told, " ", 1, if first then math.min(first, #told) else #told)
end
"#;

fn touches(source: &str, steps: usize) {
    passes(&format!("{LOG}{source}"), steps);
}

#[test]
fn both_parts_are_told_once_when_they_meet_and_once_when_they_part() {
    touches(
        r#"
        local ball = part { Name = "Ball", Position = Vector3.new(0, 6, 0) }
        local of_ball, of_floor = log(ball), log(workspace.Floor)
        check("not yet", list(of_ball), "")
        task.wait(1.5)
        check("landed", { list(of_ball, 1), list(of_floor, 1) }, { "+Floor", "+Ball" })
        check("rests on it", { of_ball[#of_ball], of_floor[#of_floor] }, { "+Floor", "+Ball" })
        table.clear(of_ball)
        table.clear(of_floor)
        check("only resting on it", ball:GetTouchingParts(), {})
        ball.AssemblyLinearVelocity = Vector3.new(0, 40, 0)
        task.wait(0.2)
        check("left", { list(of_ball), list(of_floor) }, { "-Floor", "-Ball" })
        print("done")
        "#,
        150,
    );
}

#[test]
fn a_part_that_is_passed_through_is_touched_and_two_anchored_ones_are_not() {
    touches(
        r#"
        local coin = part { Name = "Coin", Anchored = true, CanCollide = false, Position = Vector3.new(0, 12, 0), Size = Vector3.new(4, 0.2, 4) }
        local wall = part { Name = "Wall", Anchored = true, Position = Vector3.new(0, 12, 0) }
        local of_coin = log(coin)
        -- Fast enough to be on one side of the coin in one step and the other in the next.
        local shot = part { Name = "Shot", Size = Vector3.new(1, 1, 1), Position = Vector3.new(1.5, 30, 0) }
        wall.CanTouch = false
        wall.CanCollide = false
        shot.AssemblyLinearVelocity = Vector3.new(0, -900, 0)
        task.wait(0.2)
        check("coin", list(of_coin, 2), "+Shot -Shot")
        shot:Destroy()
        table.clear(of_coin)

        -- One moved by a script into an anchored one is not a touch of two held parts.
        wall.CanTouch = true
        wall.CFrame = CFrame.new(0, 12.1, 0)
        task.wait(0.1)
        check("two held", list(of_coin), "")
        print("done")
        "#,
        60,
    );
}

#[test]
fn a_part_that_may_not_be_touched_tells_nothing() {
    touches(
        r#"
        local pad = part { Name = "Pad", Anchored = true, CanTouch = false, Position = Vector3.new(0, 0.5, 0), Size = Vector3.new(8, 1, 8) }
        check("cannot listen", pcall(function() pad.Touched:Connect(print) end), false)
        check("nothing is added", #pad:GetChildren(), 0)
        local ball = part { Name = "Ball", Position = Vector3.new(0, 6, 0) }
        local of_ball = log(ball)
        check("a transmitter while it is heard", ball:FindFirstChildOfClass("TouchTransmitter") ~= nil, true)
        task.wait(1)
        check("lands on it", { math.round(ball.Position.Y), list(of_ball) }, { 3, "" })
        print("done")
        "#,
        90,
    );
}

#[test]
fn parts_of_one_assembly_do_not_touch_and_groups_count_only_when_asked() {
    touches(
        r#"
        local groups = game:GetService("PhysicsService")
        groups:RegisterCollisionGroup("Air")
        groups:CollisionGroupSetCollidable("Air", "Default", false)
        local ring = part { Name = "Ring", Anchored = true, CollisionGroup = "Air", Position = Vector3.new(0, 8, 0), Size = Vector3.new(8, 1, 8) }
        local base = part { Name = "Base", Position = Vector3.new(0, 14, 0), Size = Vector3.new(4, 1, 4) }
        local top = part { Name = "Top", Position = Vector3.new(0, 15, 0), Size = Vector3.new(4, 1, 4) }
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1 = base, top
        weld.Parent = base
        local of_ring, of_base = log(ring), log(base)
        task.wait(1.2)
        check("through the ring", list(of_ring), "+Base +Top -Base -Top")
        check("never its own", list(of_base, 3), "+Ring -Ring +Floor")
        print("done")
        "#,
        100,
    );
    let world = playing();
    let workspace = world.model.borrow().service("Workspace").unwrap();
    let on = placewright_core::Value::Bool(true);
    let set = world
        .model
        .borrow_mut()
        .set_unchecked(workspace, "TouchesUseCollisionGroups", on);
    set.unwrap();
    run(
        &world,
        &format!(
            "{LOG}{}",
            r#"
        local groups = game:GetService("PhysicsService")
        groups:RegisterCollisionGroup("Air")
        groups:CollisionGroupSetCollidable("Air", "Default", false)
        local ring = part { Name = "Ring", Anchored = true, CollisionGroup = "Air", Position = Vector3.new(0, 8, 0), Size = Vector3.new(8, 1, 8) }
        part { Name = "Base", Position = Vector3.new(0, 14, 0) }
        local of_ring = log(ring)
        task.wait(1.2)
        check("groups count", list(of_ring), "")
        print("done")
        "#
        ),
        100,
    );
    assert_eq!(world.printed(), ["done"]);
}

#[test]
fn a_destroyed_part_is_parted_from_and_a_loose_end_stops_telling() {
    touches(
        r#"
        local ball = part { Name = "Ball", Position = Vector3.new(0, 2.02, 0) }
        local of_floor = log(workspace.Floor)
        task.wait(0.5)
        ball:Destroy()
        task.wait(0.1)
        check("gone", list(of_floor), "+Ball -Ball")
        local once = 0
        local other = part { Name = "Other", Position = Vector3.new(0, 4, 0) }
        local link = other.Touched:Connect(function() once += 1 end)
        link:Disconnect()
        task.wait(1)
        check("let go", once, 0)
        check("its transmitter went", other:FindFirstChildOfClass("TouchTransmitter"), nil)
        print("done")
        "#,
        130,
    );
}

#[test]
fn touches_come_between_the_step_and_what_follows_it() {
    passes(
        r#"
        local RunService = game:GetService("RunService")
        local ball = part { Name = "Ball", Position = Vector3.new(0, 4, 0) }
        local order = {}
        local stepped = 0
        RunService.Stepped:Connect(function() stepped += 1 end)
        local touched
        ball.Touched:Connect(function() touched = stepped end)
        RunService.Heartbeat:Connect(function()
            if touched and #order == 0 then
                table.insert(order, touched == stepped)
            end
        end)
        task.wait(1)
        check("told before the same step's Heartbeat", order, { true })
        print("done")
        "#,
        80,
    );
}

#[test]
fn a_part_hears_of_what_struck_it_and_how_hard() {
    passes(
        r#"
        local ball = part { Name = "Ball", Position = Vector3.new(0, 6, 0) }
        local first
        local link = ball:BindToCollisionSummaries(function(list) first = first or list end)
        task.wait(1)
        check("whole", { first[1].Part0, first[1].Part1 }, { ball, workspace.Floor })
        near("up out of the floor", math.abs(first[1].Normal.Y), 1, 0.01)
        near("where", first[1].Point.Y, 0, 0.1)
        near("speed", first[1].RelativeVelocity.Magnitude, math.sqrt(2 * 196.2 * 4), 4)
        check("frozen", table.isfrozen(first[1]), true)
        link:Disconnect()
        print("done")
        "#,
        80,
    );
}
