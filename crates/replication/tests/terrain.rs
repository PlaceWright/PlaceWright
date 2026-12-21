//! A terrain's voxels across the wire: the grid as it is now to a client that
//! joins, then only the chunks that changed.

#![allow(clippy::disallowed_methods)] // The test reads the place file; the crate does not.

use std::path::PathBuf;
use std::rc::Rc;

use placewright_core::{ClassDb, DataModel, InstanceId, Value};
use placewright_replication::terrain::{self, TERRAIN_BYTES_PER_MESSAGE, TERRAIN_BYTES_PER_TURN};
use placewright_replication::{ClientView, Mirror, NetId, Replicator, ToClient};
use placewright_terrain::{Grid, Material, Voxel, CHUNK};
use placewright_transport::{decode, encode};

fn classes() -> Rc<ClassDb> {
    Rc::new(placewright_classdata::class_db())
}

/// The terrain place, as a server holds it.
fn fixture() -> DataModel {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/places/04-terrain");
    let bytes = std::fs::read(folder.join("Terrain.rbxlx")).unwrap();
    placewright_place::load(&bytes, &classes()).unwrap()
}

/// A tree with a `Workspace` and a `Terrain` holding a grid.
fn generated(grid: &Grid) -> DataModel {
    let mut model = DataModel::new(classes());
    let workspace = model.create_service("Workspace").unwrap();
    let terrain = model.create_unchecked("Terrain").unwrap();
    model.set_parent(terrain, Some(workspace)).unwrap();
    let bytes: Rc<[u8]> = grid.encode().into();
    model
        .set_unchecked(terrain, "SmoothGrid", Value::Bytes(bytes))
        .unwrap();
    model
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

    /// One turn, as the game server takes it: what changed is gathered, the terrain's
    /// chunks found, and each client is sent its changes and then the chunks. Gives
    /// the terrain messages, as they crossed.
    fn turn(&mut self) -> Vec<ToClient> {
        let views = self.clients.iter_mut().map(|client| &mut client.view);
        self.replicator.gather(&mut self.model, views);
        let terrain: Vec<ToClient> = self
            .replicator
            .terrain(&self.model)
            .iter()
            .map(|message| decode(&encode(message).unwrap()).unwrap())
            .collect();
        for client in &mut self.clients {
            let changes = self.replicator.changes(&self.model, &mut client.view);
            for message in ToClient::batches(changes) {
                let ToClient::Changes { changes, .. } = decode(&encode(&message).unwrap()).unwrap()
                else {
                    panic!("not changes");
                };
                for change in changes {
                    client.mirror.apply(&mut client.model, change).unwrap();
                }
            }
            for message in &terrain {
                let ToClient::Terrain { terrain, chunks } = message else {
                    panic!("{message:?}");
                };
                assert!(client.mirror.apply_terrain(&client.model, *terrain, chunks));
            }
        }
        terrain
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
    let messages = replicator.terrain(&server.model);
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
