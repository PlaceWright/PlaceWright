//! Copies of terrain, its older cell methods, turned wedges, replaced materials and slots
//! whose variant goes. Every number is what Studio gave for the same calls.

mod support;

use support::World;

fn world() -> World {
    let world = World::real();
    let workspace = world.service("Workspace");
    let mut model = world.model.borrow_mut();
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    drop(model);
    world
}

fn prints(source: &str, expected: &[&str]) {
    let world = world();
    let out = world.printed(&format!("{PRELUDE}\n{source}"));
    world.assert_no_errors();
    assert_eq!(out, expected, "{source}");
}

const PRELUDE: &str = r#"
local T, M = workspace.Terrain, Enum.Material
local V, V16 = Vector3.new, Vector3int16.new
local channels = {"SolidMaterial", "SolidOccupancy", "LiquidOccupancy"}
local function box(lo, hi) return Region3.new(lo * 4, hi * 4) end
-- Each voxel that holds anything, as `x,y,z:solid`, by height, then depth, then width.
local function dump(lo, hi)
    local r, line = T:ReadVoxelChannels(box(lo, hi), 4, channels), {}
    for y = 1, r.Size.Y do for z = 1, r.Size.Z do for x = 1, r.Size.X do
        local o = math.round(r.SolidOccupancy[x][y][z] * 255)
        if o > 0 then table.insert(line, string.format("%d,%d,%d:%d", x - 1, y - 1, z - 1, o)) end
    end end end
    return table.concat(line, " ")
end
-- Voxel (x, y, z) as `material/solid/liquid`.
local function at(x, y, z)
    local r = T:ReadVoxelChannels(box(V(x, y, z), V(x + 1, y + 1, z + 1)), 4, channels)
    return string.format("%s/%d/%d", r.SolidMaterial[1][1][1].Name,
        math.round(r.SolidOccupancy[1][1][1] * 255), math.round(r.LiquidOccupancy[1][1][1] * 255))
end
local function put(x, y, z, material, solid, liquid)
    T:WriteVoxelChannels(box(V(x, y, z), V(x + 1, y + 1, z + 1)), 4, {
        SolidMaterial = {{{material}}}, SolidOccupancy = {{{solid / 255}}}, LiquidOccupancy = {{{liquid / 255}}},
    })
end
local function refused(f, ...) return (select(2, pcall(f, ...)):gsub("^[%w_]+:%d+: ", "")) end
"#;

#[test]
fn a_turned_wedge_fills_each_voxel_as_in_studio() {
    const CASES: [(&str, &str, i32, i32, &str); 10] = [
        ("CFrame.new(16,16,16)*CFrame.Angles(0,math.pi,0)", "8,12,16", -1, 10,
         "4,3,3:255 5,3,3:255 4,3,4:255 5,3,4:255 4,3,5:255 5,3,5:255 4,3,6:129 5,3,6:129 4,4,3:255 5,4,3:255 4,4,4:255 5,4,4:255 4,4,5:65 5,4,5:65 4,5,3:192 5,5,3:192"),
        ("CFrame.new(18,18,18)*CFrame.Angles(0,math.pi/4,0)", "12,12,12", -1, 10,
         "5,4,4:76 6,4,4:150 4,4,5:76 5,4,5:255 6,4,5:255 7,4,5:150 4,4,6:150 5,4,6:255 6,4,6:255 5,4,7:150 6,5,5:181 7,5,5:150 5,5,6:181 6,5,6:255 5,5,7:150 7,6,5:107 6,6,6:107 5,6,7:107"),
        ("CFrame.new(18,18,18)*CFrame.Angles(math.pi/6,0,0)", "12,12,12", -1, 10,
         "4,3,5:255 5,3,5:255 6,3,5:255 4,3,6:255 5,3,6:255 6,3,6:255 4,4,3:163 5,4,3:163 6,4,3:163 4,4,4:255 5,4,4:255 6,4,4:255 4,4,5:255 5,4,5:255 6,4,5:255 4,4,6:255 5,4,6:255 6,4,6:255 4,5,6:94 5,5,6:94 6,5,6:94 4,5,7:188 5,5,7:188 6,5,7:188"),
        ("CFrame.new(18,18,18)*CFrame.Angles(0,0,math.rad(40))", "12,12,12", -1, 10,
         "5,3,4:137 5,3,5:183 5,3,6:183 6,4,4:105 4,4,5:32 5,4,5:196 6,4,5:255 4,4,6:152 5,4,6:255 6,4,6:255 7,5,4:74 6,5,5:165 7,5,5:120 4,5,6:92 5,5,6:255 6,5,6:255 7,5,6:120 5,6,6:61 6,6,6:152"),
        ("CFrame.new(17,19,18)*CFrame.Angles(0.4,0.7,0.2)", "10,14,12", -1, 10,
         "4,3,5:58 5,3,5:249 6,3,5:255 5,3,6:120 4,4,3:25 5,4,3:255 4,4,4:107 5,4,4:255 6,4,4:216 7,4,4:25 4,4,5:167 5,4,5:255 6,4,5:255 7,4,5:154 4,4,6:39 5,4,6:230 6,4,6:255 5,4,7:101 5,5,4:32 6,5,4:107 5,5,5:114 6,5,5:236 7,5,5:45 5,5,6:196 6,5,6:255 4,5,7:19 5,5,7:211 6,6,5:38 6,6,6:120 7,6,6:64 6,6,7:203"),
        ("CFrame.new(9,9,9)", "1,6,10", 0, 8,
         "2,1,1:65 2,1,2:65 2,1,3:65 2,2,2:26 2,2,3:65"),
        ("CFrame.new(9,9,9)", "6,6,1", 0, 8, ""),
        ("CFrame.new(9,9,9)", "6,1,10", 0, 8,
         "1,2,1:33 2,2,1:33 1,2,2:58 2,2,2:58 1,2,3:84 2,2,3:84"),
        ("CFrame.new(9.3,8.7,10.1)", "7,9,11", 0, 8,
         "1,1,2:141 2,1,2:191 3,1,2:52 1,1,3:141 2,1,3:255 3,1,3:52 1,2,3:141 2,2,3:145 3,2,3:52"),
        ("CFrame.new(11,12,13)*CFrame.Angles(1.1,-0.5,2)", "9,8,14", 0, 8,
         "2,0,3:108 3,0,3:15 2,1,2:75 1,1,3:187 2,1,3:255 3,1,3:166 2,1,4:255 2,1,5:205 3,2,2:86 4,2,2:39 1,2,3:22 2,2,3:155 3,2,3:255 0,2,4:52 1,2,4:145 2,2,4:238 3,2,4:255 2,2,5:54 4,3,2:55 3,3,3:124 4,3,3:255 2,3,4:87 3,3,4:181 4,4,3:93 3,4,4:30"),
    ];
    for (frame, size, low, high, studio) in CASES {
        prints(
            &format!(
                "T:FillWedge({frame}, V({size}), M.Rock) print(dump(V({low},{low},{low}), V({high},{high},{high})))"
            ),
            &[studio],
        );
    }
}

#[test]
fn a_region_is_copied_and_pasted() {
    prints(
        r#"
        T:FillBlock(CFrame.new(6, 6, 6), V(4, 4, 4), M.Rock)
        put(2, 1, 1, M.Sand, 128, 60)
        local copy = T:CopyRegion(Region3int16.new(V16(1, 1, 1), V16(3, 1, 1)))
        print(copy.ClassName, copy.Name, copy.Parent, copy.SizeInCells, copy.IsSmooth)
        T:PasteRegion(copy, V16(-40, 9, 70), true)
        print(at(-40, 9, 70), at(-39, 9, 70), at(-38, 9, 70))
        -- An empty voxel of the copy empties only when asked to.
        T:Clear()
        for x = 0, 2 do put(x, 0, 0, M.Grass, 255, 0) end
        T:PasteRegion(copy, V16(0, 0, 0), false)
        print(at(0, 0, 0), at(1, 0, 0), at(2, 0, 0))
        -- A copy of a copy holds the same; any number stands for the switch.
        T:PasteRegion(copy:Clone(), V16(0, 0, 0), 1)
        print(at(0, 0, 0), at(1, 0, 0), at(2, 0, 0))
        print(Instance.new("TerrainRegion").SizeInCells, T:CopyRegion(T.MaxExtents).SizeInCells)
        "#,
        &[
            "TerrainRegion TerrainRegion nil 3, 1, 1 true",
            "Rock/255/0 Sand/128/60 Air/0/0",
            "Rock/255/0 Sand/128/60 Grass/255/0",
            "Rock/255/0 Sand/128/60 Air/0/0",
            "1, 1, 1 64001, 64001, 64001",
        ],
    );
    prints(
        r#"
        local r = Region3int16.new(V16(0, 0, 0), V16(1, 1, 1))
        local copy = T:CopyRegion(r)
        print(refused(T.CopyRegion, T, Region3int16.new(V16(1, 1, 1), V16(0, 1, 1))))
        print(refused(T.CopyRegion, T, Region3.new(V(0, 0, 0), V(4, 4, 4))))
        print(refused(T.PasteRegion, T, workspace, V16(0, 0, 0), true))
        print(refused(T.PasteRegion, T))
        print(refused(T.PasteRegion, T, nil, nil, true))
        print(refused(T.PasteRegion, T, copy, V(0, 0, 0), true))
        print(refused(T.PasteRegion, T, copy, V16(0, 0, 0), "yes"))
        print(pcall(function() copy.SizeInCells = V(1, 1, 1) end))
        "#,
        &[
            "The region can not be empty or inverted.",
            "Unable to cast Region3 to Region3int16",
            "region has to be a TerrainRegion",
            "Argument 3 missing or nil",
            "Argument 2 missing or nil",
            "Unable to cast Vector3 to Vector3int16",
            "Unable to cast string to bool",
            "false test:38: Unable to assign property SizeInCells. Property is read only",
        ],
    );
}

#[test]
fn the_older_cells_read_and_write_voxels() {
    // The shape is read of the amount, and the material of the voxel's own.
    prints(
        r#"
        for _, solid in {43, 44, 85, 86, 128, 129, 213, 214} do
            put(0, 0, 0, M.Sand, solid, 0)
            print(solid, T:GetCell(0, 0, 0))
        end
        put(0, 0, 0, M.Air, 0, 200)
        print(T:GetCell(0, 0, 0)) print(T:GetWaterCell(0, 0, 0))
        put(0, 0, 0, M.Sand, 128, 200)
        print(T:GetWaterCell(0, 0, 0))
        "#,
        &[
            "43 Enum.CellMaterial.Empty Enum.CellBlock.Solid Enum.CellOrientation.NegZ",
            "44 Enum.CellMaterial.Sand Enum.CellBlock.CornerWedge Enum.CellOrientation.NegZ",
            "85 Enum.CellMaterial.Sand Enum.CellBlock.CornerWedge Enum.CellOrientation.NegZ",
            "86 Enum.CellMaterial.Sand Enum.CellBlock.VerticalWedge Enum.CellOrientation.NegZ",
            "128 Enum.CellMaterial.Sand Enum.CellBlock.VerticalWedge Enum.CellOrientation.NegZ",
            "129 Enum.CellMaterial.Sand Enum.CellBlock.InverseCornerWedge Enum.CellOrientation.NegZ",
            "213 Enum.CellMaterial.Sand Enum.CellBlock.InverseCornerWedge Enum.CellOrientation.NegZ",
            "214 Enum.CellMaterial.Sand Enum.CellBlock.Solid Enum.CellOrientation.NegZ",
            "Enum.CellMaterial.Water Enum.CellBlock.Solid Enum.CellOrientation.NegZ",
            "true Enum.WaterForce.None Enum.WaterDirection.NegX",
            "false Enum.WaterForce.None Enum.WaterDirection.NegX",
        ],
    );
    prints(
        r#"
        local C, B, O = Enum.CellMaterial, Enum.CellBlock, Enum.CellOrientation.NegZ
        for _, block in {B.Solid, B.VerticalWedge, B.CornerWedge, B.InverseCornerWedge, B.HorizontalWedge} do
            T:SetCell(0, 0, 0, C.Granite, block, O)
            print(block.Name, at(0, 0, 0))
        end
        for _, material in {C.Gold, C.WoodLog, C.Gravel, C.MossyStone, C.RedPlastic, C.BluePlastic} do
            T:SetCell(0, 0, 0, material, B.Solid, O)
            print(material.Name, at(0, 0, 0))
        end
        T:SetCell(0, 0, 0, C.Water, B.CornerWedge, O)
        print(at(0, 0, 0))
        T:SetCell(0, 0, 0, C.Empty, B.Solid, O)
        print(at(0, 0, 0))
        T:SetCells(Region3int16.new(V16(0, 0, 0), V16(1, 1, 1)), C.Brick, B.Solid, O)
        print(T:CountCells(), at(1, 1, 1))
        T:SetCells(Region3int16.new(V16(1, 1, 1), V16(0, 0, 0)), C.Empty, B.Solid, O)
        print(T:CountCells())
        T:SetWaterCell(0, 0, 0, Enum.WaterForce.Strong, Enum.WaterDirection.X)
        print(at(0, 0, 0))
        print(T:AutowedgeCell(0, 0, 0), select('#', T:AutowedgeCells(Region3int16.new(V16(0, 0, 0), V16(1, 1, 1)))))
        print(at(1, 1, 1))
        print(T:GetCell(40000, 0, 0))
        "#,
        &[
            "Solid Slate/255/0",
            "VerticalWedge Slate/128/0",
            "CornerWedge Slate/86/0",
            "InverseCornerWedge Slate/171/0",
            "HorizontalWedge Slate/128/0",
            "Gold Concrete/255/0",
            "WoodLog WoodPlanks/255/0",
            "Gravel Asphalt/255/0",
            "MossyStone Pavement/255/0",
            "RedPlastic Sandstone/255/0",
            "BluePlastic Ice/255/0",
            "Air/0/255",
            "Air/0/0",
            "8 Brick/255/0",
            "8",
            "Air/0/255",
            "false 0",
            "Brick/255/0",
            "Enum.CellMaterial.Empty Enum.CellBlock.Solid Enum.CellOrientation.NegZ",
        ],
    );
    prints(
        r#"
        local C, B = Enum.CellMaterial, Enum.CellBlock
        print(refused(T.SetCell, T, 0, 0, 0, C.Sand, B.Solid))
        print(refused(T.SetCell, T, 0, 0, 0, "Dirt", B.Solid, 0))
        print(refused(T.SetCell, T, 0, 0, 0, 99, B.Solid, 0))
        "#,
        &[
            "Argument 6 missing or nil",
            "Unable to cast string to CellMaterial",
            "Unable to cast double to CellMaterial",
        ],
    );
}

#[test]
fn a_material_is_replaced_beside_water_as_in_studio() {
    // Air, two grasses, water alone, and rock, each with the amounts before.
    let before = r#"
        local function start()
            put(0, 0, 0, M.Air, 0, 0) put(1, 0, 0, M.Grass, 127, 0) put(2, 0, 0, M.Grass, 25, 255)
            put(3, 0, 0, M.Air, 0, 102) put(4, 0, 0, M.Rock, 76, 178)
        end
        local function all()
            local line = {}
            for x = 0, 4 do table.insert(line, at(x, 0, 0)) end
            print(table.concat(line, " "))
        end
        local function replace(from, to)
            start() T:ReplaceMaterial(box(V(0, 0, 0), V(5, 1, 1)), 4, from, to) all()
        end
        local function write(channels)
            start()
            local filled = {}
            for name, value in channels do
                filled[name] = {}
                for x = 1, 5 do filled[name][x] = {{value}} end
            end
            T:WriteVoxelChannels(box(V(0, 0, 0), V(5, 1, 1)), 4, filled) all()
        end
    "#;
    prints(
        &format!(
            r#"{before}
            replace(M.Air, M.Water) replace(M.Water, M.Air) replace(M.Grass, M.Water)
            replace(M.Water, M.Sand) replace(M.Plastic, M.Sand)
            write {{SolidMaterial = M.Water}}
            write {{SolidMaterial = M.Water, SolidOccupancy = 0.6}}
            write {{SolidOccupancy = 0.6}}
            "#
        ),
        &[
            "Air/0/255 Grass/127/255 Grass/25/255 Air/0/102 Rock/76/255",
            "Air/0/0 Grass/127/0 Grass/25/0 Air/0/0 Rock/76/0",
            "Air/0/0 Air/0/127 Air/0/25 Air/0/102 Rock/76/178",
            "Air/0/0 Grass/127/0 Grass/25/255 Sand/102/0 Rock/76/178",
            "Air/0/0 Sand/127/0 Sand/25/255 Air/0/102 Rock/76/178",
            "Air/0/0 Air/0/127 Air/0/25 Air/0/102 Air/0/76",
            "Air/0/153 Air/0/153 Air/0/153 Air/0/153 Air/0/153",
            "Air/0/0 Grass/153/0 Grass/153/255 Air/0/102 Rock/153/178",
        ],
    );
}

#[test]
fn a_slot_loses_the_name_of_a_variant_that_goes() {
    prints(
        r#"
        local service = game:GetService("MaterialService")
        local function variant()
            local v = Instance.new("MaterialVariant")
            v.Name, v.BaseMaterial, v.Parent = "Moss", M.Rock, service
            return v
        end
        local ways = {
            function(v) v:Destroy() end, function(v) v.Parent = nil end,
            function(v) v.Name = "Other" end, function(v) v.BaseMaterial = M.Sand end,
        }
        for _, go in ways do
            local v = variant()
            T:SetMaterialSlot(30, M.Rock, "Moss", Color3.new(1, 0, 0))
            local _, before = T:GetMaterialSlot(30)
            go(v)
            local base, after, colour = T:GetMaterialSlot(30)
            v:Destroy()
            local again = variant()
            local _, back = T:GetMaterialSlot(30)
            again:Destroy()
            print(before, "[" .. after .. "]", base.Name, colour, "[" .. back .. "]")
        end
        -- Another of the same name and base keeps it.
        local one, two = variant(), variant()
        T:SetMaterialSlot(30, M.Rock, "Moss", Color3.new(1, 0, 0))
        one:Destroy()
        print((select(2, T:GetMaterialSlot(30))))
        "#,
        &[
            "Moss [] Rock 1, 0, 0 []",
            "Moss [] Rock 1, 0, 0 []",
            "Moss [] Rock 1, 0, 0 []",
            "Moss [] Rock 1, 0, 0 []",
            "Moss",
        ],
    );
}

#[test]
fn the_methods_refuse_what_studio_refuses() {
    prints(
        r#"
        for _, name in {"FillBlock", "FillWedge", "FillBall", "FillRegion", "FillCylinder", "ReplaceMaterial",
            "SetMaterialSlot", "SetMaterialColor", "ReadVoxels", "WriteVoxels", "ReadVoxelChannels", "WriteVoxelChannels"} do
            print(name, refused(T[name], T))
        end
        print(refused(T.FillWedge, T, CFrame.new(), V(0, 4, 4), M.Rock))
        print(refused(T.ConvertToSmooth, T))
        print(T:WorldToCell(V(1e6, 0, 0)), T:CellCornerToWorld(40000, -40000, 0), T:CellCenterToWorld("3", 0, 0))
        "#,
        &[
            "FillBlock Argument 3 missing or nil",
            "FillWedge Argument 3 missing or nil",
            "FillBall Argument 3 missing or nil",
            "FillRegion Argument 3 missing or nil",
            "FillCylinder Argument 4 missing or nil",
            "ReplaceMaterial Argument 4 missing or nil",
            "SetMaterialSlot Argument 4 missing or nil",
            "SetMaterialColor Argument 2 missing or nil",
            "ReadVoxels Argument 1 missing or nil",
            "WriteVoxels Argument 1 missing or nil",
            "ReadVoxelChannels Argument 1 must be a Region3",
            "WriteVoxelChannels Argument 1 must be a Region3",
            "Extents cannot be empty",
            "The current thread cannot call 'ConvertToSmooth' (lacking capability Plugin)",
            "-12144, 0, 0 -102144, 102144, 0 14, 2, 2",
        ],
    );
}
