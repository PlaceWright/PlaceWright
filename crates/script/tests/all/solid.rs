//! Solid modelling as a script does it. What the solids are is tested in
//! `placewright-solid`; here, what the methods take, give and refuse, and that they wait.

mod support;

use placewright_core::made::Made;
use placewright_mesh::Solid;
use support::World;

const SETUP: &str = "
    local Geometry = game:GetService('GeometryService')
    local function part(size, at)
        local it = Instance.new('Part')
        it.Size = size it.Position = at it.Anchored = true
        return it
    end
    local function round(v) return `{math.round(v.X * 10) / 10} {math.round(v.Y * 10) / 10} {math.round(v.Z * 10) / 10}` end
    local main = part(Vector3.new(10, 4, 4), Vector3.new(0, 10, 0))
    local saw = part(Vector3.new(2, 6, 6), Vector3.new(1, 10, 0))
    ";

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    let world = World::real();
    world.run(&format!("{SETUP}{source}"));
    world.steps(3);
    world.assert_no_errors();
    assert_eq!(world.lines(), expected);
}

#[test]
fn a_part_makes_one_union() {
    prints(
        "main.Parent = workspace saw.Parent = workspace main.Color = Color3.new(1, 0, 0)
        local order = {}
        task.spawn(function()
            local cut = main:SubtractAsync({saw}, Enum.CollisionFidelity.Hull, Enum.RenderFidelity.Precise)
            table.insert(order, 'made')
            print(cut.ClassName, cut.Name, cut.Parent, round(cut.Size))
            print(cut.CollisionFidelity.Name, cut.RenderFidelity.Name, cut.Color == main.Color)
            print(cut.UsePartColor, cut.SmoothingAngle, cut.TriangleCount == 24, cut.Anchored)
            print(#main:IntersectAsync({saw}).Name, main:UnionAsync({saw}).Name)
            print(pcall(main.SubtractAsync, main, {main}))
        end)
        table.insert(order, 'went on') task.wait() print(table.concat(order, ', '))",
        &[
            "UnionOperation Union nil 10 4 4",
            "Hull Precise true",
            "false 0 true true",
            "9 Union",
            "false the operation would leave nothing",
            "went on, made",
        ],
    );
}

#[test]
fn the_service_gives_each_body() {
    prints(
        "local made = Geometry:SubtractAsync(main, {saw})
        print(#made)
        for _, it in made do
            it.CFrame = main.CFrame
            print(it.ClassName, round(it.Position), round(it.ExtentsCFrame.Position), round(it.MeshSize))
        end
        print(#Geometry:SubtractAsync(main, {saw}, {SplitApart = false}))
        local crossed = Geometry:IntersectAsync(main, {saw}, {CollisionFidelity = Enum.CollisionFidelity.Box})
        print(crossed[1].ClassName, crossed[1].CollisionFidelity.Name)
        local parts = Geometry:SplitApartAsync({main:UnionAsync({part(Vector3.one, Vector3.new(9, 9, 9))})}, {UseOffCenterCoordinates = false})
        print(#parts, parts[1].Index, parts[2].Index, parts[1].Instance.ClassName)",
        &[
            "2",
            "UnionOperation 0 10 0 -2.5 10 0 5 4 4",
            "UnionOperation 0 10 0 3.5 10 0 3 4 4",
            "1",
            "IntersectOperation Box",
            "2 1 1 UnionOperation",
        ],
    );
}

#[test]
fn a_part_is_swept_and_broken() {
    prints(
        "local swept = Geometry:SweepPartAsync(saw, {CFrame.new(0, 0, 0), CFrame.new(4, 0, 0)}, {RenderFidelity = Enum.RenderFidelity.Precise})
        print(swept.ClassName, round(swept.Size), swept.RenderFidelity.Name)
        local sites = Geometry:GenerateFragmentSites(main)
        print(#sites > 3, typeof(sites[1]))
        local pieces, volume = Geometry:FragmentAsync(main, sites), 0
        print(#pieces >= #sites - 1, pieces[1].Index, pieces[1].Instance.ClassName, pieces[1].Instance.Parent)
        local near = Geometry:GenerateFragmentSites(main, {Origin = Vector3.new(5, 12, 0), Radius = 2})
        print(type(near[1]), typeof(near[2]))
        for _, it in Geometry:FragmentAsync(main, near) do
            if (it.Index == 1) == (it.Instance.CollisionFidelity == Enum.CollisionFidelity.Hull) then print('wrong') end
        end
        print(pcall(Geometry.GenerateFragmentSites, Geometry, main, {Radius = 2}))",
        &[
            "MeshPart 6 6 6 Precise",
            "true Vector3",
            "true 1 MeshPart nil",
            "table Vector3",
            "false Origin and Radius have to be given together",
        ],
    );
}

#[test]
fn what_cannot_be_modelled_is_refused() {
    prints(
        "local mesh = Instance.new('MeshPart')
        print(pcall(main.UnionAsync, main, {mesh}))
        print(pcall(Geometry.UnionAsync, Geometry, main, {workspace}))
        print(pcall(Geometry.UnionAsync, Geometry, main, 4))
        print(pcall(Geometry.SweepPartAsync, Geometry, main, {}))
        print(pcall(Geometry.SplitApartAsync, Geometry, {main}))
        print(pcall(main.UnionAsync, workspace, {main}))",
        &[
            "false a MeshPart can only be used with the methods of GeometryService",
            "false Workspace is not a part solid modelling can work on",
            "false Unable to cast double to Objects",
            "false there are no CFrames to sweep the part through",
            "false Part is not a union or a mesh to split apart",
            "false Expected ':' not '.' calling member function UnionAsync",
        ],
    );
}

#[test]
fn the_guides_way_to_keep_constraints_works() {
    prints(
        "main.Parent = workspace
        local held = Instance.new('Attachment', main) held.Position = Vector3.new(-4, 2, 0)
        local lost = Instance.new('Attachment', main) lost.Position = Vector3.new(1, 2, 0)
        local hinge = Instance.new('HingeConstraint', main) hinge.Attachment0 = held
        local other = part(Vector3.new(2, 2, 2), Vector3.new(4, 13, 0)) other.Parent = workspace
        local weld = Instance.new('WeldConstraint', main) weld.Part0 = main weld.Part1 = other
        local apart = Instance.new('NoCollisionConstraint', main) apart.Part0 = main apart.Part1 = other
        local made = Geometry:SubtractAsync(main, {saw})
        for _, it in made do it.Parent = workspace it.CFrame = main.CFrame end
        local kept = Geometry:CalculateConstraintsToPreserve(main, made, {
            tolerance = 0.1, weldConstraintPreserve = Enum.WeldConstraintPreserve.All,
            dropAttachmentsWithoutConstraints = false })
        for _, item in kept do
            if item.Attachment then
                print('attachment', item.Attachment == held, item.Constraint == hinge, item.AttachmentParent == made[1], item.ConstraintParent == made[1])
            elseif item.NoCollisionConstraint then
                print('apart', table.find(made, item.NoCollisionPart0) ~= nil, item.NoCollisionConstraintPart1 == other)
            elseif item.WeldConstraint then
                print('weld', item.WeldConstraintPart0 == made[2], item.WeldConstraintPart1 == other)
            end
        end",
        &[
            "attachment true true true true",
            "attachment false false false false",
            "weld true true",
            "apart true true",
            "apart true true",
        ],
    );
}

#[test]
fn meshes_are_swapped_in_place() {
    let world = World::real();
    let ball = Solid::ball().into_mesh().write();
    let store = Made::of(&world.model.borrow());
    store.take_wanted();
    world.run(&format!(
        "{SETUP}
        local wall = main:UnionAsync({{saw}})
        wall.Name = 'Wall'
        wall:SubstituteGeometry(main:SubtractAsync({{saw}}))
        print(wall.Name, wall.TriangleCount)
        print(pcall(wall.SubstituteGeometry, wall, main))
        local Assets = game:GetService('AssetService')
        local content = Content.fromAssetId(77)
        local it = Assets:CreateMeshPartAsync(content, {{CollisionFidelity = Enum.CollisionFidelity.Hull}})
        print(it.ClassName, it.MeshContent == content, it.MeshId, it.CollisionFidelity.Name, round(it.Size))
        local old = Instance.new('MeshPart') old.Size = Vector3.new(3, 3, 3)
        old:ApplyMesh(it)
        print(old.MeshId, round(old.Size), old.CollisionFidelity.Name, round(old.MeshSize))
        local cut = game:GetService('GeometryService'):SubtractAsync(old, {{saw}})
        print(cut[1].ClassName, cut[1].MeshContent.SourceType.Name, cut[1].MeshContent.Uri)
        print(pcall(Assets.CreateMeshPartAsync, Assets, Content.fromAssetId(78)))
        local look = Assets:CreateSurfaceAppearanceAsync({{ColorMap = Content.fromAssetId(5)}})
        print(look.ClassName, look.ColorMap)"
    ));
    world.steps(2);
    assert_eq!(world.lines().len(), 2);
    assert!(store.is_awaited("rbxassetid://77"));
    store.give("rbxassetid://77", Ok(ball.into()));
    world.steps(3);
    store.give("rbxassetid://78", Err("it is not in the pack".to_owned()));
    world.steps(3);
    world.assert_no_errors();
    assert_eq!(
        world.lines(),
        [
            "Wall 24",
            "false the source has to be a PartOperation",
            "MeshPart true rbxassetid://77 Hull 1 1 1",
            "rbxassetid://77 3 3 3 Hull 1 1 1",
            "MeshPart Opaque nil",
            "false the mesh rbxassetid://78 is not here: it is not in the pack",
            "SurfaceAppearance rbxassetid://5",
        ]
    );
}

#[test]
fn a_mesh_nothing_fetches_is_not_waited_for_without_end() {
    let world = World::real();
    world.run(
        "local Assets = game:GetService('AssetService')
        print(pcall(Assets.CreateMeshPartAsync, Assets, Content.fromAssetId(78)))",
    );
    world.steps(60 * 6);
    assert_eq!(
        world.lines(),
        ["false the meshes and images of the game cannot be read here"]
    );
}
