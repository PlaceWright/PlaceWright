//! A game server and a client in one process, with only a loopback connection
//! between them.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use placewright_core::humanoid::ROOT_PART_NAME;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_roles::{
    GameId, InProcessMemoryHub, InProcessMessageHub, MemoryDataStore, PlaceId, Seat, ServerId,
    Ticket, TicketIssuer, UserId,
};
use placewright_script::{InputEvent, Key, OutputLevel, Stores, User};
use placewright_server::pace::Pace;
use placewright_starter::defaults::Wanted;
use placewright_ticket::{Clock, TicketGate, TicketSigner};
use placewright_transport::{
    Channel, Connection, ConnectionState, LoopbackConnection, LoopbackNetwork, SendError,
};

use crate::client::Client;
use crate::server::{Door, GameServer};

mod connections;
mod costs;
mod frames;
mod friends;
mod gui;
mod highlight;
mod join;
mod loading;
mod network;
mod options;
mod others;
mod packaged;
mod parts;
mod replicated;
mod servers;
mod sound;
mod terrain;
mod walking;

type Output = Rc<RefCell<Vec<(OutputLevel, String)>>>;

fn anchored(model: &mut DataModel, class: &str, name: &str, at: [f32; 3], size: [f32; 3]) {
    let workspace = model.create_service("Workspace").unwrap();
    let part = model.create(class).unwrap();
    model.set(part, "Name", Value::string(name)).unwrap();
    model.set(part, "Anchored", Value::Bool(true)).unwrap();
    model.set(part, "Size", Value::Vector3(size)).unwrap();
    let cframe = Value::CFrame(CFrame::from_position(at));
    model.set(part, "CFrame", cframe).unwrap();
    model.set_parent(part, Some(workspace)).unwrap();
}

/// A place like the Baseplate, with a short respawn time and something in each of
/// the two services a client is never told of.
fn place() -> DataModel {
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = DataModel::new(classes);
    anchored(
        &mut model,
        "Part",
        "Baseplate",
        [0.0, -8.0, 0.0],
        [2048.0, 16.0, 2048.0],
    );
    anchored(
        &mut model,
        "SpawnLocation",
        "SpawnLocation",
        [0.0, 0.5, 0.0],
        [12.0, 1.0, 12.0],
    );
    let players = model.create_service("Players").unwrap();
    let half_a_second = Value::Number(0.5);
    model.set(players, "RespawnTime", half_a_second).unwrap();
    for (service, class, name) in [
        ("ServerScriptService", "Script", "Secret"),
        ("ServerStorage", "Folder", "Hidden"),
    ] {
        let service = model.create_service(service).unwrap();
        let child = model.create(class).unwrap();
        model.set(child, "Name", Value::string(name)).unwrap();
        model.set_parent(child, Some(service)).unwrap();
    }
    model
}

fn quiet(_: OutputLevel, _: &str) {}

fn recording() -> (Output, impl Fn(OutputLevel, &str) + 'static) {
    let output = Output::default();
    let sink = output.clone();
    (output, move |level: OutputLevel, text: &str| {
        sink.borrow_mut().push((level, text.to_owned()));
    })
}

fn user() -> User {
    User {
        name: "Ada".to_owned(),
        display_name: "Ada L".to_owned(),
        user_id: 42,
    }
}

/// The game, place and server of every test's server, and what its clocks read.
const GAME: GameId = GameId(9);
const PLACE: PlaceId = PlaceId(8);
const SERVER: ServerId = ServerId(7);
const NOW: u64 = 1_000_000;
/// What the tests' coordinator makes its key from.
const SEED: [u8; 32] = [5; 32];

fn clock_at(time: u64) -> Clock {
    Box::new(move || time)
}

thread_local! {
    /// The tests' coordinator's half of the tickets.
    static SIGNER: RefCell<TicketSigner> = RefCell::new(TicketSigner::from_seed(SEED, clock_at(NOW)));
}

/// The door of a test's server: it lets in the holders of [`ticket`]s, and its word
/// of who left goes nowhere.
fn door() -> Door {
    let key = TicketSigner::from_seed(SEED, clock_at(NOW)).key();
    Door {
        gate: TicketGate::new(&key, GAME, PLACE, SERVER, clock_at(NOW)).unwrap(),
        notices: Box::new(|_| {}),
    }
}

/// A test server's stores: a data store in memory, and a memory store and
/// messaging of its own.
fn stores() -> Stores {
    Stores {
        game: GAME,
        data: Box::new(MemoryDataStore::new()),
        messaging: Box::new(InProcessMessageHub::new().connect()),
        memory: Box::new(InProcessMemoryHub::new(Box::new(|| 0)).connect()),
        unix_ms: Box::new(|| NOW),
    }
}

/// The seat a ticket for this user in the tests' server gives.
fn seat(user: &User) -> Seat {
    Seat {
        game: GAME,
        place: PLACE,
        server: SERVER,
        user: UserId(user.user_id),
        name: user.name.clone(),
        display_name: user.display_name.clone(),
    }
}

/// A new ticket for this user into a server with a [`door`].
fn ticket(user: &User) -> Ticket {
    SIGNER.with(|signer| signer.borrow_mut().issue(&seat(user)))
}

fn root_position(model: &DataModel, player: InstanceId) -> Option<[f32; 3]> {
    root_cframe(model, player).map(|cframe| cframe.position)
}

/// A server and a client in this thread, joined.
struct Pair {
    server: GameServer,
    client: Client,
    output: Output,
    server_output: Output,
}

impl Pair {
    fn new() -> Pair {
        Pair::over(place(), |connection| Box::new(connection))
    }

    /// A pair on a place, with the client's connection wrapped by `wrap`.
    fn over(
        place: DataModel,
        wrap: impl FnOnce(LoopbackConnection) -> Box<dyn Connection>,
    ) -> Pair {
        let network = LoopbackNetwork::new();
        let listener = network.listen("game").unwrap();
        let (server_output, server_sink) = recording();
        let server = GameServer::start(
            place,
            Box::new(listener),
            door(),
            stores(),
            server_sink,
            || 0.0,
        )
        .unwrap();
        let connection = network.connect("game").unwrap();
        let (output, sink) = recording();
        let client = Client::new(wrap(connection), sink, || 0.0).unwrap();
        Pair {
            server,
            client,
            output,
            server_output,
        }
    }

    /// What the server's scripts printed.
    fn server_printed(&self) -> Vec<String> {
        let output = self.server_output.borrow();
        output.iter().map(|(_, text)| text.clone()).collect()
    }

    /// The server's `Player`.
    fn server_player(&self) -> InstanceId {
        let model = self.server.runtime().model().borrow();
        model.children(model.service("Players").unwrap()).unwrap()[0]
    }

    fn join(&mut self) -> InstanceId {
        self.client.join(&ticket(&user())).unwrap();
        self.server.pump_steps(0);
        self.client.receive().unwrap();
        self.client
            .local_player()
            .expect("the server named a player")
    }

    /// One frame of each side, a step long: the server's turn, then the client's.
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.server.pump_steps(1);
            self.client.receive().unwrap();
            self.client.runtime.step(Pace::step_length());
            self.client.send().unwrap();
            self.client.runtime.render_step(Pace::step_length());
            self.client.play_sounds();
        }
    }

    fn printed(&self) -> Vec<String> {
        let output = self.output.borrow();
        output.iter().map(|(_, text)| text.clone()).collect()
    }
}

/// A saved place, by its path in `fixtures/places`.
fn fixture(path: &str) -> DataModel {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places")
        .join(path);
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    placewright_place::load(&bytes, &classes).unwrap()
}

/// A server on a place and a client joined to it, whose scripts' words go nowhere.
fn joined(place: DataModel) -> (GameServer, Client) {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    (server, client)
}

/// The saved Baseplate, if this checkout has it: saved places stay out of the repo.
fn baseplate() -> Option<DataModel> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/01-baseplate/Baseplate.rbxlx");
    let bytes = std::fs::read(path).ok()?;
    let classes = Rc::new(placewright_classdata::class_db());
    Some(placewright_place::load(&bytes, &classes).expect("the Baseplate loads"))
}

fn find(model: &DataModel, path: &str) -> Option<InstanceId> {
    let mut at = model.root();
    for name in path.split('.') {
        at = model.find_first_child(at, name).ok()??;
    }
    Some(at)
}

/// The lines of an output that begin with one of the words.
fn lines_of(printed: &[String], words: &[&str]) -> Vec<String> {
    printed
        .iter()
        .filter(|line| words.iter().any(|word| line.starts_with(word)))
        .cloned()
        .collect()
}

/// The root part's `CFrame` of a player's character.
fn root_cframe(model: &DataModel, player: InstanceId) -> Option<CFrame> {
    let Ok(Value::Instance(Some(character))) = model.get(player, "Character") else {
        return None;
    };
    let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
    match model.get(root, "CFrame") {
        Ok(Value::CFrame(cframe)) => Some(cframe),
        _ => None,
    }
}

/// An instance under a player's character, by its path from the character.
fn in_character(model: &DataModel, player: InstanceId, path: &str) -> Option<InstanceId> {
    let Ok(Value::Instance(Some(mut at))) = model.get(player, "Character") else {
        return None;
    };
    for name in path.split('.') {
        at = model.find_first_child(at, name).ok()??;
    }
    Some(at)
}
