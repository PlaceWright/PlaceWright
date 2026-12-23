//! Pivots, and moving, measuring and scaling a model as one.
#![allow(clippy::unwrap_used)]

mod support;

use support::World;

/// Two parts four studs apart in a model, and a way to print a place.
const MODEL: &str = r#"
    local function at(v) return string.format("%.2f %.2f %.2f", v.X, v.Y, v.Z) end
    local model = Instance.new("Model")
    local function part(name, position)
        local made = Instance.new("Part")
        made.Name, made.Anchored = name, true
        made.Size, made.Position = Vector3.new(2, 2, 2), position
        made.Parent = model
        return made
    end
    local a, b = part("A", Vector3.new(0, 5, 0)), part("B", Vector3.new(4, 5, 0))
    model.Parent = workspace
"#;

fn printed(world: &World, source: &str) -> Vec<String> {
    world.printed(&format!("{MODEL}{source}"))
}

#[test]
fn a_model_turns_and_moves_about_its_pivot() {
    let world = World::real();
    let lines = printed(
        &world,
        r#"
        print(at(model:GetPivot().Position), at(model.WorldPivot.Position))
        model:PivotTo(CFrame.new(10, 5, 0) * CFrame.Angles(0, math.rad(90), 0))
        print(at(a.Position), at(b.Position), at(model:GetPivot().Position))
        -- Its own pivot stays when a part goes.
        b.Position += Vector3.new(0, 10, 0)
        print(at(model:GetPivot().Position))
        model.PrimaryPart = a
        a.PivotOffset = CFrame.new(0, -1, 0)
        print(at(model:GetPivot().Position), at(a:GetPivot().Position))
        a:PivotTo(CFrame.new(0, 0, 0))
        print(at(a.Position))
        model:TranslateBy(Vector3.new(1, 2, 3))
        print(at(a.Position))
        model:SetPrimaryPartCFrame(CFrame.new(7, 7, 7))
        print(at(a.Position), at(model:GetPrimaryPartCFrame().Position))
        "#,
    );
    let expected = [
        "2.00 5.00 0.00 2.00 5.00 0.00",
        "10.00 5.00 2.00 10.00 5.00 -2.00 10.00 5.00 0.00",
        "10.00 5.00 0.00",
        "10.00 4.00 2.00 10.00 4.00 2.00",
        "0.00 1.00 0.00",
        "1.00 3.00 3.00",
        "7.00 7.00 7.00 7.00 7.00 7.00",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn moving_a_model_tells_of_its_parts_frames_alone() {
    let world = World::real();
    printed(
        &world,
        r#"
        a.Changed:Connect(function(name) print(name) end)
        a:GetPropertyChangedSignal("CFrame"):Connect(function() print("frame") end)
        a:GetPropertyChangedSignal("Position"):Connect(function() print("never") end)
        model:PivotTo(CFrame.new(0, 50, 0))
        "#,
    );
    assert_eq!(world.lines(), ["CFrame", "frame"]);
}

#[test]
fn many_moves_do_not_let_the_parts_drift() {
    let world = World::real();
    let lines = printed(
        &world,
        r#"
        local before = a.CFrame:ToObjectSpace(b.CFrame).Position
        for i = 1, 5000 do
            model:PivotTo(CFrame.new(i * 0.37, i * 0.11, 900) * CFrame.Angles(i, i * 2, i * 3))
        end
        local after = a.CFrame:ToObjectSpace(b.CFrame).Position
        print((before - after).Magnitude < 1e-3)
        "#,
    );
    assert_eq!(lines, ["true"]);
}

#[test]
fn a_box_holds_every_part() {
    let world = World::real();
    let lines = printed(
        &world,
        r#"
        local middle, size = model:GetBoundingBox()
        print(at(middle.Position), at(size), at(model:GetExtentsSize()))
        model:PivotTo(CFrame.new(0, 0, 0) * CFrame.Angles(0, math.rad(45), 0))
        print(at(model:GetExtentsSize()), at(model:GetModelSize()))
        local empty = Instance.new("Model")
        local where, none = empty:GetBoundingBox()
        print(at(where.Position), at(none))
        print(pcall(empty.GetPrimaryPartCFrame, empty))
        "#,
    );
    assert_eq!(lines[0], "2.00 5.00 0.00 6.00 2.00 2.00 6.00 2.00 2.00");
    assert_eq!(lines[1], "6.00 2.00 2.00 6.00 2.00 2.00");
    assert_eq!(lines[2], "0.00 0.00 0.00 0.00 0.00 0.00");
    assert!(lines[3].starts_with("false "), "{}", lines[3]);
}

#[test]
fn a_model_moved_into_something_rises_above_it() {
    let world = World::real();
    {
        let mut model = world.model.borrow_mut();
        let workspace = model.service("Workspace");
        let terrain = model.create_unchecked("Terrain").unwrap();
        model.set_parent(terrain, workspace).unwrap();
    }
    let lines = printed(
        &world,
        r#"
        model.PrimaryPart = a
        local wall = Instance.new("Part")
        wall.Anchored, wall.Size, wall.Position = true, Vector3.new(4, 10, 4), Vector3.new(54, 5, 0)
        wall.Parent = workspace
        model:MoveTo(Vector3.new(50, 1, 0))
        print(at(a.Position), at(b.Position))
        wall.CanCollide = false
        model:MoveTo(Vector3.new(50, 1, 0))
        print(at(a.Position))
        workspace.Terrain:FillBlock(CFrame.new(0, 0, 0), Vector3.new(32, 8, 32), Enum.Material.Grass)
        model:MoveTo(Vector3.new(0, 1, 0))
        print(a.Position.Y > 4, a.Position.Y < 8)
        "#,
    );
    let expected = [
        "50.00 11.00 0.00 54.00 11.00 0.00",
        "50.00 1.00 0.00",
        "true true",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn a_scaled_model_goes_back_to_exactly_what_it_was() {
    let world = World::real();
    let lines = printed(
        &world,
        r#"
        model.PrimaryPart = a
        local light = Instance.new("PointLight", b)
        light.Range = 7
        local spot = Instance.new("Attachment", b)
        spot.Position = Vector3.new(0, 0.3, 0)
        local fire = Instance.new("ParticleEmitter", b)
        local inner = Instance.new("Model", model)
        local size, place = b.Size, b.CFrame
        print(model:GetScale())
        model:ScaleTo(3)
        print(model:GetScale(), inner:GetScale(), at(a.Position), at(b.Position), at(b.Size))
        print(light.Range, at(spot.Position), fire.Size.Keypoints[1].Value, fire.Speed)
        model:ScaleTo(0.7)
        model:ScaleTo(1)
        print(b.Size == size, b.CFrame == place, light.Range, spot.Position == Vector3.new(0, 0.3, 0))
        inner:ScaleTo(2)
        model:ScaleTo(2)
        print(inner:GetScale(), pcall(model.ScaleTo, model, 0))
        "#,
    );
    let expected = [
        "1",
        "3 3 0.00 5.00 0.00 12.00 5.00 0.00 6.00 6.00 6.00",
        "21 0.00 0.90 0.00 3 15 15",
        "true true 7 true",
        "4 false Model:ScaleTo() needs a scale factor greater than zero",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn joints_are_broken_and_made_by_their_surfaces() {
    let world = World::real();
    let lines = printed(
        &world,
        r#"
        b.Position = Vector3.new(2, 5, 0)
        local weld = Instance.new("WeldConstraint", workspace)
        weld.Part0, weld.Part1 = a, b
        local own = Instance.new("Weld", a)
        own.Part0, own.Part1 = a, b
        model:BreakJoints()
        print(weld.Parent, own.Parent)
        model:MakeJoints()
        print(#a:GetChildren())
        a.RightSurface = Enum.SurfaceType.Weld
        model:MakeJoints()
        model:MakeJoints()
        local made = a:GetChildren()
        print(#made, made[1].ClassName, made[1].Part0 == a, made[1].Part1 == b)
        print(at((a.CFrame * made[1].C0 * made[1].C1:Inverse()).Position))
        "#,
    );
    assert_eq!(
        lines,
        ["nil nil", "0", "1 Weld true true", "2.00 5.00 0.00"]
    );
}

#[test]
fn a_primary_part_outside_its_model_is_forgotten_at_the_next_step() {
    let world = World::real();
    printed(
        &world,
        r#"
        shared.model = model
        local stray = Instance.new("Part", workspace)
        model.PrimaryPart = stray
        print(model.PrimaryPart == stray)
        "#,
    );
    world.steps(1);
    world.run("print(shared.model.PrimaryPart)");
    assert_eq!(world.lines(), ["true", "nil"]);
}
