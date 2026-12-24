//! Terrain on its way to a client, and its body built there.

use super::*;

/// The terrain reaches a client whole: its grid, its colours and its water, so the
/// client draws the same terrain as the server holds.
#[test]
fn the_client_draws_the_terrain_from_replicated_data_alone() {
    let mut place = places::load(TERRAIN);
    // The place streams, which sends only the terrain near the player; here the
    // whole of it is to cross.
    let workspace = place.service("Workspace").unwrap();
    place
        .set_unchecked(workspace, "StreamingEnabled", Value::Bool(false))
        .unwrap();
    let (server, client) = joined(place);

    let theirs = server.runtime().model().borrow();
    let ours = client.runtime.model().borrow();
    let (server_terrain, client_terrain) = (places::terrain(&theirs), places::terrain(&ours));
    assert_eq!(
        ours.get(client_terrain, "SmoothGrid").unwrap(),
        theirs.get(server_terrain, "SmoothGrid").unwrap()
    );
    assert!(matches!(
        ours.get(client_terrain, "MaterialColors"),
        Ok(Value::Other(_))
    ));
    drop((theirs, ours));
    // Each side's camera looks from one place, so both mesh each chunk in as much
    // detail.
    for runtime in [server.runtime(), &client.runtime] {
        let mut model = runtime.model().borrow_mut();
        let workspace = model.service("Workspace").unwrap();
        if let Ok(Value::Instance(Some(camera))) = model.get(workspace, "CurrentCamera") {
            let origin = Value::CFrame(CFrame::from_position([0.0; 3]));
            model.set(camera, "CFrame", origin).unwrap();
        }
    }
    let theirs = server.runtime().model().borrow();
    let ours = client.runtime.model().borrow();
    let drawn = placewright_scene::TerrainCache::new().read(&ours).unwrap();
    let held = placewright_scene::TerrainCache::new()
        .read(&theirs)
        .unwrap();
    assert_eq!(drawn.mesh.triangles(), held.mesh.triangles());
    assert_eq!(drawn.materials, held.materials);
    assert_eq!(drawn.water, held.water);
}

/// The terrain place streams: its client ends up with the chunks near the spawn
/// alone, and they are the server's.
#[test]
fn a_streaming_place_sends_its_client_the_terrain_near_it() {
    let place = places::load(TERRAIN);
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    for _ in 0..40 {
        server.pump_steps(0);
        client.receive().unwrap();
    }

    let grid = |model: &DataModel| {
        let workspace = model.service("Workspace").unwrap();
        let terrain = model
            .find_first_child_of_class(workspace, "Terrain")
            .unwrap()
            .unwrap();
        let live = placewright_replication::terrain::live(model, terrain).unwrap();
        let grid = live.borrow().grid().clone();
        grid
    };
    let theirs = grid(&server.runtime().model().borrow());
    let ours = grid(&client.runtime.model().borrow());
    assert!(ours.chunk_count() > 0);
    assert!(ours.chunk_count() < theirs.chunk_count());
    for (at, chunk) in ours.chunks() {
        assert_eq!(theirs.chunk(at), Some(chunk));
    }
}

/// A client whose host builds the terrain's body a little each frame runs no steps
/// until it is built whole, and then runs them; a budget holds each frame's share.
#[test]
fn a_client_builds_its_terrain_under_a_budget_and_steps_once_it_is_built() {
    let mut place = places::load(TERRAIN);
    let workspace = place.service("Workspace").unwrap();
    place
        .set_unchecked(workspace, "StreamingEnabled", Value::Bool(false))
        .unwrap();
    let (_server, mut client) = joined(place);
    // Until the host builds, the steps would: nothing is held.
    assert!(!client.holds_steps());

    // Each frame's budget is a share of chunks.
    const SHARE: usize = 16;
    let build = |client: &mut Client| {
        let mut left = SHARE;
        client.build_terrain(&mut || {
            let more = left > 0;
            left = left.saturating_sub(1);
            more
        })
    };
    let all = build(&mut client) + SHARE;
    let mut frames = 0;
    assert!(all > 4 * SHARE, "{all}");
    let time = client.runtime.time();
    loop {
        frames += 1;
        assert!(client.holds_steps());
        client.frame(3, 0.05).unwrap();
        assert_eq!(client.runtime.time(), time, "a held frame runs no steps");
        let waiting = build(&mut client);
        assert_eq!(waiting, all.saturating_sub((frames + 1) * SHARE));
        if waiting == 0 {
            break;
        }
    }
    assert_eq!(frames + 1, all.div_ceil(SHARE));
    assert!(!client.holds_steps());
    client.frame(3, 0.05).unwrap();
    assert!(client.runtime.time() > time);
}

/// An explosion on the server digs the ground both sides stand on.
#[test]
fn a_crater_the_server_digs_reaches_the_client() {
    let mut place = places::load(TERRAIN);
    let workspace = place.service("Workspace").unwrap();
    place
        .set_unchecked(workspace, "StreamingEnabled", Value::Bool(false))
        .unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    let ground = r#"
        local hit = workspace:Raycast(Vector3.new(300, 60, 300), Vector3.new(0, -200, 0))
        print(math.round(hit.Position.Y))
    "#;
    let both = |pair: &mut Pair| {
        pair.server_output.borrow_mut().clear();
        pair.output.borrow_mut().clear();
        pair.server.run_source("ground", ground);
        pair.client.runtime.run_source("ground", ground);
        [pair.server_printed().join(""), pair.printed().join("")]
    };
    assert_eq!(both(&mut pair), ["10", "10"]);
    pair.server.run_source(
        "blast",
        r#"
        local blast = Instance.new("Explosion")
        blast.Position, blast.BlastRadius = Vector3.new(300, 10, 300), 8
        blast.Parent = workspace
        "#,
    );
    pair.frames(60);
    let [theirs, ours] = both(&mut pair);
    let deep: f32 = theirs.parse().unwrap();
    assert!((1.0..=4.0).contains(&deep), "{deep}");
    assert_eq!(theirs, ours);
}
