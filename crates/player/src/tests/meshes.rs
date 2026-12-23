//! Parts that collide as their meshes, in a running game, on both sides.

use placewright_client::MeshFeed;
use placewright_pack::{Kind, Loader, Location, MemoryFetch, PackBuilder, Side};
use placewright_testkit::meshes::troughs;
use placewright_testkit::unions;

use super::*;

/// A ball that falls into a trough lies in it, and one that falls on a trough that
/// collides as its box lies on it: near the player, whose client moves the ball, and
/// far away, where the server does.
#[test]
fn a_ball_lies_in_a_concave_mesh_and_on_its_box() {
    let mut place = place();
    let spots = [
        ("NearDefault", 0, [-12.0, 4.0, 16.0]),
        ("NearBox", 2, [12.0, 4.0, 16.0]),
        ("FarDefault", 0, [150.0, 4.0, 0.0]),
        ("FarBox", 2, [180.0, 4.0, 0.0]),
    ];
    for (name, fidelity, at) in spots {
        let part = placewright_testkit::world::anchored(
            &mut place,
            "MeshPart",
            name,
            CFrame::from_position(at),
            [8.0, 8.0, 8.0],
        );
        let mesh = Value::string("rbxassetid://1");
        place.set_unchecked(part, "MeshId", mesh).unwrap();
        let fidelity = Value::enum_item("CollisionFidelity", fidelity);
        place
            .set_unchecked(part, "CollisionFidelity", fidelity)
            .unwrap();
    }
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.server.set_meshes(MeshFeed::new(troughs(Side::Server)));
    pair.client.set_meshes(MeshFeed::new(troughs(Side::Client)));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    pair.server.run_source(
        "balls",
        r#"
        for _, name in { "NearDefault", "NearBox", "FarDefault", "FarBox" } do
            local ball = Instance.new("Part")
            ball.Name = name .. "Ball"
            ball.Shape = Enum.PartType.Ball
            ball.Size = Vector3.one * 3
            ball.Position = workspace[name].Position + Vector3.new(0, 7, 0)
            ball.Parent = workspace
        end
        "#,
    );
    pair.frames(150);
    pair.server_output.borrow_mut().clear();
    pair.server.run_source(
        "whose",
        "print(workspace.NearDefaultBall:GetNetworkOwner(), workspace.NearBoxBall:GetNetworkOwner(),
            workspace.FarDefaultBall:GetNetworkOwner(), workspace.FarBoxBall:GetNetworkOwner())",
    );
    assert_eq!(pair.server_printed(), ["Ada Ada nil nil"]);
    for (name, height) in [
        ("NearDefault", 3.5),
        ("NearBox", 9.5),
        ("FarDefault", 3.5),
        ("FarBox", 9.5),
    ] {
        for (side, model) in [
            ("server", pair.server.runtime().model()),
            ("client", pair.client.runtime.model()),
        ] {
            let model = model.borrow();
            let ball = find(&model, &format!("Workspace.{name}Ball")).unwrap();
            let at = model.read(ball).cframe("CFrame").unwrap().position[1];
            assert!((at - height).abs() < 0.4, "{name} on the {side}: {at}");
        }
    }
}

/// The client is told which mesh a union is, and a ball falls into the hole that was cut
/// from it, on both sides.
#[test]
fn a_ball_lies_in_what_was_cut_from_a_union() {
    let mut place = place();
    let at = CFrame::from_position([-12.0, 4.0, 16.0]);
    let world = placewright_testkit::world::anchored;
    let part = world(&mut place, "UnionOperation", "Trough", at, [8.0; 3]);
    let parts = Value::Bytes(unions::binary(unions::trough()).into());
    place.set_unchecked(part, "ChildData2", parts).unwrap();
    let made = placewright_place::make_unions(&mut place, &|_| None);
    assert!(made.boxes.is_empty(), "{:?}", made.boxes);
    let feed = |side: Side| {
        let mut pack = PackBuilder::new();
        for (id, mesh) in &made.meshes {
            pack.add(id, Kind::Mesh, mesh.clone());
        }
        let mut fetch = MemoryFetch::new();
        fetch.insert_folder("pack", pack.build("test", side.into()).unwrap().folder());
        MeshFeed::new(Loader::new(
            Box::new(fetch),
            Location::Folder("pack".to_owned()),
        ))
    };
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.server.set_meshes(feed(Side::Server));
    pair.client.set_meshes(feed(Side::Client));
    pair.join();
    pair.frames(10);
    pair.server.run_source(
        "ball",
        r#"
        local ball = Instance.new("Part")
        ball.Name = "Ball"
        ball.Shape = Enum.PartType.Ball
        ball.Size = Vector3.one * 3
        ball.Position = workspace.Trough.Position + Vector3.new(0, 7, 0)
        ball.Parent = workspace
        "#,
    );
    pair.frames(150);
    for model in [pair.server.runtime().model(), pair.client.runtime.model()] {
        let model = model.borrow();
        let union = find(&model, "Workspace.Trough").unwrap();
        let mesh = model.read(union).content("Content").unwrap();
        assert_eq!(*mesh, *made.meshes[0].0);
        let ball = find(&model, "Workspace.Ball").unwrap();
        let height = model.read(ball).cframe("CFrame").unwrap().position[1];
        // Its floor is two studs thick.
        assert!((height - 3.5).abs() < 0.4, "{height}");
    }
}
