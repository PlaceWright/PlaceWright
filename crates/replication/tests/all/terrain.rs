//! A terrain's voxels across the wire: the grid as it is now to a client that
//! joins, then only the chunks that changed.

use std::rc::Rc;

use std::collections::BTreeSet;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::terrain::{
    self, live, TERRAIN_BYTES_PER_MESSAGE, TERRAIN_BYTES_PER_TURN,
};
use placewright_replication::{ClientView, Mirror, NetId, Replicator, ToClient};
use placewright_terrain::far::FAR_BYTE;
use placewright_terrain::{Grid, Material, Voxel, CHUNK, CHUNK_STUDS};
use placewright_testkit::places::{self, classes};
use placewright_transport::{decode, encode};

/// The terrain place, as a server holds it, with streaming turned off so that every
/// client is sent all of it.
fn fixture() -> DataModel {
    let mut model = places::load(places::TERRAIN);
    let workspace = model.service("Workspace").unwrap();
    model
        .set_unchecked(workspace, "StreamingEnabled", Value::Bool(false))
        .unwrap();
    model
}

/// A tree with a `Workspace` and a `Terrain` holding a grid, which does not stream.
fn generated(grid: &Grid) -> DataModel {
    let mut model = DataModel::new(classes());
    let workspace = model.create_service("Workspace").unwrap();
    model
        .set_unchecked(workspace, "StreamingEnabled", Value::Bool(false))
        .unwrap();
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    let bytes: Rc<[u8]> = grid.encode().into();
    model
        .set_unchecked(terrain, "SmoothGrid", Value::Bytes(bytes))
        .unwrap();
    model
}

/// Makes a tree stream, with Roblox's default radii and an item of
/// `StreamOutBehavior`.
fn stream(model: &mut DataModel, out: &str) {
    let workspace = model.service("Workspace").unwrap();
    let item = model
        .class_db()
        .enum_item("StreamOutBehavior", out)
        .unwrap()
        .value;
    let mut set = |name: &str, value: Value| model.set_unchecked(workspace, name, value).unwrap();
    set("StreamingEnabled", Value::Bool(true));
    set("StreamingMinRadius", Value::Int(64));
    set("StreamingTargetRadius", Value::Int(1024));
    set(
        "StreamOutBehavior",
        Value::enum_item("StreamOutBehavior", item),
    );
}

fn terrain_of(model: &DataModel) -> InstanceId {
    let workspace = model.service("Workspace").unwrap();
    model
        .find_first_child_of_class(workspace, "Terrain")
        .unwrap()
        .unwrap()
}

/// The terrain's live grid, brought up to date with its property.
fn grid(model: &DataModel) -> Grid {
    let live = terrain::live(model, terrain_of(model)).unwrap();
    let grid = live.borrow().grid().clone();
    grid
}

/// Writes to the server's live grid, as a script does.
fn write(model: &DataModel, each: impl FnOnce(&mut Grid)) {
    let live = terrain::live(model, terrain_of(model)).unwrap();
    each(live.borrow_mut().grid_mut());
}

/// A server and the clients it tells.
struct Server {
    model: DataModel,
    replicator: Replicator,
    clients: Vec<Client>,
    /// The server's clock, a 60th of a second a turn.
    now: f64,
}

struct Client {
    view: ClientView,
    mirror: Mirror,
    model: DataModel,
}

impl Server {
    fn new(model: DataModel) -> Server {
        let mut model = model;
        let mut replicator = Replicator::attach(&mut model);
        replicator.set_other_coder(placewright_classdata::wire::encode_other);
        Server {
            model,
            replicator,
            clients: Vec::new(),
            now: 0.0,
        }
    }

    fn join(&mut self) -> usize {
        let mut mirror = Mirror::new();
        mirror.set_other_coder(placewright_classdata::wire::decode_other);
        self.clients.push(Client {
            view: ClientView::new(),
            mirror,
            model: DataModel::new(classes()),
        });
        self.clients.len() - 1
    }

    /// A client whose player's `ReplicationFocus` is a part at a point, so that a
    /// streaming place streams around it. Gives the client and the part.
    fn join_at(&mut self, at: [f32; 3]) -> (usize, InstanceId) {
        let players = match self.model.service("Players") {
            Some(players) => players,
            None => self.model.create_service("Players").unwrap(),
        };
        let player = self.model.create_unchecked("Player").unwrap();
        self.model.set_parent(player, Some(players)).unwrap();
        let workspace = self.model.service("Workspace").unwrap();
        let part = self.model.create_unchecked("Part").unwrap();
        self.model.set_parent(part, Some(workspace)).unwrap();
        self.put(part, at);
        self.model
            .set_unchecked(player, "ReplicationFocus", Value::Instance(Some(part)))
            .unwrap();
        let index = self.join();
        self.clients[index].view.set_player(player);
        (index, part)
    }

    fn put(&mut self, part: InstanceId, at: [f32; 3]) {
        self.model
            .set_unchecked(part, "CFrame", Value::CFrame(CFrame::from_position(at)))
            .unwrap();
    }

    /// One turn, as the game server takes it: what changed is gathered, the terrain's
    /// chunks found, and each client is sent its changes and then its chunks. Gives
    /// the terrain messages of every client, as they crossed.
    fn turn(&mut self) -> Vec<ToClient> {
        self.turn_each().concat()
    }

    /// One turn, giving each client's terrain messages.
    fn turn_each(&mut self) -> Vec<Vec<ToClient>> {
        self.turn_measured().into_iter().map(|(_, t)| t).collect()
    }

    /// One turn, giving for each client the bytes of its changes on the wire and its
    /// terrain messages.
    fn turn_measured(&mut self) -> Vec<(usize, Vec<ToClient>)> {
        self.now += 1.0 / 60.0;
        let views = self.clients.iter_mut().map(|client| &mut client.view);
        self.replicator.gather(&mut self.model, views);
        self.replicator.terrain(&self.model);
        let mut each = Vec::new();
        for client in &mut self.clients {
            let changes = self.replicator.changes(&self.model, &mut client.view);
            let mut change_bytes = 0;
            for message in ToClient::batches(changes) {
                let frame = encode(&message).unwrap();
                change_bytes += frame.len();
                let ToClient::Changes { changes, .. } = decode(&frame).unwrap() else {
                    panic!("not changes");
                };
                for change in changes {
                    client.mirror.apply(&mut client.model, change).unwrap();
                }
            }
            let terrain: Vec<ToClient> = self
                .replicator
                .terrain_for(&self.model, &mut client.view, self.now)
                .iter()
                .map(|message| decode(&encode(message).unwrap()).unwrap())
                .collect();
            for message in &terrain {
                let ToClient::Terrain { terrain, chunks } = message else {
                    panic!("{message:?}");
                };
                assert!(client.mirror.apply_terrain(&client.model, *terrain, chunks));
            }
            each.push((change_bytes, terrain));
        }
        each
    }

    fn client_grid(&self, index: usize) -> Grid {
        grid(&self.clients[index].model)
    }
}

/// The bytes of chunks the messages carry.
fn chunk_bytes(messages: &[ToClient]) -> usize {
    messages
        .iter()
        .map(|message| match message {
            ToClient::Terrain { chunks, .. } => chunks.len(),
            other => panic!("{other:?}"),
        })
        .sum()
}

/// The bytes the messages take on the wire, as frames.
fn wire_bytes(messages: &[ToClient]) -> usize {
    messages
        .iter()
        .map(|message| encode(message).unwrap().len())
        .sum()
}

#[test]
fn a_write_on_the_server_reaches_a_client_as_the_chunks_it_changed() {
    let mut server = Server::new(fixture());
    let whole = grid(&server.model).encode().len();
    server.join();
    assert!(server.turn().is_empty());
    assert_eq!(server.client_grid(0), grid(&server.model));

    // Nothing written, nothing sent.
    assert!(server.turn().is_empty());

    // One voxel, made another material.
    write(&server.model, |grid| {
        let was = grid.voxel([3, -2, 5]);
        let material = if was.material == Material(5) { 6 } else { 5 };
        grid.set([3, -2, 5], Voxel::full(Material(material)));
    });
    let one = server.turn();
    assert_eq!(one.len(), 1);
    assert_eq!(server.client_grid(0), grid(&server.model));
    let one_voxel = wire_bytes(&one);

    // A box of 10 voxels a side, across a chunk's corner.
    write(&server.model, |grid| {
        grid.fill([27, -5, 27], [36, 4, 36], Voxel::full(Material(5)));
    });
    let filled = server.turn();
    assert_eq!(server.client_grid(0), grid(&server.model));
    let a_box = wire_bytes(&filled);

    eprintln!(
        "the whole grid: {whole} bytes; one voxel: {one_voxel} bytes on the wire; \
         a 10x10x10 fill: {a_box} bytes on the wire in {} messages",
        filled.len()
    );
    assert!(one_voxel * 4 < whole, "{one_voxel} of {whole}");
    assert!(a_box * 2 < whole, "{a_box} of {whole}");

    // The property is as it was: the live grid is the truth.
    let terrain = terrain_of(&server.model);
    let Ok(Value::Bytes(stored)) = server.model.get(terrain, "SmoothGrid") else {
        panic!("no SmoothGrid");
    };
    assert_ne!(Grid::decode(&stored).unwrap(), grid(&server.model));
}

#[test]
fn a_client_that_joins_after_writes_gets_them() {
    let mut server = Server::new(fixture());
    let first = server.join();
    server.turn();
    write(&server.model, |grid| {
        grid.fill([-40, -10, -40], [40, 0, 40], Voxel::EMPTY);
        grid.set([0, 20, 0], Voxel::full(Material::GRASS));
    });
    // Before the first client has had all of it, another joins.
    let messages = server.turn();
    assert!(!messages.is_empty());
    let later = server.join();
    server.turn();
    assert_eq!(server.client_grid(later), grid(&server.model));
    while !server.turn().is_empty() {}
    assert_eq!(server.client_grid(first), grid(&server.model));
}

/// Voxels that differ from their neighbours, so a chunk of them holds many runs.
fn busy(seed: u32) -> impl FnMut([i32; 3], Voxel) -> Voxel {
    move |at, _| {
        let hash = (at[0] as u32).wrapping_mul(73_856_093)
            ^ (at[1] as u32).wrapping_mul(19_349_663)
            ^ (at[2] as u32).wrapping_mul(83_492_791)
            ^ seed;
        let hash = hash.wrapping_mul(2_654_435_761) >> 24;
        if hash.is_multiple_of(3) {
            Voxel::EMPTY
        } else {
            Voxel {
                material: Material(2 + (hash % 21) as u8),
                solid: hash as u8 | 1,
                liquid: 0,
            }
        }
    }
}

#[test]
fn many_chunks_changed_at_once_drain_over_several_turns() {
    let mut server = Server::new(generated(&Grid::new()));
    server.join();
    server.turn();
    let side = CHUNK;
    let (low, high) = ([0, 0, 0], [6 * side - 1, side / 2, 6 * side - 1]);
    write(&server.model, |grid| grid.edit(low, high, busy(1)));
    let whole = grid(&server.model).encode().len();
    assert!(whole > 4 * TERRAIN_BYTES_PER_TURN, "{whole}");

    let mut turns = 0;
    let mut sent = 0;
    loop {
        let messages = server.turn();
        if messages.is_empty() {
            break;
        }
        turns += 1;
        // The first turn's chunks change again before most of them are sent: each
        // is still sent once, as it is when sent.
        if turns == 1 {
            write(&server.model, |grid| grid.edit(low, high, busy(2)));
        }
        let largest = messages
            .iter()
            .map(|message| chunk_bytes(std::slice::from_ref(message)))
            .max()
            .unwrap();
        for message in &messages {
            let ToClient::Terrain { chunks, .. } = message else {
                panic!();
            };
            let one_chunk = Grid::decode(chunks).unwrap().chunk_count() <= 1;
            assert!(chunks.len() <= TERRAIN_BYTES_PER_MESSAGE || one_chunk);
        }
        let bytes = chunk_bytes(&messages);
        assert!(
            bytes <= TERRAIN_BYTES_PER_TURN + largest,
            "{bytes} in a turn"
        );
        sent += bytes;
        assert!(turns < 1000);
    }
    assert!(turns > 2, "{turns} turns");
    assert_eq!(server.client_grid(0), grid(&server.model));
    // Each chunk crossed about once, not once for each write.
    assert!(sent < 2 * whole, "{sent} sent for a grid of {whole}");
}

#[test]
fn chunks_that_do_not_read_or_name_no_terrain_are_dropped() {
    let mut server = Server::new(fixture());
    server.join();
    server.turn();
    write(&server.model, |grid| {
        grid.fill([0, 0, 0], [3, 3, 3], Voxel::full(Material::GRASS));
    });
    let replicator = &mut server.replicator;
    replicator.terrain(&server.model);
    let messages = replicator.terrain_for(&server.model, &mut server.clients[0].view, 0.0);
    let ToClient::Terrain { terrain, chunks } = &messages[0] else {
        panic!();
    };
    let client = &server.clients[0];
    let before = grid(&client.model);

    let mut bad = chunks.clone();
    bad.truncate(bad.len() - 3);
    assert!(!client.mirror.apply_terrain(&client.model, *terrain, &bad));
    assert!(!client
        .mirror
        .apply_terrain(&client.model, *terrain, &[9, 9, 9]));
    assert!(!client
        .mirror
        .apply_terrain(&client.model, NetId(u64::MAX), chunks));
    // A name the client knows that is no terrain.
    let workspace = client.model.service("Workspace").unwrap();
    let not_terrain = client.mirror.name(workspace).unwrap();
    assert!(!client
        .mirror
        .apply_terrain(&client.model, not_terrain, chunks));
    assert_eq!(grid(&client.model), before);

    assert!(client.mirror.apply_terrain(&client.model, *terrain, chunks));
    assert_eq!(grid(&client.model), grid(&server.model));
}

#[test]
fn a_new_smooth_grid_still_crosses_whole() {
    let mut server = Server::new(fixture());
    server.join();
    server.turn();
    // A write not yet sent, then a whole new value, which replaces it.
    write(&server.model, |grid| {
        grid.set([1, 1, 1], Voxel::full(Material::GRASS));
    });
    let mut other = Grid::new();
    other.fill([0, 0, 0], [40, 3, 40], Voxel::full(Material(4)));
    let terrain = terrain_of(&server.model);
    let bytes: Rc<[u8]> = other.encode().into();
    server
        .model
        .set(terrain, "SmoothGrid", Value::Bytes(bytes))
        .unwrap();
    assert!(server.turn().is_empty());
    assert_eq!(grid(&server.model), other);
    assert_eq!(server.client_grid(0), other);

    // Writes after it cross as chunks again.
    write(&server.model, |grid| {
        grid.set([1, 1, 1], Voxel::EMPTY);
    });
    assert_eq!(server.turn().len(), 1);
    assert_eq!(server.client_grid(0), grid(&server.model));
}

#[test]
fn a_terrain_never_written_to_crosses_as_its_own_bytes() {
    let smooth_grid = |model: &DataModel| model.get(terrain_of(model), "SmoothGrid").unwrap();
    let mut server = Server::new(fixture());
    server.join();
    server.turn();
    assert_eq!(
        smooth_grid(&server.clients[0].model),
        smooth_grid(&server.model)
    );

    // Once written, the grid as it is now.
    write(&server.model, |grid| grid.clear());
    server.turn();
    let later = server.join();
    server.turn();
    assert_ne!(
        smooth_grid(&server.clients[later].model),
        smooth_grid(&server.model)
    );
    assert!(server.client_grid(later).is_empty());
}

// ----- Streaming -----

/// A slab of grass 4 voxels deep with its top at the origin, `side` chunks a side
/// and centred on it.
fn slab(side: i32) -> Grid {
    let mut grid = Grid::new();
    let half = side * CHUNK / 2;
    grid.fill(
        [-half, -4, -half],
        [half - 1, -1, half - 1],
        Voxel::full(Material::GRASS),
    );
    grid
}

/// Rolling ground of grass and rock as deep as a chunk, `side` chunks a side and
/// centred on the origin: its height changes every voxel, so each chunk is about as
/// many bytes as one of a real place's ground.
fn hills(side: i32) -> Grid {
    let mut grid = Grid::new();
    let half = side * CHUNK / 2;
    grid.edit(
        [-half, -CHUNK, -half],
        [half - 1, -1, half - 1],
        |[x, y, z], _| {
            let wave = ((x as f32 * 0.21).sin() + (z as f32 * 0.17).cos()) * 6.0;
            let top = -16 + wave as i32 + (x * 7 + z * 13).rem_euclid(3);
            if y < top - 4 {
                Voxel::full(Material(6))
            } else if y < top {
                Voxel::full(Material::GRASS)
            } else {
                Voxel::EMPTY
            }
        },
    );
    grid
}

/// The square of the distance from a point to a chunk's nearest point, in studs.
fn distance2(chunk: [i32; 3], point: [f32; 3]) -> f32 {
    (0..3)
        .map(|axis| {
            let low = chunk[axis] as f32 * CHUNK_STUDS;
            (point[axis].clamp(low, low + CHUNK_STUDS) - point[axis]).powi(2)
        })
        .sum()
}

/// The chunks of a grid within a radius of any of the points.
fn near(grid: &Grid, foci: &[[f32; 3]], radius: f32) -> BTreeSet<[i32; 3]> {
    grid.chunks()
        .map(|(at, _)| at)
        .filter(|at| foci.iter().any(|f| distance2(*at, *f) <= radius * radius))
        .collect()
}

/// The messages that hold voxels, not the gists of far chunks.
fn voxels(messages: &[ToClient]) -> Vec<&ToClient> {
    let near = |message: &&ToClient| matches!(message, ToClient::Terrain { chunks, .. } if chunks[0] != FAR_BYTE);
    messages.iter().filter(near).collect()
}

fn chunk_set(grid: &Grid) -> BTreeSet<[i32; 3]> {
    grid.chunks().map(|(at, _)| at).collect()
}

/// Turns until a turn sends a client no terrain, checking the cap on each. Gives the
/// bytes the client was sent, changes and terrain, on the wire.
fn drain(server: &mut Server, index: usize) -> usize {
    let mut bytes = 0;
    for _ in 0..10_000 {
        let mut each = server.turn_measured();
        let (changes, terrain) = each.swap_remove(index);
        bytes += changes + wire_bytes(&terrain);
        if terrain.is_empty() {
            return bytes;
        }
        let largest = terrain
            .iter()
            .map(|message| chunk_bytes(std::slice::from_ref(message)))
            .max()
            .unwrap();
        let sent = chunk_bytes(&terrain);
        assert!(sent <= TERRAIN_BYTES_PER_TURN + largest, "{sent} in a turn");
    }
    panic!("the terrain never stopped");
}

const MIN: f32 = 64.0;
const TARGET: f32 = 1024.0;

#[test]
fn a_joiner_to_a_streaming_place_gets_only_the_chunks_near_it() {
    let land = hills(32);
    let focus = [0.0, 5.0, 0.0];
    let joined = |streaming: bool| {
        let mut model = generated(&land);
        if streaming {
            stream(&mut model, "Opportunistic");
        }
        let mut server = Server::new(model);
        let (index, _) = server.join_at(focus);
        let mut each = server.turn_measured();
        let (first, terrain) = each.swap_remove(index);
        // What the snapshot held, apart from the chunks that followed it.
        let client = &server.clients[index].model;
        let Ok(Value::Bytes(told)) = client.get(terrain_of(client), "SmoothGrid") else {
            panic!("no SmoothGrid");
        };
        let at_join = chunk_set(&Grid::decode(&told).unwrap());
        let bytes = first + wire_bytes(&terrain) + drain(&mut server, index);
        (server, at_join, bytes)
    };

    let (server, at_join, streamed) = joined(true);
    // The snapshot holds what is within the least radius, and the rest of the range
    // follows.
    assert_eq!(at_join, near(&land, &[focus], MIN));
    let held = chunk_set(&server.client_grid(0));
    assert_eq!(held, near(&land, &[focus], TARGET));
    assert!(held.len() < land.chunk_count());
    assert_eq!(server.clients[0].view.terrain_chunks(), held.len());
    for at in &held {
        assert_eq!(server.client_grid(0).chunk(*at), land.chunk(*at));
    }

    let (server, at_join, whole) = joined(false);
    assert_eq!(at_join, chunk_set(&land));
    assert_eq!(server.client_grid(0), land);

    eprintln!(
        "a joiner to a terrain of {} chunks: {whole} bytes with streaming off, \
         {streamed} with it on ({} chunks within {TARGET} studs)",
        land.chunk_count(),
        held.len()
    );
    assert!(streamed * 3 < whole, "{streamed} of {whole}");
}

/// A client may ask for any place whose numbers are finite, however far away.
#[test]
fn a_place_asked_for_beyond_any_chunk_has_none_and_the_rest_streams_on() {
    let land = hills(4);
    let mut model = generated(&land);
    stream(&mut model, "Opportunistic");
    let mut server = Server::new(model);
    let focus = [0.0, 5.0, 0.0];
    let (index, _) = server.join_at(focus);
    for (number, far) in [[f32::MAX; 3], [f32::MIN; 3], [1e12, 0.0, -1e12]]
        .into_iter()
        .enumerate()
    {
        let view = &mut server.clients[index].view;
        view.stream_around_for_client(far, number as u32);
    }
    drain(&mut server, index);
    let held = chunk_set(&server.client_grid(index));
    assert_eq!(held, near(&land, &[focus], TARGET));
}

/// What a client draws of a chunk: its own voxels, or the chunk's gist.
fn draws(server: &Server, index: usize, chunk: [i32; 3]) -> &'static str {
    let model = &server.clients[index].model;
    let live = live(model, terrain_of(model)).unwrap();
    let live = live.borrow();
    match (live.grid().chunk(chunk), live.far().has(chunk)) {
        (Some(_), _) => "voxels",
        (None, true) => "gist",
        (None, false) => "nothing",
    }
}

#[test]
fn what_is_out_of_range_is_known_by_its_gist() {
    let land = slab(32);
    let mut model = generated(&land);
    stream(&mut model, "Opportunistic");
    let mut server = Server::new(model);
    let home = [-1900.0, 5.0, -1900.0];
    let (_, part) = server.join_at(home);
    let mut first = server.turn_measured();
    let mut bytes = wire_bytes(&first.swap_remove(0).1);
    bytes += drain(&mut server, 0);
    for (chunk, _) in land.chunks() {
        let near = distance2(chunk, home) <= TARGET * TARGET;
        assert_eq!(
            draws(&server, 0, chunk),
            if near { "voxels" } else { "gist" }
        );
    }
    let far: usize = land.chunk_count() - near(&land, &[home], TARGET).len();
    eprintln!(
        "{far} chunks out of range of {}, {bytes} bytes in all",
        land.chunk_count()
    );

    // Across the map what it left is drawn from its gist, and what it came to is not.
    let other = [1900.0, 5.0, 1900.0];
    server.put(part, other);
    while !server.turn().is_empty() {}
    for (chunk, _) in land.chunks() {
        let near = distance2(chunk, other) <= TARGET * TARGET;
        assert_eq!(
            draws(&server, 0, chunk),
            if near { "voxels" } else { "gist" }
        );
    }

    // Ground dug away is gone from afar, and nearby too, where it was once a gist.
    for chunk in [[-15, -1, -15], [14, -1, 14]] {
        let low = chunk.map(|c: i32| c * CHUNK);
        let high = low.map(|v| v + CHUNK - 1);
        write(&server.model, |grid| grid.fill(low, high, Voxel::EMPTY));
        while !server.turn().is_empty() {}
        assert_eq!(draws(&server, 0, chunk), "nothing");
    }

    // A new terrain lets go of the gists of the old.
    let terrain = terrain_of(&server.model);
    let small: Rc<[u8]> = slab(2).encode().into();
    server
        .model
        .set_unchecked(terrain, "SmoothGrid", Value::Bytes(small))
        .unwrap();
    server.put(part, home);
    while !server.turn().is_empty() {}
    assert_eq!(draws(&server, 0, [-1, -1, -1]), "gist");
    assert_eq!(draws(&server, 0, [-12, -1, -12]), "nothing");
}

#[test]
fn a_write_reaches_only_the_clients_in_range_of_it() {
    let mut model = generated(&slab(32));
    stream(&mut model, "LowMemory");
    let mut server = Server::new(model);
    let (here, _) = server.join_at([0.0, 5.0, 0.0]);
    let (there, far_part) = server.join_at([1800.0, 5.0, 1800.0]);
    while !server.turn().is_empty() {}

    write(&server.model, |grid| grid.set([2, -1, 2], Voxel::EMPTY));
    let each = server.turn_each();
    assert_eq!(each[here].len(), 1);
    // The other is told only what to draw it by from afar.
    assert!(voxels(&each[there]).is_empty());
    assert_eq!(each[there].len(), 1);
    let chunk = [0, -1, 0];
    assert_eq!(
        server.client_grid(here).chunk(chunk),
        grid(&server.model).chunk(chunk)
    );
    assert!(server.client_grid(there).chunk(chunk).is_none());

    // Come into range, it gets the chunk as it is now.
    server.put(far_part, [10.0, 5.0, 10.0]);
    while !server.turn().is_empty() {}
    assert_eq!(
        server.client_grid(there).chunk(chunk),
        grid(&server.model).chunk(chunk)
    );
}

/// A client walks across a large terrain from corner to corner; gives the server and
/// where the walk ended.
fn walk(out: &str) -> (Server, [f32; 3]) {
    let mut model = generated(&slab(32));
    stream(&mut model, out);
    let mut server = Server::new(model);
    let start = [-1900.0, 5.0, -1900.0];
    let (_, part) = server.join_at(start);
    server.turn();
    let mut at = start;
    for _ in 0..64 {
        at = [at[0] + 60.0, at[1], at[2] + 60.0];
        server.put(part, at);
        server.turn();
    }
    while !server.turn().is_empty() {}
    (server, at)
}

#[test]
fn a_client_walking_across_holds_the_chunks_in_range() {
    let (server, end) = walk("Opportunistic");
    let land = grid(&server.model);
    let in_range = near(&land, &[end], TARGET);
    assert_eq!(chunk_set(&server.client_grid(0)), in_range);
    assert_eq!(server.clients[0].view.terrain_chunks(), in_range.len());

    // Kept under `LowMemory`, for no client says it is short of memory.
    let (server, end) = walk("LowMemory");
    let held = chunk_set(&server.client_grid(0));
    let in_range = near(&land, &[end], TARGET);
    assert!(held.is_superset(&in_range));
    assert!(held.len() > in_range.len() * 3 / 2, "{}", held.len());
    assert_eq!(server.clients[0].view.terrain_chunks(), held.len());
}

#[test]
fn a_chunk_kept_out_of_range_is_brought_up_to_date_on_return() {
    let mut model = generated(&slab(32));
    stream(&mut model, "Default");
    let mut server = Server::new(model);
    let home = [0.0, 5.0, 0.0];
    let (_, part) = server.join_at(home);
    while !server.turn().is_empty() {}
    server.put(part, [1900.0, 5.0, 1900.0]);
    while !server.turn().is_empty() {}

    write(&server.model, |grid| grid.set([2, -1, 2], Voxel::EMPTY));
    assert!(voxels(&server.turn()).is_empty());
    let chunk = [0, -1, 0];
    assert_ne!(
        server.client_grid(0).chunk(chunk),
        grid(&server.model).chunk(chunk)
    );

    server.put(part, home);
    while !server.turn().is_empty() {}
    assert_eq!(
        server.client_grid(0).chunk(chunk),
        grid(&server.model).chunk(chunk)
    );
}

#[test]
fn a_client_with_no_focus_is_streamed_nothing_until_it_has_one() {
    let mut model = generated(&slab(8));
    stream(&mut model, "Opportunistic");
    let mut server = Server::new(model);
    let (_, part) = server.join_at([0.0, 5.0, 0.0]);
    let player = server.clients[0].view.player().unwrap();
    server
        .model
        .set_unchecked(player, "ReplicationFocus", Value::Instance(None))
        .unwrap();
    server.turn();
    while !server.turn().is_empty() {}
    assert!(server.client_grid(0).is_empty());

    server
        .model
        .set_unchecked(player, "ReplicationFocus", Value::Instance(Some(part)))
        .unwrap();
    while !server.turn().is_empty() {}
    let land = grid(&server.model);
    assert_eq!(
        chunk_set(&server.client_grid(0)),
        near(&land, &[[0.0, 5.0, 0.0]], TARGET)
    );
}

#[test]
fn a_request_to_stream_around_a_point_lasts_until_its_time() {
    let mut model = generated(&slab(32));
    stream(&mut model, "Opportunistic");
    let mut server = Server::new(model);
    let (_, _) = server.join_at([-1900.0, 5.0, -1900.0]);
    while !server.turn().is_empty() {}
    let far = [1900.0, 5.0, 1900.0];
    let corner = [14, -1, 14];
    assert!(server.client_grid(0).chunk(corner).is_none());

    let until = server.now + 1.0;
    server.clients[0].view.request_stream_around(far, until);
    while !server.turn().is_empty() {}
    assert!(server.client_grid(0).chunk(corner).is_some());

    while server.now <= until {
        server.turn();
    }
    while !server.turn().is_empty() {}
    assert!(server.client_grid(0).chunk(corner).is_none());
}
