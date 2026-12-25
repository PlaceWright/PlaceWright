//! Properties, values and enums as scripts see them.

mod support;

use placewright_core::Value;
use support::World;

#[test]
fn reads_and_sets_a_property() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        print(part.Transparency, part.Anchored, part.ClassName, part.Parent == workspace)
        part.Transparency = 0.5
        part.Anchored = true
        part.Name = "Renamed"
        print(part.Transparency, part.Anchored, part.Name, workspace.Renamed == part)
        print(workspace.Gravity, part.Mass)
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        ["0 false Part true", "0.5 true Renamed true", "196.2 5.6"]
    );
    let model = w.model.borrow();
    assert_eq!(model.get(part, "Transparency"), Ok(Value::Number(0.5)));
    assert_eq!(&*model.name(part).unwrap(), "Renamed");
}

#[test]
fn an_unknown_member_is_an_error_with_the_full_name() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        print(pcall(function()
            return part.Nope
        end))
        print(pcall(function()
            part.Nope = 1
        end))
        print(pcall(function() return part.InternalId end))
        print(pcall(function() return game.Missing end))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "false test:4: Nope is not a valid member of Part \"Workspace.Part\"",
            "false test:7: Nope is not a valid member of Part \"Workspace.Part\"",
            "false test:9: InternalId is not a valid member of Part \"Workspace.Part\"",
            "false test:10: Missing is not a valid member of DataModel \"Game\"",
        ]
    );
}

#[test]
fn a_bad_set_is_an_error_and_changes_nothing() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        print(select(2, pcall(function() part.Mass = 1 end)))
        print(select(2, pcall(function() part.Transparency = Vector3.zero end)))
        print(select(2, pcall(function() part.Transparency = {} end)))
        print(select(2, pcall(function() part.Size = 3 end)))
        print(select(2, pcall(function() part.ClassName = "Folder" end)))
        print(select(2, pcall(function() part.Parent = part end)))
        print(select(2, pcall(function() part.Material = "Nope" end)))
        print(select(2, pcall(function() part.Material = 99999 end)))
        print(select(2, pcall(function() part.Name = {} end)))
        print(select(2, pcall(function() part.Name = nil end)))
        print(select(2, pcall(function() part.Parent = "x" end)))
        local folder = Instance.new("Folder", part)
        print(select(2, pcall(function() part.Parent = folder end)))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "test:3: Unable to assign property Mass. Property is read only",
            "test:4: Unable to assign property Transparency. number expected, got Vector3",
            "test:5: Unable to assign property Transparency. number expected, got table",
            "test:6: Unable to assign property Size. Vector3 expected, got number",
            "test:7: Unable to assign property ClassName. Property is read only",
            "test:8: Attempt to set Workspace.Part as its own parent",
            "test:9: Unable to assign property Material. Invalid value \"Nope\" for enum Material",
            "test:10: Unable to assign property Material. Invalid value 99999 for enum Material",
            "test:11: Unable to assign property Name. string expected, got table",
            "test:12: Unable to assign property Name. string expected, got nil",
            "test:13: invalid argument #3 (Instance expected, got string)",
            "test:15: Attempt to set parent of Part to Workspace.Part.Folder would result in circular reference",
        ]
    );
    assert_eq!(
        w.model.borrow().get(part, "Transparency"),
        Ok(Value::Number(0.0))
    );
}

#[test]
fn value_types_have_fields_arithmetic_and_equality() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local a, b = Vector3.new(1, 2, 3), Vector3.new(4, 6, 3)
        print(a + b, b - a, a * 2, 2 * a, a / 2, -a, a * b)
        print(a.X, a.Y, a.Z, Vector3.new(3, 4, 0).Magnitude, Vector3.new(0, 5, 0).Unit)
        print(a == Vector3.new(1, 2, 3), a == b, a ~= b, Vector3.zero, Vector3.one)
        print(typeof(a), type(a), typeof(1), typeof("s"), typeof(nil), typeof({}))
        local v2 = Vector2.new(3, 4)
        print(v2, v2.X, v2.Y, v2.Magnitude, v2 + v2, v2 == Vector2.new(3, 4), typeof(v2))
        local c = Color3.new(1, 0.5, 0)
        print(c, c.R, c.G, c.B, c == Color3.fromRGB(255, 127.5, 0), typeof(c))
        local cf = CFrame.new(1, 2, 3)
        print(cf.Position, cf.X, cf.Y, cf.Z, cf == CFrame.new(Vector3.new(1, 2, 3)), typeof(cf))
        print(CFrame.new())
        local u = UDim.new(0.5, 10)
        print(u, u.Scale, u.Offset, u == UDim.new(0.5, 10), typeof(u))
        local u2 = UDim2.new(1, 2, 3, 4)
        print(u2, u2.X, u2.Y.Offset, u2 == UDim2.new(1, 2, 3, 4), typeof(u2))
        print(pcall(function() return a + 1 end))
        print(pcall(function() return a.W end))
        print(pcall(function() return c + c end))

        local part = workspace.Part
        print(part.Size, part.Color, typeof(part.Size))
        part.Size = part.Size * 2
        part.Color = Color3.fromRGB(255, 0, 0)
        print(part.Size, part.Color, part.Size == Vector3.new(8, 2, 4))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "5, 8, 6 3, 4, 0 2, 4, 6 2, 4, 6 0.5, 1, 1.5 -1, -2, -3 4, 12, 9",
            "1 2 3 5 0, 1, 0",
            "true false true 0, 0, 0 1, 1, 1",
            "Vector3 vector number string nil table",
            "3, 4 3 4 5 6, 8 true Vector2",
            "1, 0.5, 0 1 0.5 0 true Color3",
            "1, 2, 3 1 2 3 true CFrame",
            "0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1",
            "0.5, 10 0.5 10 true UDim",
            "{1, 2}, {3, 4} 1, 2 4 true UDim2",
            "false test:18: attempt to perform arithmetic (add) on Vector3 and number",
            "false test:19: W is not a valid member of Vector3",
            "false test:20: attempt to perform arithmetic (add) on Color3 and Color3",
            "4, 1, 2 0.5, 0.5, 0.5 Vector3",
            "8, 2, 4 1, 0, 0 true",
        ]
    );
    assert_eq!(
        w.model.borrow().get(part, "Size"),
        Ok(Value::Vector3([8.0, 2.0, 4.0]))
    );
}

#[test]
fn enums_come_from_the_class_data() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local plastic = Enum.Material.Plastic
        print(plastic, plastic.Name, plastic.Value, typeof(plastic), typeof(Enum.Material), typeof(Enum))
        print(plastic == Enum.Material.Plastic, plastic == Enum.Material.Wood, Enum.Material == Enum.Material)
        print(plastic.EnumType == Enum.Material, tostring(Enum.Material))
        local part = workspace.Part
        print(part.Material == plastic)
        part.Material = Enum.Material.Wood
        print(part.Material, part.Material.Name, part.Material.Value)
        part.Material = "Neon"
        print(part.Material)
        part.Material = 256
        print(part.Material)
        print(pcall(function() return Enum.Material.Stone end))
        print(pcall(function() return Enum.Nope end))
        print(pcall(function() part.Material = Enum.PartType.Ball end))
        print(workspace.SignalBehavior)
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "Enum.Material.Plastic Plastic 256 EnumItem Enum Enums",
            "true false true",
            "true Material",
            "true",
            "Enum.Material.Wood Wood 512",
            "Enum.Material.Neon",
            "Enum.Material.Plastic",
            "false test:14: Stone is not a valid member of \"Enum.Material\"",
            "false test:15: Nope is not a valid member of \"Enum\"",
            "false test:16: Unable to assign property Material. EnumItem expected, got EnumItem",
            "Enum.SignalBehavior.Deferred",
        ]
    );
    assert_eq!(
        w.model.borrow().get(part, "Material"),
        Ok(Value::enum_item("Material", 256))
    );
}

#[test]
fn a_set_converts_the_value_as_the_property_needs() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        part.Transparency = "0.25"
        print(part.Transparency)
        for _, value in { 5, 0, "x", {} } do
            part.Anchored = false
            part.Anchored = value
            print(part.Anchored)
        end
        part.Anchored = nil
        print(part.Anchored)
        for _, value in { 0.1 + 0.2, 1 / 3, 5, 1e20, 1e21 } do
            part.Name = value
            print(part.Name)
        end
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "0.25",
            "true",
            "true",
            "true",
            "true",
            "false",
            "0.30000000000000004",
            "0.3333333333333333",
            "5",
            "100000000000000000000",
            "1e+21",
        ]
    );
    assert_eq!(&*w.model.borrow().name(part).unwrap(), "1e+21");
}

#[test]
fn a_value_that_is_not_a_number_sets_zero_and_writes_an_error() {
    let w = World::new();
    let part = w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        part.Transparency = 0.5
        part.Transparency = "x"
        print("after a string", part.Transparency)
        part.Transparency = 0.5
        part.Transparency = true
        print("after a boolean", part.Transparency)
        part.Transparency = 0.5
        part.Transparency = nil
        print("after nil", part.Transparency)
        "#,
    );
    assert_eq!(
        w.lines(),
        [
            "value of type string cannot be converted to a number",
            "after a string 0",
            "value of type boolean cannot be converted to a number",
            "after a boolean 0",
            "value of type nil cannot be converted to a number",
            "after nil 0",
        ]
    );
    assert_eq!(w.errors().len(), 3);
    assert_eq!(
        w.model.borrow().get(part, "Transparency"),
        Ok(Value::Number(0.0))
    );
}

#[test]
fn values_and_signals_have_the_observed_text() {
    let w = World::new();
    w.add("Part", "Part", w.service("Workspace"));
    w.run(
        r#"
        local part = workspace.Part
        print(tostring(part), tostring(part.Changed), typeof(part.Changed))
        print(typeof(part.Changed:Connect(function() end)))
        print(tostring(Vector3.new(1, 2.5, 3)))
        print(tostring(Color3.new(1, 0.5, 0)))
        print(tostring(UDim2.new(1, 2, 3, 4)))
        print(tostring(CFrame.new(1, 2, 3)))
        print(tostring(Enum.Material.Plastic))
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "Part Signal Changed RBXScriptSignal",
            "RBXScriptConnection",
            "1, 2.5, 3",
            "1, 0.5, 0",
            "{1, 2}, {3, 4}",
            "1, 2, 3, 1, 0, 0, 0, 1, 0, 0, 0, 1",
            "Enum.Material.Plastic",
        ]
    );
}

#[test]
fn a_property_no_file_states_reads_as_its_default() {
    let w = World::real();
    w.run(
        r#"
        local mesh = Instance.new("MeshPart")
        print(mesh.CollisionFidelity, mesh.CollisionFidelity == Enum.CollisionFidelity.Default)
        print(mesh.FluidFidelity, mesh.RenderFidelity, mesh.LocalTransparencyModifier)
        print(Instance.new("TrussPart").Style, Instance.new("Decal").LocalTransparencyModifier)
        "#,
    );
    w.assert_no_errors();
    assert_eq!(
        w.lines(),
        [
            "Enum.CollisionFidelity.Default true",
            "Enum.FluidFidelity.Automatic Enum.RenderFidelity.Automatic 0",
            "Enum.Style.AlternatingSupports 0",
        ]
    );
}
