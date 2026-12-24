//! What a script makes of parts as the game runs, in a running game, on both sides.

use placewright_client::MeshFeed;
use placewright_core::made::{mesh_of, split, Made};
use placewright_pack::Side;
use placewright_testkit::meshes::troughs;

use super::*;

fn joined() -> Pair {
    let mut pair = Pair::over(place(), |connection| Box::new(connection));
    pair.server.set_meshes(MeshFeed::new(troughs(Side::Server)));
    pair.client.set_meshes(MeshFeed::new(troughs(Side::Client)));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    pair
}

fn height(model: &DataModel, name: &str) -> f32 {
    let part = find(model, &format!("Workspace.{name}")).unwrap();
    model.read(part).cframe("CFrame").unwrap().position[1]
}

/// A trough cut as the game runs crosses to the client, and a ball lies in it on both
/// sides: one the client moves, and one the server does.
#[test]
fn a_ball_lies_in_what_a_script_cut() {
    let mut pair = joined();
    pair.server.run_source(
        "cut",
        r#"
        local Geometry = game:GetService("GeometryService")
        for name, at in { Near = Vector3.new(-12, 4, 16), Far = Vector3.new(150, 4, 0) } do
            local block = Instance.new("Part")
            block.Size, block.Position, block.Anchored = Vector3.one * 8, at, true
            local hole = Instance.new("Part")
            hole.Size, hole.Position = Vector3.new(4, 6, 9), at + Vector3.new(0, 1, 0)
            local trough = Geometry:SubtractAsync(block, { hole })[1]
            trough.Name = name
            trough.Parent = workspace
            local ball = Instance.new("Part")
            ball.Name = name .. "Ball"
            ball.Shape = Enum.PartType.Ball
            ball.Size = Vector3.one * 3
            ball.Position = at + Vector3.new(0, 7, 0)
            ball.Parent = workspace
        end
        "#,
    );
    pair.frames(150);
    for model in [pair.server.runtime().model(), pair.client.runtime.model()] {
        let model = model.borrow();
        for name in ["Near", "Far"] {
            let part = find(&model, &format!("Workspace.{name}")).unwrap();
            let mesh = mesh_of(model.read(part)).unwrap();
            assert!(Made::of(&model).file(&mesh).is_some());
            let height = height(&model, &format!("{name}Ball"));
            assert!((height - 3.5).abs() < 0.4, "{name}: {height}");
        }
    }
}

/// The two halves of a cut beam keep its frame, and each falls and is hit where it is.
#[test]
fn the_halves_of_a_part_fall_from_where_they_are() {
    let mut pair = joined();
    pair.server.run_source(
        "halves",
        r#"
        local Geometry = game:GetService("GeometryService")
        local beam = Instance.new("Part")
        beam.Size, beam.Position = Vector3.new(12, 2, 2), Vector3.new(150, 11, 0)
        local saw = Instance.new("Part")
        saw.Size, saw.Position = Vector3.new(2, 4, 4), beam.Position
        local table_ = Instance.new("Part")
        table_.Size, table_.Position, table_.Anchored = Vector3.new(6, 6, 6), Vector3.new(146, 3, 0), true
        table_.Parent = workspace
        for index, half in Geometry:SubtractAsync(beam, { saw }) do
            half.Name = if half.ExtentsCFrame.X < 150 then "Left" else "Right"
            half.Parent = workspace
        end
        for _, box in Geometry:SubtractAsync(beam, { saw }, { CollisionFidelity = Enum.CollisionFidelity.Box }) do
            box.CFrame = beam.CFrame + Vector3.new(0, 0, 40)
            box.Name = if box.ExtentsCFrame.X < 150 then "LeftBox" else "RightBox"
            box.Anchored = true
            box.Parent = workspace
        end
        "#,
    );
    pair.frames(150);
    // The left one lies on the table, the right one on the ground.
    for model in [pair.server.runtime().model(), pair.client.runtime.model()] {
        let model = model.borrow();
        let (left, right) = (height(&model, "Left"), height(&model, "Right"));
        assert!((left - 7.0).abs() < 0.2, "{left}");
        assert!((right - 1.0).abs() < 0.2, "{right}");
    }
    pair.server_output.borrow_mut().clear();
    pair.server.run_source(
        "rays",
        r#"
        for _, at in { Vector3.new(146.5, 20, 0), Vector3.new(150, 20, 0), Vector3.new(153.5, 20, 0),
            Vector3.new(146.5, 20, 40), Vector3.new(150, 20, 40), Vector3.new(153.5, 20, 40) } do
            local hit = workspace:Raycast(at, Vector3.new(0, -19, 0))
            print(hit and hit.Instance.Name)
        end
        print(math.round(workspace.Left.CenterOfMass.X * 10) / 10, workspace.Left.Mass > 10)
        "#,
    );
    assert_eq!(
        pair.server_printed(),
        [
            "Left",
            "nil",
            "Right",
            "LeftBox",
            "nil",
            "RightBox",
            "-3.5 true"
        ]
    );
}

/// A client is told to forget what the server let go of.
#[test]
fn a_mesh_no_part_has_is_forgotten() {
    let mut pair = joined();
    pair.server.run_source(
        "once",
        r#"
        local part = Instance.new("Part")
        local union = part:UnionAsync({})
        union.Name = "Once"
        union.Parent = workspace
        "#,
    );
    pair.frames(10);
    let name = {
        let model = pair.client.runtime.model().borrow();
        let part = find(&model, "Workspace.Once").unwrap();
        let mesh = mesh_of(model.read(part)).unwrap();
        split(&mesh).0.to_owned()
    };
    let has = |pair: &Pair| {
        let model = pair.client.runtime.model().borrow();
        let made = Made::of(&model);
        made.file(&name).is_some()
    };
    assert!(has(&pair));
    Made::of(&pair.server.runtime().model().borrow()).remove(&name);
    pair.frames(10);
    assert!(!has(&pair));
}

/// A mesh a script on the server edits stays there; what it makes content of crosses.
#[test]
fn an_edited_mesh_stays_on_its_side() {
    let mut pair = joined();
    pair.server.run_source(
        "edit",
        r#"
        local Assets = game:GetService("AssetService")
        local mesh = Assets:CreateEditableMesh()
        local a, b = mesh:AddVertex(Vector3.zero), mesh:AddVertex(Vector3.xAxis)
        local c, d = mesh:AddVertex(Vector3.yAxis), mesh:AddVertex(Vector3.zAxis)
        for _, face in { { a, c, b }, { a, b, d }, { b, c, d }, { a, d, c } } do
            mesh:AddFace(table.unpack(face))
        end
        local _, kept = Assets:CreateDataModelContentAsync(Content.fromObject(mesh))
        for name, content in { Edited = Content.fromObject(mesh), Kept = kept } do
            local part = Assets:CreateMeshPartAsync(content)
            part.Name, part.Anchored, part.Parent = name, true, workspace
        end
        "#,
    );
    pair.frames(10);
    let model = pair.client.runtime.model().borrow();
    let mesh = |name: &str| {
        let part = find(&model, &format!("Workspace.{name}")).unwrap();
        mesh_of(model.read(part))
    };
    assert_eq!(mesh("Edited"), None);
    assert!(Made::of(&model).file(&mesh("Kept").unwrap()).is_some());
}
