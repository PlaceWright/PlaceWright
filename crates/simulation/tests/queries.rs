//! What a script finds by looking into the world: rays, sent shapes and overlaps.

mod support;

use support::passes;

#[test]
fn a_ray_goes_by_every_field_of_its_params() {
    passes(
        r#"
        local down = Vector3.new(0, -50, 0)
        local from = Vector3.new(0, 20, 0)
        local a = part { Name = "A", Anchored = true, Position = Vector3.new(0, 8, 0) }
        local b = part { Name = "B", Anchored = true, Position = Vector3.new(0, 2, 0), Material = Enum.Material.Wood }

        local hit = workspace:Raycast(from, down)
        check("type", typeof(hit), "RaycastResult")
        check("nearest", hit.Instance, a)
        near("point", hit.Position, Vector3.new(0, 10, 0))
        near("normal", hit.Normal, Vector3.yAxis)
        near("distance", hit.Distance, 10)

        local params = RaycastParams.new()
        check("type of params", typeof(params), "RaycastParams")
        params:AddToFilter(a)
        hit = workspace:Raycast(from, down, params)
        check("past it", hit.Instance, b)
        check("material", hit.Material, Enum.Material.Wood)
        params:AddToFilter({ b })
        check("past both", workspace:Raycast(from, down, params).Instance.Name, "Floor")
        params.FilterType = Enum.RaycastFilterType.Include
        check("of those", workspace:Raycast(from, down, params).Instance, a)
        params.FilterDescendantsInstances = {}
        check("of none", workspace:Raycast(from, down, params), nil)

        -- A part that does not collide is found, unless it may not be or colliding counts.
        a.CanCollide = false
        check("not solid", workspace:Raycast(from, down).Instance, a)
        local solid = RaycastParams.new()
        solid.RespectCanCollide = true
        check("only solid", workspace:Raycast(from, down, solid).Instance, b)
        a.CanQuery = false
        check("not asked", workspace:Raycast(from, down).Instance, b)
        a.CanCollide = true
        check("a solid one is always found", workspace:Raycast(from, down).Instance, a)

        -- A ray from inside a part does not find it.
        check("inside", workspace:Raycast(Vector3.new(0, 8, 0), down).Instance, b)
        check("short", workspace:Raycast(from, Vector3.new(0, -9, 0)), nil)

        -- Where a part is now, before the next step.
        a.Position = Vector3.new(100, 8, 0)
        check("moved", workspace:Raycast(from, down).Instance, b)
        b:Destroy()
        check("gone", workspace:Raycast(from, down).Instance.Name, "Floor")

        local PhysicsService = game:GetService("PhysicsService")
        PhysicsService:RegisterCollisionGroup("Ghosts")
        PhysicsService:RegisterCollisionGroup("Seekers")
        PhysicsService:CollisionGroupSetCollidable("Ghosts", "Seekers", false)
        a.Position = Vector3.new(0, 8, 0)
        a.CollisionGroup = "Ghosts"
        local seek = RaycastParams.new()
        seek.CollisionGroup = "Seekers"
        check("group", workspace:Raycast(from, down, seek).Instance.Name, "Floor")
        print("done")
        "#,
        0,
    );
}

#[test]
fn shapes_are_exact() {
    passes(
        r#"
        local down = Vector3.new(0, -50, 0)
        local function height(x, z)
            return workspace:Raycast(Vector3.new(x, 40, z), down).Position.Y
        end
        -- A wedge is as high as the part at its back and slopes to its front.
        local wedge = part({ Anchored = true, Position = Vector3.new(0, 2, 0) }, "WedgePart")
        near("back", height(0, 1.9), 3.9, 0.02)
        near("middle", height(0, 0), 2, 0.02)
        near("front", height(0, -1.9), 0.1, 0.02)
        wedge:Destroy()
        -- A corner wedge comes to a point over one corner.
        local corner = part({ Anchored = true, Position = Vector3.new(0, 2, 0) }, "CornerWedgePart")
        near("point", height(1.95, -1.95), 3.9, 0.06)
        near("away in x", height(-1.9, -1.9), 0.1, 0.06)
        near("away in z", height(1.9, 1.9), 0.1, 0.06)
        near("far", height(-1.5, 1.5), 0.5, 0.06)
        corner:Destroy()
        local ball = part { Anchored = true, Shape = Enum.PartType.Ball, Position = Vector3.new(0, 2, 0) }
        near("top", height(0, 0), 4)
        near("side", height(1.2, 1.6), 2, 0.05)
        near("corner is not there", height(1.9, 1.9), 0)
        ball:Destroy()
        local can = part { Anchored = true, Shape = Enum.PartType.Cylinder, Position = Vector3.new(0, 2, 0) }
        near("along", height(1.9, 0), 4)
        near("across", height(0, 1.9), 2 + math.sqrt(4 - 1.9 ^ 2), 0.05)
        can:Destroy()
        local truss = part({ Anchored = true, Size = Vector3.new(2, 12, 2), Position = Vector3.new(0, 6, 0) }, "TrussPart")
        near("truss", height(0.9, 0.9), 12)
        print("done")
        "#,
        0,
    );
}

#[test]
fn shapes_are_sent_until_they_meet_something() {
    passes(
        r#"
        local a = part { Name = "A", Anchored = true, Position = Vector3.new(0, 2, 0) }
        local down = Vector3.new(0, -50, 0)
        -- Two studs beside the part, where a ray would miss it.
        local at = CFrame.new(3, 20, 0)
        check("ray", workspace:Raycast(at.Position, down).Instance.Name, "Floor")
        local hit = workspace:Blockcast(at, Vector3.new(4, 2, 4), down)
        check("block", hit.Instance, a)
        near("block's way", hit.Distance, 15)
        near("block's normal", hit.Normal, Vector3.yAxis)
        near("block's point", hit.Position.Y, 4)
        hit = workspace:Spherecast(at.Position, 2, down)
        check("ball", hit.Instance, a)
        -- Its middle is a stud from the edge across, so the square root of 3 above it.
        near("ball's way", hit.Distance, 20 - 4 - math.sqrt(3), 0.02)
        near("ball's point", hit.Position, Vector3.new(2, 4, 0), 0.02)
        local probe = part { Name = "Probe", Size = Vector3.new(4, 2, 4), CFrame = at, Anchored = true }
        hit = workspace:Shapecast(probe, down)
        check("part", hit.Instance, a)
        near("part's way", hit.Distance, 15)

        local params = RaycastParams.new()
        params.FilterDescendantsInstances = { a, probe }
        check("filtered", workspace:Blockcast(at, Vector3.new(4, 2, 4), down, params).Instance.Name, "Floor")

        -- One that starts in a part does not find it.
        params.FilterDescendantsInstances = { probe }
        hit = workspace:Blockcast(CFrame.new(0, 4, 0), Vector3.new(1, 1, 1), down, params)
        check("starts inside", hit.Instance.Name, "Floor")

        check("size", pcall(workspace.Blockcast, workspace, at, Vector3.new(600, 1, 1), down), false)
        check("radius", pcall(workspace.Spherecast, workspace, at.Position, 257, down), false)
        check("way", pcall(workspace.Blockcast, workspace, at, Vector3.one, Vector3.new(0, -1025, 0)), false)
        print("done")
        "#,
        0,
    );
}

#[test]
fn overlaps_find_the_parts_in_a_place() {
    passes(
        r#"
        workspace.Floor:Destroy()
        local a = part { Name = "A", Anchored = true, Position = Vector3.new(0, 2, 0) }
        local b = part { Name = "B", Anchored = true, Position = Vector3.new(10, 2, 0) }
        local ball = part { Name = "Ball", Anchored = true, Shape = Enum.PartType.Ball, Position = Vector3.new(0, 2, 10) }
        check("box", workspace:GetPartBoundsInBox(CFrame.new(5, 2, 0), Vector3.new(8, 1, 1)), { a, b })
        check("nothing", workspace:GetPartBoundsInBox(CFrame.new(5, 2, 0), Vector3.new(1, 1, 1)), {})
        check("radius", workspace:GetPartBoundsInRadius(Vector3.new(0, 2, 0), 5), { a })
        check("wide", workspace:GetPartBoundsInRadius(Vector3.new(0, 2, 0), 8.5), { a, b, ball })

        -- Bounds are a part's box: the corner of a ball's counts, and not for GetPartsInPart.
        local corner = CFrame.new(1.8, 3.8, 11.8)
        check("bounds", workspace:GetPartBoundsInBox(corner, Vector3.new(0.2, 0.2, 0.2)), { ball })
        local probe = part { Name = "Probe", Size = Vector3.new(0.2, 0.2, 0.2), CFrame = corner, Anchored = true }
        check("solid", workspace:GetPartsInPart(probe), {})
        probe.CFrame = CFrame.new(0, 2, 10)
        check("in the ball", workspace:GetPartsInPart(probe), { ball })
        check("back", workspace:GetPartsInPart(ball), { probe })

        local params = OverlapParams.new()
        check("type", typeof(params), "OverlapParams")
        params.MaxParts = 1
        check("most", #workspace:GetPartBoundsInRadius(Vector3.new(0, 2, 0), 50, params), 1)
        params.MaxParts = 0
        params.FilterDescendantsInstances = { a }
        params:AddToFilter(probe)
        check("filter", workspace:GetPartBoundsInRadius(Vector3.new(0, 2, 0), 50, params), { b, ball })
        b.CanCollide = false
        params.RespectCanCollide = true
        check("solid only", workspace:GetPartBoundsInRadius(Vector3.new(0, 2, 0), 50, params), { ball })

        check("near", workspace:ArePartsTouchingOthers({ a }), false)
        local beside = part { Name = "Beside", Anchored = true, Position = Vector3.new(0, 5.9, 0) }
        check("others", workspace:ArePartsTouchingOthers({ a }), true)
        check("told apart", workspace:ArePartsTouchingOthers({ a, beside }), false)

        workspace:BulkMoveTo({ a, b }, { CFrame.new(0, 50, 0), CFrame.new(10, 50, 0) })
        check("moved in bulk", { a.Position.Y, b.Position.Y }, { 50, 50 })
        check("and found there", workspace:GetPartBoundsInRadius(Vector3.new(0, 50, 0), 1), { a })
        print("done")
        "#,
        0,
    );
}

#[test]
fn the_older_queries_still_answer() {
    passes(
        r#"
        local a = part { Name = "A", Anchored = true, Position = Vector3.new(0, 2, 0) }
        local region = Region3.new(Vector3.new(-1, 1, -1), Vector3.new(1, 3, 1))
        check("region", workspace:FindPartsInRegion3(region), { a })
        check("past", workspace:FindPartsInRegion3(region, a), {})
        check("past a list", workspace:FindPartsInRegion3WithIgnoreList(region, { a }), {})
        check("among a list", workspace:FindPartsInRegion3WithWhiteList(region, { a }), { a })
        check("empty", workspace:IsRegion3Empty(region), false)
        check("empty past it", workspace:IsRegion3Empty(region, a), true)
        check("empty past a list", workspace:IsRegion3EmptyWithIgnoreList(region, { a }), true)
        print("done")
        "#,
        0,
    );
}

#[test]
fn a_world_model_is_a_world_of_its_own() {
    passes(
        r#"
        local stage = Instance.new("WorldModel")
        stage.Parent = workspace
        local inner = part { Name = "Inner", Anchored = true, Position = Vector3.new(0, 10, 0), Parent = stage }
        local outer = part { Name = "Outer", Anchored = true, Position = Vector3.new(0, 4, 0) }
        local from, down = Vector3.new(0, 30, 0), Vector3.new(0, -100, 0)
        check("the place's", workspace:Raycast(from, down).Instance, outer)
        check("the model's", stage:Raycast(from, down).Instance, inner)
        check("its overlaps", stage:GetPartBoundsInRadius(Vector3.new(0, 8, 0), 20), { inner })
        inner.Parent = workspace
        check("moved out", { workspace:Raycast(from, down).Instance, stage:Raycast(from, down) }, { inner })
        -- What is in one is held where it is put.
        local loose = part { Position = Vector3.new(50, 30, 0), Parent = stage }
        task.wait(0.5)
        near("does not fall", loose.Position.Y, 30)
        print("done")
        "#,
        40,
    );
}
