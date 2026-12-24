//! Ways through a world, as `PathfindingService` finds them for scripts.

mod support;

use std::rc::Rc;

use placewright_core::DataModel;
use placewright_testkit::world::World;
use support::{playing, run};

/// What the scripts here start with: `find` computes a path with the given parameters, and
/// `crosses` says whether it goes over a block.
const FINDING: &str = r#"
local PathfindingService = game:GetService("PathfindingService")
local OK, NONE = Enum.PathStatus.Success, Enum.PathStatus.NoPath
local function find(from, to, params)
    local path = PathfindingService:CreatePath(params)
    path:ComputeAsync(from, to)
    return path
end
local function crosses(path, low, high)
    local points = path:GetWaypoints()
    for n = 2, #points do
        for part = 0, 1, 0.05 do
            local at = points[n - 1].Position:Lerp(points[n].Position, part)
            if at.X > low.X and at.X < high.X and at.Z > low.Z and at.Z < high.Z
                and at.Y > low.Y and at.Y < high.Y then
                return true
            end
        end
    end
    return false
end
local function has(path, action, label)
    for _, point in path:GetWaypoints() do
        if point.Action.Name == action and point.Label == label then return true end
    end
    return false
end
local WEST, EAST = Vector3.new(-20, 0.5, 0), Vector3.new(20, 0.5, 0)
local function wall(props)
    props.Anchored = true
    props.Size = props.Size or Vector3.new(2, 20, 40)
    return part(props)
end
"#;

fn passes_in(world: &World, source: &str, steps: usize) {
    run(world, &format!("{FINDING}{source}"), steps);
    assert_eq!(world.printed(), ["done"]);
}

fn passes(source: &str, steps: usize) {
    passes_in(&playing(), source, steps);
}

#[test]
fn a_path_goes_straight_or_round_a_wall_with_points_to_follow() {
    passes(
        r#"
        local fresh = PathfindingService:CreatePath()
        check("class", fresh.ClassName, "Path")
        check("fresh", #fresh:GetWaypoints(), 0)
        local path = find(WEST, EAST)
        check("status", path.Status, OK)
        local points = path:GetWaypoints()
        check("type", typeof(points[1]), "PathWaypoint")
        near("from", points[1].Position, Vector3.new(-20, 0, 0), 1)
        near("to", points[#points].Position, Vector3.new(20, 0, 0), 1)
        for n = 2, #points do
            check("spaced", (points[n].Position - points[n - 1].Position).Magnitude < 4.1, true)
            check("walked", points[n].Action, Enum.PathWaypointAction.Walk)
        end
        check("only the ends", #find(WEST, EAST, { WaypointSpacing = math.huge }):GetWaypoints(), 2)

        local barrier = wall { Position = Vector3.new(0, 10, 0) }
        path = find(WEST, EAST)
        check("round", path.Status, OK)
        check("through", crosses(path, Vector3.new(-1.9, -1, -20.9), Vector3.new(1.9, 20, 20.9)), false)
        -- What does not collide is not there, nor is what a modifier lets through.
        barrier.CanCollide = false
        check("a ghost", #find(WEST, EAST, { WaypointSpacing = math.huge }):GetWaypoints(), 2)
        barrier.CanCollide = true
        local modifier = Instance.new("PathfindingModifier")
        modifier.PassThrough = true
        modifier.Parent = barrier
        check("a door", #find(WEST, EAST, { WaypointSpacing = math.huge }):GetWaypoints(), 2)
        modifier:Destroy()
        check("a wall again", #find(WEST, EAST, { WaypointSpacing = math.huge }):GetWaypoints() > 2, true)

        -- Inside something solid, and boxed in.
        check("inside", find(WEST, Vector3.new(0, 10, 0)).Status, NONE)
        for _, at in { { 24, 0, 2, 10 }, { 16, 0, 2, 10 }, { 20, 4, 10, 2 }, { 20, -4, 10, 2 } } do
            wall { Position = Vector3.new(at[1], 10, at[2]), Size = Vector3.new(at[3], 20, at[4]) }
        end
        path = find(WEST, EAST)
        check("boxed in", path.Status, NONE)
        check("no points", #path:GetWaypoints(), 0)
        print("done")
        "#,
        120,
    );
}

#[test]
fn an_agent_goes_only_where_it_fits_jumps_and_climbs() {
    passes(
        r#"
        -- A room 60 studs across with a door five wide in the wall down its middle.
        for _, z in { -30, 30 } do
            wall { Position = Vector3.new(0, 10, z), Size = Vector3.new(80, 20, 2) }
        end
        for _, x in { -40, 40 } do
            wall { Position = Vector3.new(x, 10, 0), Size = Vector3.new(2, 20, 62) }
        end
        local left = wall { Position = Vector3.new(0, 10, -16.25), Size = Vector3.new(2, 20, 27.5) }
        local right = wall { Position = Vector3.new(0, 10, 16.25), Size = Vector3.new(2, 20, 27.5) }
        check("through the door", find(WEST, EAST).Status, OK)
        check("too wide", find(WEST, EAST, { AgentRadius = 5 }).Status, NONE)
        local lintel = wall { Position = Vector3.new(0, 11, 0), Size = Vector3.new(2, 10, 5) }
        check("under it", find(WEST, EAST).Status, OK)
        check("too tall", find(WEST, EAST, { AgentHeight = 8 }).Status, NONE)
        lintel:Destroy()

        -- A sill in the door, to be jumped.
        local sill = wall { Position = Vector3.new(0, 2, 0), Size = Vector3.new(2, 4, 5) }
        local path = find(WEST, EAST)
        check("over the sill", path.Status, OK)
        check("a jump", has(path, "Jump", "Jump"), true)
        check("without jumping", find(WEST, EAST, { AgentCanJump = false }).Status, NONE)
        sill.Size, sill.Position = Vector3.new(2, 20, 5), Vector3.new(0, 10, 0)
        check("too high", find(WEST, EAST).Status, NONE)

        -- A platform that only a truss leads up to.
        wall { Position = Vector3.new(20, 7.5, 0), Size = Vector3.new(16, 15, 16) }
        part({ Size = Vector3.new(2, 16, 2), Position = Vector3.new(11, 8, 0), Anchored = true }, "TrussPart")
        local foot, top = Vector3.new(4, 0.5, 0), Vector3.new(20, 15.5, 0)
        check("no climber", find(foot, top).Status, NONE)
        path = find(foot, top, { AgentCanClimb = true })
        check("climbs", path.Status, OK)
        check("a climb", has(path, "Walk", "Climb") or has(path, "Custom", "Climb"), true)
        check("not at that cost", find(foot, top, { AgentCanClimb = true, Costs = { Climb = math.huge } }).Status, NONE)
        print("done")
        "#,
        120,
    );
}

#[test]
fn slopes_and_steps_are_walked_unless_they_are_too_steep() {
    passes(
        r#"
        local function ramp(degrees, z)
            local high = 12
            local long = high / math.sin(math.rad(degrees))
            local run = high / math.tan(math.rad(degrees))
            local slope = part {
                Size = Vector3.new(long, 1, 8), Anchored = true,
                CFrame = CFrame.new(-run / 2, high / 2, z) * CFrame.Angles(0, 0, math.rad(degrees))
                    * CFrame.new(0, -0.5, 0),
            }
            wall { Position = Vector3.new(6, 6, z), Size = Vector3.new(12, 12, 8) }
            return Vector3.new(-run - 8, 0.5, z), Vector3.new(6, 12.5, z)
        end
        local foot, top = ramp(35, 0)
        check("gentle", find(foot, top, { AgentCanJump = false }).Status, OK)
        foot, top = ramp(75, 40)
        check("steep", find(foot, top, { AgentCanJump = false }).Status, NONE)
        for n = 1, 12 do
            wall { Position = Vector3.new(n * 2, n / 2, 80), Size = Vector3.new(2, n, 8) }
        end
        check("steps", find(Vector3.new(-6, 0.5, 80), Vector3.new(24, 12.5, 80), { AgentCanJump = false }).Status, OK)
        print("done")
        "#,
        120,
    );
}

#[test]
fn costs_keep_a_path_off_a_material_or_a_region() {
    passes(
        r#"
        local sand = wall { Position = Vector3.new(0, -0.4, 0), Size = Vector3.new(10, 1, 30), Material = Enum.Material.Sand }
        local low, high = Vector3.new(-4, -2, -14), Vector3.new(4, 4, 14)
        check("free", crosses(find(WEST, EAST), low, high), true)
        check("dear", crosses(find(WEST, EAST, { Costs = { Sand = 20 } }), low, high), false)
        check("cheap", crosses(find(WEST, EAST, { Costs = { Sand = 1.1 } }), low, high), true)
        check("another", crosses(find(WEST, EAST, { Costs = { Grass = 20 } }), low, high), true)

        -- A region that is no obstacle, by the label of its modifier.
        sand:Destroy()
        local danger = part { Anchored = true, CanCollide = false, Transparency = 1,
            Position = Vector3.new(0, 5, 0), Size = Vector3.new(10, 10, 30) }
        local modifier = Instance.new("PathfindingModifier")
        modifier.Label = "DangerZone"
        modifier.Parent = danger
        check("nobody minds", crosses(find(WEST, EAST), low, high), true)
        local wary = { Costs = { DangerZone = math.huge } }
        check("not to be crossed", crosses(find(WEST, EAST, wary), low, high), false)
        check("not to be entered", find(WEST, Vector3.new(0, 0.5, 0), wary).Status, NONE)
        modifier.Label = "Fine"
        check("another name", crosses(find(WEST, EAST, wary), low, high), true)
        print("done")
        "#,
        120,
    );
}

#[test]
fn a_link_crosses_what_cannot_be_walked() {
    passes(
        r#"
        -- An island in the air.
        wall { Position = Vector3.new(60, 40, 0), Size = Vector3.new(20, 2, 20) }
        local island = Vector3.new(60, 41.5, 0)
        check("out of reach", find(WEST, island).Status, NONE)
        local function attachment(at)
            local made = Instance.new("Attachment")
            made.Parent = part { Anchored = true, CanCollide = false, Position = at, Size = Vector3.one }
            return made
        end
        local link = Instance.new("PathfindingLink")
        link.Attachment0, link.Attachment1 = attachment(Vector3.new(30, 0.5, 0)), attachment(Vector3.new(54, 41.5, 0))
        link.Label, link.IsBidirectional = "UseBoat", false
        link.Parent = workspace
        local path = find(WEST, island)
        check("by boat", path.Status, OK)
        check("said so", has(path, "Custom", "UseBoat"), true)
        check("one way", find(island + Vector3.new(4, 0, 4), WEST, { AgentCanJump = false }).Status, NONE)
        link.IsBidirectional = true
        check("both ways", find(island + Vector3.new(4, 0, 4), WEST, { AgentCanJump = false }).Status, OK)
        check("not at that cost", find(WEST, island, { Costs = { UseBoat = math.huge } }).Status, NONE)
        print("done")
        "#,
        120,
    );
}

#[test]
fn a_path_tells_when_it_closes_and_opens_and_where() {
    passes(
        r#"
        local path = PathfindingService:CreatePath()
        local said = {}
        path.Blocked:Connect(function(index) table.insert(said, { "closed", index }) end)
        path.Unblocked:Connect(function(index) table.insert(said, { "open", index }) end)
        path:ComputeAsync(WEST, EAST)
        local points = path:GetWaypoints()
        task.wait(0.2)
        check("quiet", #said, 0)
        check("nothing in the way", path:CheckOcclusionAsync(1), -1)

        local rock = wall { Position = Vector3.new(6, 60, 0), Size = Vector3.new(3, 8, 8) }
        task.wait(0.2)
        check("overhead", #said, 0)
        rock.Position = Vector3.new(6, 4, 0)
        task.wait(0.2)
        check("once", #said, 1)
        check("closed", said[1][1], "closed")
        local index = said[1][2]
        check("where", points[index].Position.X > 1.5 and points[index - 1].Position.X < 4.5, true)
        check("found", path:CheckOcclusionAsync(1), index)
        check("ahead of it", path:CheckOcclusionAsync(#points), -1)
        rock:Destroy()
        task.wait(0.2)
        check("opened", said[2], { "open", index })
        check("clear", path:CheckOcclusionAsync(1), -1)

        -- Things that fall in the way and lie there.
        part { Position = Vector3.new(-8, 6, 0), Size = Vector3.new(8, 8, 8) }
        task.wait(2)
        check("it fell", said[3][1], "closed")
        check("before", said[3][2] < index, true)
        for _, bad in { -1, #points + 1 } do
            check("out of range", (pcall(path.CheckOcclusionAsync, path, bad)), false)
        end
        print("done")
        "#,
        240,
    );
}

#[test]
fn arguments_that_are_wrong_are_refused_and_older_members_answer() {
    passes(
        r#"
        local function refuses(what, call, ...)
            local ok, message = pcall(call, PathfindingService, ...)
            check(what, ok, false)
            return message
        end
        refuses("a number", PathfindingService.CreatePath, 5)
        refuses("a radius", PathfindingService.CreatePath, { AgentRadius = "wide" })
        refuses("a flag", PathfindingService.CreatePath, { AgentCanJump = 1 })
        refuses("costs", PathfindingService.CreatePath, { Costs = 3 })
        refuses("a cost", PathfindingService.CreatePath, { Costs = { Water = "dear" } })
        refuses("no end", PathfindingService.FindPathAsync, WEST)
        local far = refuses("far", PathfindingService.ComputeRawPathAsync, WEST, EAST, 513)
        check("said", far:find("MaxDistance is too large", 1, true) ~= nil, true)
        local path = PathfindingService:CreatePath({ Unknown = true })
        check("no points to go to", (pcall(path.ComputeAsync, path, WEST)), false)
        check("not made by hand", (pcall(Instance.new, "Path")), false)
        check("not its method", (pcall(function() return workspace.GetWaypoints end)), false)

        path = PathfindingService:FindPathAsync(WEST, EAST)
        check("found", path.Status, OK)
        check("coordinates", #path:GetPointCoordinates(), #path:GetWaypoints())
        check("points", typeof(path:GetPointCoordinates()[1]), "Vector3")
        check("raw", PathfindingService:ComputeRawPathAsync(WEST, EAST, 100).Status, OK)
        local smooth = PathfindingService:ComputeSmoothPathAsync(WEST, EAST, 100)
        check("smooth", #smooth:GetWaypoints(), 2)
        local short = PathfindingService:ComputeRawPathAsync(WEST, EAST, 20)
        check("short", short.Status, Enum.PathStatus.ClosestOutOfRange)
        check("cut", #short:GetWaypoints() > 1, true)
        print("done")
        "#,
        120,
    );
}

#[test]
fn terrain_is_walked_and_its_water_swum_unless_it_costs_too_much() {
    let mut model = DataModel::new(Rc::new(placewright_classdata::class_db()));
    let workspace = model.create_service("Workspace").unwrap();
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    let world = World::over(model);
    placewright_simulation::attach(&world.runtime, |_, _| true);
    world.steps(1);
    passes_in(
        &world,
        r#"
        local terrain = workspace.Terrain
        local Ground, Water = Enum.Material.Grass, Enum.Material.Water
        terrain:FillBlock(CFrame.new(0, -16, 0), Vector3.new(128, 32, 128), Ground)
        local west, east = Vector3.new(-40, 1, 0), Vector3.new(40, 1, 0)
        local path = find(west, east)
        check("over grass", path.Status, OK)
        check("no grass", find(west, east, { Costs = { Grass = math.huge } }).Status, NONE)

        -- A river from side to side, 12 deep.
        local river = Vector3.new(24, 16, 128)
        terrain:FillBlock(CFrame.new(0, -8, 0), river, Enum.Material.Air)
        terrain:FillBlock(CFrame.new(0, -8, 0), river, Water)
        path = find(west, east, { AgentCanJump = false })
        check("swum", path.Status, OK)
        for _, point in path:GetWaypoints() do
            check("on its surface", point.Position.Y > -6, true)
        end
        local dry = { AgentCanJump = false, Costs = { Water = math.huge } }
        check("not wet", find(west, east, dry).Status, NONE)
        -- A ford, made while the game runs.
        terrain:FillBlock(CFrame.new(0, -8, 40), Vector3.new(24, 16, 24), Ground)
        path = find(west, east, dry)
        check("by the ford", path.Status, OK)
        check("there", crosses(path, Vector3.new(-6, -8, 28), Vector3.new(6, 8, 52)), true)
        print("done")
        "#,
        240,
    );
}

/// A server's world as large as games have, with everybody asking.
#[test]
fn many_paths_are_answered_together() {
    passes(
        r#"
        for n = 0, 399 do
            local x, z = n % 20 * 12 - 114, n // 20 * 12 - 114
            wall { Position = Vector3.new(x, 5, z), Size = Vector3.new(5, 10, 5) }
        end
        local left = 24
        for n = 1, 24 do
            task.spawn(function()
                local path = find(Vector3.new(-120, 0.5, n * 8 - 96), Vector3.new(120, 0.5, 96 - n * 8))
                check("found", path.Status, OK)
                left -= 1
                if left == 0 then print("done") end
            end)
        end
        "#,
        240,
    );
}

#[test]
fn a_character_walks_a_path_to_its_end() {
    passes(
        r#"
        wall { Position = Vector3.new(0, 10, 0) }
        wall { Position = Vector3.new(0, 2, 25), Size = Vector3.new(4, 4, 10) }
        wall { Position = Vector3.new(0, 10, 50), Size = Vector3.new(2, 20, 40) }
        wall { Position = Vector3.new(0, 10, -119), Size = Vector3.new(2, 20, 200) }
        wall { Position = Vector3.new(0, 10, 119), Size = Vector3.new(2, 20, 100) }
        local description = Instance.new("HumanoidDescription")
        local rig = game:GetService("Players"):CreateHumanoidModelFromDescriptionAsync(description, Enum.HumanoidRigType.R15)
        rig:PivotTo(CFrame.new(-20, 4, 0))
        rig.Parent = workspace
        task.wait(0.5)
        local humanoid = rig.Humanoid
        local path = find(rig.HumanoidRootPart.Position, EAST)
        check("found", path.Status, OK)
        check("over the block", has(path, "Jump", "Jump"), true)
        for _, point in path:GetWaypoints() do
            if point.Action == Enum.PathWaypointAction.Jump then humanoid.Jump = true end
            humanoid:MoveTo(point.Position)
            check(`gets to {point.Position}`, humanoid.MoveToFinished:Wait(), true)
        end
        near("the end", rig.HumanoidRootPart.Position * Vector3.new(1, 0, 1), Vector3.new(20, 0, 0), 2)
        print("done")
        "#,
        1500,
    );
}

#[test]
#[ignore = "a timing, for a release build: cargo test --release -p placewright-simulation --test paths -- --ignored --nocapture"]
#[allow(clippy::disallowed_types)]
fn how_long_a_step_takes_with_twelve_asking_among_five_thousand_parts() {
    let world = playing();
    world.run(
        r#"
        local random = Random.new(7)
        for n = 1, 5000 do
            local part = Instance.new("Part")
            part.Anchored = true
            part.Size = Vector3.new(random:NextInteger(2, 14), random:NextInteger(1, 24), random:NextInteger(2, 14))
            part.CFrame = CFrame.new(random:NextNumber(-400, 400), part.Size.Y / 2, random:NextNumber(-400, 400))
                * CFrame.Angles(0, random:NextNumber(0, 6), 0)
            part.Parent = workspace
        end
        "#,
    );
    let time = |what: &str, steps: usize| {
        let mut took: Vec<f64> = (0..steps)
            .map(|_| {
                let from = std::time::Instant::now();
                world.steps(1);
                from.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        took.sort_by(f64::total_cmp);
        let mean = took.iter().sum::<f64>() / steps as f64;
        println!(
            "{what}: {mean:.2} ms a step, half under {:.2}, 95 in 100 under {:.2}",
            took[steps / 2],
            took[steps * 95 / 100]
        );
    };
    world.steps(60);
    time("nobody asks", 600);
    world.run(
        r#"
        local PathfindingService = game:GetService("PathfindingService")
        local random = Random.new(3)
        _G.asked, _G.waited = 0, 0
        local function off(by) return Vector3.new(random:NextNumber(-by, by), 0, random:NextNumber(-by, by)) end
        for n = 1, 12 do
            task.spawn(function()
                local path = PathfindingService:CreatePath()
                path.Blocked:Connect(function() end)
                local at = Vector3.new(0, 1, 0) + off(380)
                local goal = at + off(150)
                while true do
                    local since = time()
                    path:ComputeAsync(at, goal)
                    _G.asked += 1
                    _G.waited += time() - since
                    local points = path:GetWaypoints()
                    if points[4] then
                        at, goal = points[4].Position + Vector3.yAxis, goal + off(3)
                    else
                        at = Vector3.new(0, 1, 0) + off(380)
                        goal = at + off(150)
                    end
                    task.wait(0.2)
                end
            end)
        end
        "#,
    );
    time("twelve ask", 1200);
    world.run("print(`{_G.asked} paths, {_G.waited / _G.asked} s each`)");
    println!("{:?}", world.printed());
}
