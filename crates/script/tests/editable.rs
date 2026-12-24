//! `EditableMesh` as a script uses it. What each change comes to is tested in
//! `placewright-mesh`; here, what the methods take and give, and how a part shows it.

mod support;

use placewright_core::made::{edited, Made};
use placewright_core::InstanceId;
use support::World;

/// The cube of the public reference, with a normal of its own on each side.
const SETUP: &str = "
    local Assets = game:GetService('AssetService')
    local function round(v) return `{math.round(v.X * 100) / 100} {math.round(v.Y * 100) / 100} {math.round(v.Z * 100) / 100}` end
    local function cube(size)
        local mesh = Assets:CreateEditableMesh()
        local v = {}
        for n = 0, 7 do
            v[n] = mesh:AddVertex(Vector3.new(n % 2, n // 2 % 2, n // 4) * size)
        end
        for _, side in {{4, 5, 7, 6}, {0, 2, 3, 1}, {0, 4, 6, 2}, {1, 3, 7, 5}, {0, 1, 5, 4}, {2, 6, 7, 3}} do
            local normal = mesh:AddNormal()
            local face = mesh:AddFace(v[side[1]], v[side[2]], v[side[3]], v[side[4]])
            mesh:SetFaceNormals(face, {normal, normal, normal, normal})
        end
        mesh:RemoveUnused()
        return mesh, v
    end
    ";

fn ran(source: &str) -> World {
    let world = World::real();
    world.run(&format!("{SETUP}{source}"));
    world.steps(5);
    world.assert_no_errors();
    world
}

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    assert_eq!(ran(source).lines(), expected);
}

#[test]
fn a_mesh_is_made_and_asked_about() {
    prints(
        "local mesh, v = cube(2)
        print(mesh.ClassName, mesh.FixedSize, round(mesh:GetSize()), round(mesh:GetCenter()))
        print(#mesh:GetVertices(), #mesh:GetFaces(), #mesh:GetNormals(), #mesh:GetUVs(), #mesh:GetColors())
        local top = mesh:GetFaces()[6]
        print(round(mesh:GetNormal(mesh:GetFaceNormals(top)[1])), mesh:IdDebugString(top))
        print(mesh:GetColor(mesh:GetFaceColors(top)[1]) == Color3.new(1, 1, 1), mesh:GetUV(mesh:GetVertexFaceUV(v[2], top)))
        local face, at, shares, near = mesh:RaycastLocal(Vector3.new(0.5, 5, 1.5), Vector3.new(0, -20, 0))
        print(face == top, round(at), math.abs(shares.X + shares.Y + shares.Z - 1) < 1e-5, #near)
        print(mesh:RaycastLocal(Vector3.new(9, 5, 1), Vector3.new(0, -20, 0)))
        print(mesh:FindClosestVertex(Vector3.new(3, 3, 3)) == v[7], #mesh:FindVerticesWithinSphere(Vector3.zero, 2.1))
        print(#mesh:GetAdjacentFaces(top), #mesh:GetVertexNormals(v[0]), #mesh:GetVertexFaces(v[0]))
        mesh:Triangulate() print(#mesh:GetFaces())",
        &[
            "EditableMesh false 2 2 2 1 1 1",
            "8 6 6 8 8",
            "0 1 0 f6",
            "true 0, 0",
            "true 0.5 2 1.5 true 3",
            "nil",
            "true 4",
            "4 3 3",
            "12",
        ],
    );
}

#[test]
fn what_is_wrong_is_told() {
    prints(
        "local mesh, v = cube(1)
        print(pcall(mesh.AddFace, mesh, v[0], v[1]))
        print(pcall(mesh.GetPosition, mesh, mesh:GetFaces()[1]))
        print(pcall(mesh.SetPosition, mesh, v[0], 'up'))
        print(pcall(mesh.GetUV, mesh))
        mesh:Clear() print(#mesh:GetVertices(), round(mesh:GetSize()))
        print(pcall(function() return Assets:CreateMeshPartAsync(Content.fromObject(mesh)) end))
        print(pcall(function() return Assets:CreateMeshPartAsync(Content.fromObject(workspace)) end))",
        &[
            "false a face has three or four vertices",
            "false f1 is not an id of that kind",
            "false Unable to cast string to Vector3",
            "false Argument 1 missing or nil",
            "0 0 0 0",
            "false test:24: the mesh has no faces",
            "false test:25: the content has to be of an EditableMesh",
        ],
    );
}

#[test]
fn batches_do_what_the_single_methods_do() {
    prints(
        "local mesh = Assets:CreateEditableMesh()
        local Kind = Enum.MeshAttribute
        local v = mesh:BatchAdd(Kind.Vertex, {Vector3.zero, Vector3.xAxis, Vector3.one, Vector3.yAxis})
        local colors = mesh:BatchAdd(Kind.Color, {Color3.new(1, 0, 0), Color3.new(0, 1, 0)}, {1, 0.5})
        local faces = mesh:BatchAdd(Kind.Face, {{v[1], v[2], v[3]}, {v[1], v[3], v[4]}})
        mesh:BatchSetFaceAttributes(faces, {{colors[1], colors[1], colors[1]}, {colors[2], colors[2], colors[2]}})
        local corners = mesh:BatchGetVertexFaceAttributes(Kind.Color, {v[1], v[1]}, faces)
        print(corners[1] == colors[1], corners[2] == colors[2])
        local values, alphas = mesh:BatchGetValues(colors)
        print(values[2] == Color3.new(0, 1, 0), alphas[2])
        mesh:BatchSetValues(v, {Vector3.zero, Vector3.xAxis * 2, Vector3.one, Vector3.yAxis})
        print(mesh:BatchGetValues({v[2]})[1], select('#', mesh:BatchGetValues({v[2]})))
        print(#mesh:BatchGetVertexAttributes(Kind.Face, {v[1], v[2]})[1])
        print(pcall(mesh.BatchGetValues, mesh, {v[1], colors[1]}))
        print(pcall(mesh.BatchAdd, mesh, Kind.Face, {{v[1], v[2], v[4]}, {v[1], v[1], v[1]}}))
        mesh:BatchRemove({faces[1]}) print(#mesh:GetFaces())",
        &[
            "true true",
            "true 0.5",
            "2, 0, 0 1",
            "2",
            "false the ids must all be of one kind",
            "false a face has each of its vertices once",
            "1",
        ],
    );
}

#[test]
fn a_part_shows_the_mesh_as_it_changes_and_collides_as_it_was() {
    let world = ran("local mesh, v = cube(2)
        local part = Assets:CreateMeshPartAsync(Content.fromObject(mesh), {CollisionFidelity = Enum.CollisionFidelity.Hull})
        print(part.ClassName, part.Size, part.MeshSize, part.CollisionFidelity.Name)
        local content = part.MeshContent
        print(content.SourceType.Name, content.Object == mesh, content.Uri)
        part.Name = 'Shown' part.Parent = workspace
        task.wait()
        for n = 4, 7 do mesh:SetPosition(v[n], mesh:GetPosition(v[n]) + Vector3.new(0, 0, 3)) end
        print(part.Size, part.MeshSize, mesh:GetSize())
        part:ApplyMesh(Assets:CreateMeshPartAsync(Content.fromObject(mesh)))
        print(part.MeshSize, part.MeshContent.Object == mesh)");
    assert_eq!(
        world.lines(),
        [
            "MeshPart 2, 2, 2 2, 2, 2 Hull",
            "Object true nil",
            "2, 2, 2 2, 2, 2 2, 2, 5",
            "2, 2, 5 true",
        ]
    );
    let model = world.model.borrow();
    let part: InstanceId = model.instances_of("MeshPart").next().unwrap();
    let content = model.read(part).content("MeshContent").unwrap();
    let store = Made::of(&model);
    let live = edited(&content).unwrap().live;
    let size = |name: &str| {
        let mesh = placewright_mesh::read(&store.file(name).unwrap()).unwrap();
        let (low, high) = mesh.bounds();
        high[2] - low[2]
    };
    assert_eq!((size(&content), size(live)), (5.0, 5.0));
}

#[test]
fn a_mesh_is_copied_and_kept_as_content() {
    prints(
        "local mesh, v = cube(2)
        local result, content = Assets:CreateDataModelContentAsync(Content.fromObject(mesh))
        print(result.Name, content.SourceType.Name)
        mesh:SetPosition(v[7], Vector3.new(4, 4, 4))
        local back = Assets:CreateEditableMeshAsync(content)
        print(back.FixedSize, back:GetSize(), #back:GetFaces(), pcall(back.AddVertex, back, Vector3.zero))
        back:SetPosition(back:GetVertices()[1], Vector3.new(-1, 0, 0))
        local other = Assets:CreateEditableMeshAsync(Content.fromObject(mesh), {FixedSize = false})
        print(other.FixedSize, other:GetSize(), #other:GetFaces())
        other:AddVertex(Vector3.zero) print(#other:GetVertices(), #mesh:GetVertices())
        print(Assets:CreateMeshPartAsync(content).MeshSize)
        other:Destroy() print(pcall(other.GetFaces, other))",
        &[
            "Success Opaque",
            "true 2, 2, 2 12 false nothing can be added to or removed from a fixed-size mesh",
            "false 4, 4, 4 6",
            "9 8",
            "2, 2, 2",
            "false the EditableMesh has been destroyed",
        ],
    );
}

#[test]
fn a_skeleton_is_made() {
    prints(
        "local mesh, v = cube(1)
        local low = mesh:AddBone({Name = 'low', CFrame = CFrame.new(0, 0, 0)})
        local high = mesh:AddBone({Name = 'high', ParentId = low, CFrame = CFrame.new(0, 1, 0), Virtual = true})
        print(#mesh:GetBones(), mesh:GetBoneParent(high) == low, mesh:GetBoneParent(low))
        print(mesh:GetBoneCFrame(high).Position, mesh:GetBoneIsVirtual(high), mesh:GetBoneByName('low') == low)
        mesh:SetVertexBones(v[7], {low, high}) mesh:SetVertexBoneWeights(v[7], {0.25, 0.75})
        print(#mesh:GetVertexBones(v[7]), mesh:GetVertexBoneWeights(v[7])[2])
        mesh:RemoveBone(high) print(#mesh:GetVertexBones(v[7]), pcall(mesh.GetBoneName, mesh, high))",
        &[
            "2 true 0",
            "0, 1, 0 true true",
            "2 0.75",
            "1 false b2 is not a bone id of this mesh",
        ],
    );
}

#[test]
fn the_poses_of_a_face_are_set_and_read() {
    prints(
        "local mesh = cube(1)
        local Unit = Enum.FacsActionUnit
        local head = mesh:AddBone({Name = 'Head', ParentId = 0, CFrame = CFrame.identity, Virtual = false})
        local jaw = mesh:AddBone({Name = 'Jaw', ParentId = head, CFrame = CFrame.new(0, 1, 0), Virtual = true})
        local lip = mesh:AddBone({Name = 'Lip', ParentId = jaw, CFrame = CFrame.new(0, 2, 0), Virtual = true})
        mesh:SetFacsPose(Unit.JawDrop, {jaw}, {CFrame.new(0, -1, 0)})
        mesh:SetFacsBonePose(Unit.JawDrop, lip, CFrame.new(0, 0, 3))
        mesh:SetFacsBonePose(Unit.Pucker, lip, CFrame.new(0, 0, 4))
        mesh:SetFacsCorrectivePose({Unit.Pucker, Unit.JawDrop}, {lip}, {CFrame.new(0, 0, 5)})
        local bones, frames = mesh:GetFacsPose(Unit.JawDrop)
        print(#bones, bones[2] == lip, frames[1].Position, frames[2].Position)
        for _, unit in mesh:GetFacsPoses() do print(unit) end
        local pairs = mesh:GetFacsCorrectivePoses()
        print(#pairs, #pairs[1], pairs[1][1], pairs[1][2])
        print(select(2, mesh:GetFacsCorrectivePose({Unit.JawDrop, Unit.Pucker}))[1].Position)
        print(#mesh:GetFacsPose(Unit.TongueUp), #mesh:GetFacsPose(Unit.JawDrop))
        print(pcall(mesh.SetFacsPose, mesh, Unit.JawDrop, {jaw}, {}))
        print((pcall(mesh.SetFacsPose, mesh, Unit.JawDrop, {head}, {CFrame.identity})))
        print((pcall(mesh.SetFacsCorrectivePose, mesh, {Unit.JawDrop}, {jaw}, {CFrame.identity})))
        print((pcall(mesh.SetFacsCorrectivePose, mesh, {Unit.LeftCheekPuff, Unit.RightEyeClosed}, {jaw}, {CFrame.identity})))
        local copy = Assets:CreateEditableMeshAsync(Content.fromObject(mesh))
        print(#copy:GetFacsPoses())
        mesh:Clear() print(#mesh:GetFacsPoses(), #mesh:GetFacsCorrectivePoses())",
        &[
            "2 true 0, -1, 0 0, 0, 3",
            "Enum.FacsActionUnit.Pucker",
            "Enum.FacsActionUnit.JawDrop",
            "1 2 Enum.FacsActionUnit.Pucker Enum.FacsActionUnit.JawDrop",
            "0, 0, 5",
            "0 2",
            "false the arrays must be of the same length",
            "false",
            "false",
            "false",
            "2",
            "0 0",
        ],
    );
}

/// The numbers a face is told its controls by are those of the enum, and each is a
/// property of `FaceControls`.
#[test]
fn a_face_is_moved_by_every_unit_there_is() {
    let world = World::real();
    let model = world.runtime.model();
    let model = model.borrow();
    let db = model.class_db();
    for (number, name) in placewright_mesh::FACE_CONTROLS.iter().enumerate() {
        let item = db.enum_item("FacsActionUnit", *name).unwrap();
        assert_eq!(item.value as usize, number, "{name}");
        assert!(db.property("FaceControls", name).is_some(), "{name}");
    }
    let after = placewright_mesh::FACE_CONTROLS.len() as u32;
    assert!(db.enum_item("FacsActionUnit", after).is_none());
}
