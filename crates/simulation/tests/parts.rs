//! What a part says of itself as a thing that moves, and what may be done to it.

mod support;

use support::passes;

#[test]
fn a_part_knows_its_mass_and_what_it_is_made_of() {
    passes(
        r#"
        local block = part { Anchored = true, Size = Vector3.new(2, 3, 4), Position = Vector3.new(0, 50, 0) }
        near("mass", block:GetMass(), 24 * 0.7, 0.01)
        near("property", block.Mass, 24 * 0.7, 0.01)
        check("held", block.AssemblyMass, math.huge)
        near("density", block.SpecificGravity, 0.7)
        check("by its material", block.CurrentPhysicalProperties, PhysicalProperties.new(Enum.Material.Plastic))
        local own = PhysicalProperties.new(2, 0.1, 0.2, 3, 4, 0.5)
        block.CustomPhysicalProperties = own
        check("its own", block.CurrentPhysicalProperties, own)
        near("its own density", block:GetMass(), 48, 0.01)
        block.CustomPhysicalProperties = nil
        near("its material's again", block:GetMass(), 24 * 0.7, 0.01)
        local ball = part { Shape = Enum.PartType.Ball, Position = Vector3.new(0, 20, 0) }
        near("ball", ball:GetMass(), 4 / 3 * math.pi * 8 * 0.7, 0.05)
        local wedge = part({ Anchored = true, Position = Vector3.new(0, 80, 0) }, "WedgePart")
        near("wedge", wedge:GetMass(), 32 * 0.7, 0.05)
        near("off its middle", wedge.CenterOfMass, Vector3.new(0, -2 / 3, 2 / 3), 0.02)
        local away = Instance.new("Part")
        away.Size = Vector3.new(1, 1, 1)
        near("outside the world", away:GetMass(), 0.7, 0.01)
        print("done")
        "#,
        0,
    );
}

#[test]
fn an_assembly_is_what_is_rigidly_joined() {
    passes(
        r#"
        local big = part { Name = "Big", Position = Vector3.new(0, 50, 0), Size = Vector3.new(4, 4, 4) }
        local small = part { Name = "Small", Position = Vector3.new(4, 50, 0), Size = Vector3.new(4, 2, 4) }
        local far = part { Name = "Far", Position = Vector3.new(8, 50, 0), Size = Vector3.new(4, 1, 4) }
        local function weld(a, b)
            local made = Instance.new("WeldConstraint")
            made.Part0, made.Part1 = a, b
            made.Parent = a
            return made
        end
        local first, second = weld(big, small), weld(small, far)
        check("root", { small.AssemblyRootPart, far:GetRootPart() }, { big, big })
        near("mass", far.AssemblyMass, (64 + 32 + 16) * 0.7, 0.02)
        near("centre", big.AssemblyCenterOfMass, Vector3.new((32 * 4 + 16 * 8) / 112, 50, 0), 0.01)
        check("straight", big:GetConnectedParts(), { small })
        check("through", big:GetConnectedParts(true), { small, far })
        check("joints", small:GetJoints(), { first, second })
        check("loose", big:IsGrounded(), false)

        far.RootPriority = 5
        check("by priority", big.AssemblyRootPart, far)
        far.RootPriority = 0
        small.Massless = true
        near("massless", big.AssemblyMass, (64 + 16) * 0.7, 0.02)
        far.Anchored = true
        check("anchored", { big.AssemblyRootPart, big:IsGrounded(), big.AssemblyMass }, { far, true, math.huge })
        near("held where it is anchored", big.AssemblyCenterOfMass, far.Position)
        far.Anchored = false

        -- By its CFrame a part takes the others along, by its Position it goes alone.
        big.CFrame = CFrame.new(0, 60, 0)
        near("along", small.Position, Vector3.new(4, 60, 0))
        small.Position = Vector3.new(6, 60, 0)
        near("alone", big.Position, Vector3.new(0, 60, 0))
        task.wait()
        near("held there", small.Position - big.Position, Vector3.new(6, 0, 0), 0.01)

        big.AssemblyLinearVelocity = Vector3.new(3, 0, 0)
        near("one velocity", far.AssemblyLinearVelocity, Vector3.new(3, 0, 0))
        near("the older name", far.Velocity, Vector3.new(3, 0, 0))
        first:Destroy()
        check("parted", small.AssemblyRootPart ~= big, true)
        print("done")
        "#,
        3,
    );
}

#[test]
fn a_push_moves_a_whole_assembly_by_its_mass() {
    passes(
        r#"
        workspace.Gravity = 0
        local block = part { Position = Vector3.new(0, 50, 0) }
        local mass = block.AssemblyMass
        block:ApplyImpulse(Vector3.new(0, 0, 10 * mass))
        near("at once", block.AssemblyLinearVelocity, Vector3.new(0, 0, 10), 1e-3)
        task.wait(0.5)
        near("moved", block.Position.Z, 5, 0.4)
        block.AssemblyLinearVelocity = Vector3.zero
        -- A cube turns by a sixth of its mass times its side squared.
        block:ApplyAngularImpulse(Vector3.new(0, mass * 16 / 6 * 2, 0))
        near("turns", block.AssemblyAngularVelocity, Vector3.new(0, 2, 0), 1e-3)
        near("a point of it", block:GetVelocityAtPosition(block.Position + Vector3.new(2, 0, 0)), Vector3.new(0, 0, -4), 1e-2)
        block.AssemblyAngularVelocity = Vector3.zero
        block:ApplyImpulseAtPosition(Vector3.new(0, mass, 0), block.Position + Vector3.new(2, 0, 0))
        near("lifts", block.AssemblyLinearVelocity.Y, 1, 1e-3)
        near("and turns", block.AssemblyAngularVelocity.Z, 2 * 6 / 16, 0.01)
        block.AssemblyAngularVelocity = Vector3.zero
        near("torque", block:AngularAccelerationToTorque(Vector3.new(0, 3, 0)), Vector3.new(0, mass * 8, 0), 0.5)
        near("back", block:TorqueToAngularAcceleration(Vector3.new(0, mass * 8, 0)), Vector3.new(0, 3, 0), 0.01)

        local held = part { Anchored = true, Position = Vector3.new(30, 50, 0) }
        held:ApplyImpulse(Vector3.new(0, 1e6, 0))
        task.wait()
        near("held", held.Position.Y, 50)
        held.Anchored = false
        held:ApplyImpulse(Vector3.new(0, 10 * mass, 0))
        task.wait(0.5)
        check("let go", held.Position.Y > 53, true)
        print("done")
        "#,
        80,
    );
}

#[test]
fn the_surface_of_an_anchored_part_with_a_velocity_carries_what_is_on_it() {
    passes(
        r#"
        local belt = part { Anchored = true, Size = Vector3.new(200, 1, 20), Position = Vector3.new(0, 0.5, 0) }
        belt.AssemblyLinearVelocity = Vector3.new(10, 0, 0)
        local crate = part { Position = Vector3.new(0, 3, 0) }
        task.wait(2)
        near("carried", crate.AssemblyLinearVelocity, Vector3.new(10, 0, 0), 0.3)
        near("the belt stays", belt.Position.X, 0)
        belt.AssemblyLinearVelocity = Vector3.zero
        task.wait(1)
        near("stops", crate.AssemblyLinearVelocity.X, 0, 0.1)
        print("done")
        "#,
        200,
    );
}

#[test]
fn what_falls_out_of_the_world_is_destroyed_unless_that_is_off() {
    passes(
        r#"
        workspace.FallenPartsDestroyHeight = -50
        local model = Instance.new("Model")
        model.Parent = workspace
        local block = part { Position = Vector3.new(3000, -40, 0), Parent = model }
        local held = part { Anchored = true, Position = Vector3.new(3020, -400, 0) }
        task.wait(1)
        check("gone, and what held it", { block.Parent, model.Parent }, {})
        check("an anchored one stays", held.Parent, workspace)
        workspace.FallHeightEnabled = false
        local kept = part { Position = Vector3.new(3000, -40, 0) }
        task.wait(1)
        check("kept", { kept.Parent == workspace, kept.Position.Y < -60 }, { true, true })
        print("done")
        "#,
        140,
    );
}

#[test]
fn joints_are_made_and_broken_by_the_older_calls() {
    passes(
        r#"
        local base = part { Name = "Base", Anchored = true, Position = Vector3.new(0, 20, 0), TopSurface = Enum.SurfaceType.Weld }
        local top = part { Name = "Top", Position = Vector3.new(0, 24, 0) }
        top:MakeJoints()
        local joints = top:GetJoints()
        check("one", #joints, 1)
        check("kind", joints[1]:IsA("JointInstance"), true)
        check("works", joints[1].Active, true)
        task.wait(0.3)
        near("held", top.Position.Y, 24, 0.01)
        base:BreakJoints()
        check("none", #top:GetJoints(), 0)
        task.wait(0.3)
        near("rests", top.Position.Y, 24, 0.05)
        top.Position = Vector3.new(8, 24, 0)
        task.wait(0.3)
        check("falls", top.Position.Y < 20, true)
        local model = Instance.new("Model", workspace)
        local one = part { Name = "One", Anchored = true, Position = Vector3.new(0, 40, 0), Size = Vector3.new(2, 2, 2) }
        local two = part { Name = "Two", Anchored = true, Position = Vector3.new(2, 40, 0), Size = Vector3.new(2, 2, 2) }
        one.Parent, two.Parent = model, model
        model:MakeJoints()
        check("smooth", #one:GetJoints(), 0)
        one.RightSurface = Enum.SurfaceType.Weld
        two.LeftSurface = Enum.SurfaceType.SmoothNoOutlines
        model:MakeJoints()
        check("unjoinable", #one:GetJoints(), 0)
        two.LeftSurface = Enum.SurfaceType.Smooth
        model:MakeJoints()
        model:MakeJoints()
        local made = one:GetJoints()
        check("once", #made, 1)
        local weld = made[1]
        check("class", weld.ClassName, "Weld")
        near("apart", (weld.C0 * weld.C1:Inverse()).Position.X, if weld.Part0 == one then 2 else -2, 0.001)
        model:BreakJoints()
        check("gone", weld.Parent, nil)
        print("done")
        "#,
        80,
    );
}

#[test]
fn a_part_is_resized_and_its_nearest_point_found() {
    passes(
        r#"
        local block = part { Anchored = true, Position = Vector3.new(0, 20, 0) }
        check("grows", block:Resize(Enum.NormalId.Top, 2), true)
        check("one way", { block.Size.Y, block.Position.Y }, { 6, 21 })
        check("not to nothing", block:Resize(Enum.NormalId.Right, -4), false)
        near("nearest", block:GetClosestPointOnSurface(Vector3.new(10, 21, 0)), Vector3.new(2, 21, 0), 1e-3)
        print("done")
        "#,
        0,
    );
}

#[test]
fn older_names_of_properties_are_the_newer_ones() {
    passes(
        r#"
        local block = part { Anchored = true, brickColor = BrickColor.new("Bright red"), formFactor = "Custom" }
        check("colour", { block.BrickColor, block.brickColor }, { BrickColor.new("Bright red"), BrickColor.new("Bright red") })
        local mover = Instance.new("BodyVelocity")
        mover.velocity, mover.maxForce = Vector3.new(1, 2, 3), Vector3.one
        check("mover", { mover.Velocity, mover.MaxForce }, { Vector3.new(1, 2, 3), Vector3.one })
        local gyro = Instance.new("BodyGyro")
        gyro.cframe = CFrame.new(1, 2, 3)
        check("gyro", gyro.CFrame, CFrame.new(1, 2, 3))
        local weld = Instance.new("Weld")
        weld.part1 = block
        check("joint", weld.Part1, block)
        print("done")
        "#,
        0,
    );
}

/// The numbers are Studio's.
#[test]
fn the_older_velocities_are_of_a_place_and_not_of_the_whole() {
    passes(
        r#"
        local big = part { Position = Vector3.new(0, 90, 0), Size = Vector3.one * 4 }
        local small = part { Position = Vector3.new(10, 90, 0), Size = Vector3.one }
        local weld = Instance.new("WeldConstraint")
        weld.Part0, weld.Part1 = big, small
        weld.Parent = big
        big.AssemblyAngularVelocity = Vector3.new(0, 2, 0)
        near("at the part", small.Velocity, Vector3.new(0, 0, -19.6923), 1e-3)
        near("of the whole", small.AssemblyLinearVelocity, Vector3.zero, 1e-3)
        small.Velocity = Vector3.new(0, 0, 5)
        near("the root's", big.Velocity, Vector3.new(0, 0, 5), 1e-3)
        near("where it is set", small.Velocity, Vector3.new(0, 0, -15), 1e-3)
        near("the middle's", big.AssemblyLinearVelocity, Vector3.new(0, 0, 4.6923), 1e-3)
        near("as it turned", big.RotVelocity, Vector3.new(0, 2, 0), 1e-3)
        small.Velocity = Vector3.new(0, 0, 0)
        small.RotVelocity = Vector3.new(0, 3, 0)
        near("round the root", big.Velocity, Vector3.zero, 1e-3)
        near("so the middle moves", big.AssemblyLinearVelocity, Vector3.new(0, 0, -0.46154), 1e-3)
        near("turned", big.AssemblyAngularVelocity, Vector3.new(0, 3, 0), 1e-3)
        local away = Instance.new("Part")
        away.Velocity = Vector3.new(1, 2, 3)
        near("outside the world", away.AssemblyLinearVelocity, Vector3.new(1, 2, 3))
        print("done")
        "#,
        0,
    );
}
