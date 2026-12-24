//! The wraps of layered clothing as a script uses them. How a garment is fitted is tested
//! in `placewright-mesh`, and what of it is drawn in `placewright-scene`.

mod support;

use support::World;

/// `slab(x)`: an `EditableMesh` two studs each way and as thick, with a corner of the
/// image to each of its own, whose middle is `x` to the side.
const SETUP: &str = "
    local Assets = game:GetService('AssetService')
    local function round(v) return `{math.round(v.X * 100) / 100} {math.round(v.Y * 100) / 100} {math.round(v.Z * 100) / 100}` end
    local function slab(x)
        local mesh = Assets:CreateEditableMesh()
        local v, uv = {}, {}
        for n = 0, 7 do
            v[n] = mesh:AddVertex(Vector3.new(n % 2, n // 2 % 2, n // 4) * 2 - Vector3.one + Vector3.new(x, 0, 0))
            uv[n] = mesh:AddUV(Vector2.new(n % 2 * 0.5 + n // 4 * 0.1, n // 2 % 2 * 0.5 + n // 4 * 0.1))
        end
        for _, s in {{4, 5, 7, 6}, {0, 2, 3, 1}, {0, 4, 6, 2}, {1, 3, 7, 5}, {0, 1, 5, 4}, {2, 6, 7, 3}} do
            local face = mesh:AddFace(v[s[1]], v[s[2]], v[s[3]], v[s[4]])
            mesh:SetFaceUVs(face, {uv[s[1]], uv[s[2]], uv[s[3]], uv[s[4]]})
        end
        return mesh
    end
    local function part(mesh)
        return Assets:CreateMeshPartAsync(Content.fromObject(mesh))
    end
    ";

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    let world = World::real();
    world.run(&format!("{SETUP}{source}"));
    world.steps(5);
    world.assert_no_errors();
    assert_eq!(world.lines(), expected);
}

#[test]
fn origins_are_in_the_world_where_the_part_puts_them() {
    prints(
        "local part = Instance.new('MeshPart')
        part.CFrame = CFrame.new(1, 2, 3) * CFrame.Angles(0, math.pi / 2, 0)
        local layer = Instance.new('WrapLayer')
        print(layer.CageOrigin == CFrame.identity, layer.ImportOrigin == CFrame.identity, layer.CageMeshId == '')
        layer.CageOrigin = CFrame.new(1, 0, 0)
        layer.ReferenceOrigin = CFrame.new(0, 1, 0)
        layer.ImportOrigin = CFrame.new(0, 0, 1)
        print(round(layer.CageOriginWorld.Position))
        layer.Parent = part
        print(round(layer.CageOriginWorld.Position), round(layer.ReferenceOriginWorld.Position), round(layer.ImportOriginWorld.Position))
        print(pcall(function() layer.CageOriginWorld = CFrame.identity end))
        local target = Instance.new('WrapTarget')
        target.Parent = part
        print(round(target.CageOriginWorld.Position), pcall(function() return target.ReferenceOriginWorld end))
        layer.CageMeshId = 'rbxassetid://7'
        print(layer.CageMeshContent.Uri)",
        &[
            "true true true",
            "1 0 0",
            "1 2 2 1 3 3 2 2 3",
            "false test:30: Unable to assign property CageOriginWorld. Property is read only",
            "1 2 3 false test:33: ReferenceOriginWorld is not a valid member of WrapTarget \"MeshPart.WrapTarget\"",
            "rbxassetid://7",
        ],
    );
}

#[test]
fn a_deformer_tells_what_it_makes_of_its_part() {
    prints(
        "local mesh = part(slab(0))
        mesh.Size = Vector3.new(4, 2, 2)
        local target = Instance.new('WrapTarget')
        local deformer = Instance.new('WrapDeformer')
        target.Parent, deformer.Parent = mesh, mesh
        -- With nothing to go by nothing moves.
        print(round(deformer:GetDeformedCFrameAsync(CFrame.new(2, 1, 1)).Position))
        target.CageMeshContent = Content.fromObject(slab(0))
        deformer:SetCageMeshContent(Content.fromObject(slab(0.5)))
        local turned = CFrame.new(2, 1, 1) * CFrame.Angles(0, 1, 0)
        local found = deformer:GetDeformedCFrameAsync(turned)
        -- The cages are stretched as the part is.
        print(round(found.Position), found.Rotation == turned.Rotation)
        deformer:SetCageMeshContent(deformer.CageMeshContent, CFrame.new(0, 0.25, 0))
        deformer:SetCageMeshContent(deformer.CageMeshContent)
        print(round(deformer.CageOrigin.Position), round(deformer:GetDeformedCFrameAsync(turned).Position))
        local made = deformer:CreateEditableMeshAsync()
        print(made.ClassName, made.FixedSize, round(made:GetSize()), round(made:GetCenter()))
        deformer:SetCageMeshContent(nil)
        print(round(deformer:CreateEditableMeshAsync():GetCenter()))
        deformer.Parent = nil
        print(pcall(deformer.CreateEditableMeshAsync, deformer))
        -- The method of the same name that another class has is still its own.
        print(Assets:CreateEditableMeshAsync(Content.fromObject(slab(1))).ClassName)",
        &[
            "2 1 1",
            "3 1 1 true",
            "0 0.25 0 3 1.25 1",
            "EditableMesh true 4 2 2 1 0.25 0",
            "0 0 0",
            "false a WrapDeformer has to be in a MeshPart that has a mesh",
            "EditableMesh",
        ],
    );
}
