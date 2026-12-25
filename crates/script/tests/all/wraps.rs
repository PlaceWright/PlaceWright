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

/// A flat square of two studs that faces the front of its part, whose image fills it, in
/// a cage as large whose image is the same turned over from left to right.
const FACE: &str = "
    local function sheet(turned)
        local mesh = Assets:CreateEditableMesh()
        local v, uv = {}, {}
        for n = 0, 3 do
            local x, y = n % 2, n // 2
            v[n] = mesh:AddVertex(Vector3.new(x * 2 - 1, 1 - y * 2, 0))
            uv[n] = mesh:AddUV(Vector2.new(if turned then 1 - x else x, y))
        end
        for _, s in {{0, 2, 3}, {0, 3, 1}} do
            local face = mesh:AddTriangle(v[s[1]], v[s[2]], v[s[3]])
            mesh:SetFaceUVs(face, {uv[s[1]], uv[s[2]], uv[s[3]]})
        end
        return mesh
    end
    local cage = sheet(true)
    local head = part(sheet(false))
    local target = Instance.new('WrapTarget')
    target.CageMeshContent = Content.fromObject(cage)
    target.Parent = head
    local decal = Instance.new('Decal')
    local transfer = Instance.new('WrapTextureTransfer')
    transfer.Parent, decal.Parent, head.Parent = decal, head, workspace
    -- Eight pixels a side, red in the top left quarter and blue elsewhere.
    local image = Assets:CreateEditableImage({Size = Vector2.new(8, 8)})
    image:DrawRectangle(Vector2.zero, Vector2.new(8, 8), Color3.new(0, 0, 1), 0, Enum.ImageCombineType.Overwrite)
    image:DrawRectangle(Vector2.zero, Vector2.new(4, 4), Color3.new(1, 0, 0), 0, Enum.ImageCombineType.Overwrite)
    local function look(image)
        local seen = ''
        for _, at in {{1, 1}, {6, 1}, {1, 6}, {6, 6}} do
            local pixel = image:ReadPixelsBuffer(Vector2.new(at[1], at[2]), Vector2.one)
            local r, b, a = buffer.readu8(pixel, 0), buffer.readu8(pixel, 2), buffer.readu8(pixel, 3)
            seen ..= if a == 0 then '.' elseif r > b then 'r' else 'b'
        end
        return seen
    end
    ";

#[test]
fn an_image_is_carried_between_a_mesh_and_its_cage() {
    prints(
        &format!(
            "{FACE}
        print(look(image))
        local made = target:CreateTextureInCageSpaceAsync(image)
        print(made ~= image, made.Size, look(made), look(image))
        print(look(target:CreateTextureInTargetSpaceAsync(made, transfer)))
        -- The right half of the cage's image is the left of the mesh's.
        print(look(target:CreateTextureInCageSpaceAsync(image, {{MinUVBounds = Vector2.new(0.5, 0)}})))
        transfer.UVMinBound, transfer.UVMaxBound = Vector2.new(0.5, 0), Vector2.new(1, 1)
        print(look(target:CreateTextureInTargetSpaceAsync(image, transfer)))"
        ),
        &[
            "rbbb",
            "true 8, 8 brbb rbbb",
            "rbbb",
            "rrbb",
            // Half as wide as the image, and turned over; the edge reaches two pixels on.
            "b.b.",
        ],
    );
}

#[test]
fn carrying_an_image_says_what_is_wrong() {
    prints(
        &format!(
            "{FACE}
        local function try(...) print(select(2, pcall(...))) end
        try(target.CreateTextureInCageSpaceAsync, target)
        try(target.CreateTextureInCageSpaceAsync, target, cage)
        try(target.CreateTextureInCageSpaceAsync, target, image, {{Bounds = 1}})
        try(target.CreateTextureInCageSpaceAsync, target, image, {{MinUVBounds = Vector2.new(0, math.huge)}})
        try(target.CreateTextureInCageSpaceAsync, target, image, {{MinUVBounds = Vector2.one, MaxUVBounds = Vector2.one}})
        try(target.CreateTextureInTargetSpaceAsync, target, image)
        try(target.CreateTextureInTargetSpaceAsync, target, image, Instance.new('WrapTextureTransfer'))
        target.CageMeshContent = Content.none
        try(target.CreateTextureInCageSpaceAsync, target, image)"
        ),
        &[
            "Argument 1 missing or nil",
            "Unable to cast Instance to EditableImage",
            "Bounds is not an option of this method",
            "the bounds have to be finite",
            "MaxUVBounds has to be greater than MinUVBounds on both axes",
            "Argument 2 missing or nil",
            "the WrapTextureTransfer has to be in a Decal of the same MeshPart",
            "a WrapTarget has to have a cage and be in a MeshPart that has a mesh",
        ],
    );
}

#[test]
fn a_transfer_prepared_is_painted_on_until_what_it_is_of_changes() {
    prints(
        &format!(
            "{FACE}
        local brush = {{Decal = image, ColorBlendType = Enum.ImageCombineType.Overwrite}}
        local ahead = {{Direction = -Vector3.zAxis, Position = Vector3.zero, Size = Vector3.new(4, 2, 2), Up = Vector3.yAxis}}
        local canvas = Assets:CreateEditableImage({{Size = Vector2.new(8, 8)}})
        local function paint() canvas:DrawImageProjected(transfer, ahead, brush) end
        print(pcall(paint))
        -- In the part's own space, as large as the part.
        head.Size = Vector3.new(4, 2, head.Size.Z)
        print(select('#', transfer:PrepareProjectionMeshDataAsync()))
        paint()
        print(look(canvas))
        head.Size = Vector3.new(2, 2, head.Size.Z)
        print(pcall(paint))
        transfer:PrepareProjectionMeshDataAsync()
        paint()
        cage:SetPosition(cage:GetVertices()[1], Vector3.new(-1, 1, 0.1))
        print(pcall(paint))
        transfer:PrepareProjectionMeshDataAsync()
        paint()
        transfer.UVMinBound = Vector2.new(0.5, 0)
        print(pcall(paint))
        transfer.ReferenceCageMeshContent = Content.fromObject(cage)
        transfer:PrepareProjectionMeshDataAsync()
        paint()
        head.Parent = nil
        print(pcall(paint))
        print(pcall(transfer.PrepareProjectionMeshDataAsync, transfer))"
        ),
        &[
            "false test:60: the WrapTextureTransfer has no projection data prepared",
            "0",
            "brbb",
            "false test:60: what the WrapTextureTransfer is of has changed since it was prepared",
            "false test:60: what the WrapTextureTransfer is of has changed since it was prepared",
            "false test:60: what the WrapTextureTransfer is of has changed since it was prepared",
            "false test:60: what the WrapTextureTransfer is of has changed since it was prepared",
            "false a WrapTextureTransfer has to be in a Decal in a MeshPart of the game to be prepared",
        ],
    );
}
