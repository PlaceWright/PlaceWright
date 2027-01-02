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
use placewright_gui::INSET;
use placewright_roles::{
    GameId, InProcessMemoryHub, InProcessMessageHub, MemoryDataStore, PlaceId, Seat, ServerId,
    Ticket, TicketIssuer, UserId,
};
use placewright_script::{InputEvent, Key, MouseButton, OutputLevel, Stores, User};
use placewright_server::pace::Pace;
use placewright_starter::defaults::Wanted;
use placewright_testkit::places::{self, find, find_in, BASEPLATE, TERRAIN};
use placewright_testkit::tree;
use placewright_testworld::{floor, recording, spawn_location, Output};
use placewright_ticket::{Clock, TicketGate, TicketSigner};
use placewright_transport::{
    Channel, Connection, ConnectionState, Listener, LoopbackConnection, LoopbackNetwork,
};

use crate::client::Client;
use crate::server::{Door, GameServer};

mod between;
mod changes;
mod collecting;
mod controllers;
mod costs;
mod frames;
mod friends;
mod gui;
mod highlight;
mod ik_place;
mod interaction_place;
mod join;
mod languages;
mod left_out;
mod life;
mod loading;
mod local_parts;
mod login;
mod looks;
mod meshes;
mod network;
mod npcs;
mod options;
mod others;
mod owners;
mod packaged;
mod parts;
mod pointer;
mod purchases_google_play;
mod purchases_monthly_alone;
mod purchases_monthly_google;
mod purchases_place;
mod purchases_stores;
mod purchases_subscriptions;
mod reaching;
mod remotes;
mod replicated;
mod servers;
mod services_place;
mod solid;
mod sound;
mod sound_place;
mod streaming;
mod teleports;
mod terrain;
mod video_players;
mod videos;
mod viewports_place;
mod walking;

/// A place like the Baseplate, with a short respawn time and something in each of
/// the two services a client is never told of.
fn place() -> DataModel {
    let mut model = tree::model();
    floor(&mut model, "Baseplate");
    spawn_location(&mut model, "SpawnLocation", [0.0, 0.5, 0.0]);
    // As every place that Studio makes names it.
    let chat = model.create_service("TextChatService").unwrap();
    let newer = Value::enum_item("ChatVersion", 1);
    model.set_unchecked(chat, "ChatVersion", newer).unwrap();
    let players = model.create_service("Players").unwrap();
    let half_a_second = Value::Number(0.5);
    model.set(players, "RespawnTime", half_a_second).unwrap();
    for (service, class, name) in [
        ("ServerScriptService", "Script", "Secret"),
        ("ServerStorage", "Folder", "Hidden"),
    ] {
        let service = model.create_service(service).unwrap();
        tree::named(&mut model, class, name, service);
    }
    model
}

/// A place by itself, as it is played from its file.
fn source(place: &str) -> crate::session::source::Source {
    crate::session::source::Source::read(place.as_ref(), None, None).unwrap()
}

fn quiet(_: OutputLevel, _: &str) {}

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
        max_players: None,
        player_list: true,
        gate: TicketGate::new(&key, GAME, PLACE, SERVER, clock_at(NOW)).unwrap(),
        notices: Box::new(|_| {}),
        job: "job".to_owned(),
        private_server: String::new(),
        replies: None,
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
        outside: Default::default(),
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
        arrival: None,
    }
}

/// A new ticket for this user into a server with a [`door`].
fn ticket(user: &User) -> Ticket {
    SIGNER.with(|signer| signer.borrow_mut().issue(&seat(user)))
}

fn root_position(model: &DataModel, player: InstanceId) -> Option<[f32; 3]> {
    root_cframe(model, player).map(|cframe| cframe.position)
}

/// A server on a place, taking clients from `listener`, and what its scripts say.
fn serve(place: DataModel, listener: Box<dyn Listener>, door: Door) -> (GameServer, Output) {
    let (output, sink) = recording();
    let server = GameServer::start(place, listener, door, stores(), sink, || 0.0).unwrap();
    (server, output)
}

/// A client on a connection, not yet let in, and what its scripts say.
fn visitor(connection: Box<dyn Connection>) -> (Client, Output) {
    let (output, sink) = recording();
    (Client::new(connection, sink, || 0.0).unwrap(), output)
}

/// Has a server let a client in as this user. Gives the client's own `Player`.
fn let_in(server: &mut GameServer, client: &mut Client, user: &User) -> InstanceId {
    client.join(&ticket(user)).unwrap();
    server.pump_steps(0);
    // A client whose clock moves on may take the place in over several frames.
    for _ in 0..1000 {
        client.receive().unwrap();
        if let Some(player) = client.local_player() {
            return player;
        }
    }
    panic!("the server named no player");
}

/// A frame of a client, a step long, by its parts and with none of what its loaders bring.
fn step(client: &mut Client) {
    client.receive().unwrap();
    client.runtime.step(Pace::step_length());
    client.send().unwrap();
    client.runtime.render_step(Pace::step_length());
    client.play_videos(Pace::step_length());
    client.play_sounds();
}

/// The lines of an output, whatever their level.
fn texts(output: &Output) -> Vec<String> {
    let output = output.borrow();
    output.iter().map(|(_, text)| text.clone()).collect()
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
        Pair::on(place())
    }

    /// The pair with the player let in, its scripts started, and so many frames run.
    fn playing(frames: usize) -> Pair {
        let mut pair = Pair::new();
        pair.enter();
        pair.frames(frames);
        pair
    }

    /// A pair on a place.
    fn on(place: DataModel) -> Pair {
        Pair::over(place, |connection| Box::new(connection))
    }

    /// A pair on a place, with the client's connection wrapped by `wrap`.
    fn over(
        place: DataModel,
        wrap: impl FnOnce(LoopbackConnection) -> Box<dyn Connection>,
    ) -> Pair {
        Pair::behind(door(), place, wrap)
    }

    /// The same with a door of its own.
    fn behind(
        door: Door,
        place: DataModel,
        wrap: impl FnOnce(LoopbackConnection) -> Box<dyn Connection>,
    ) -> Pair {
        let network = LoopbackNetwork::new();
        let listener = network.listen("game").unwrap();
        let (server, server_output) = serve(place, Box::new(listener), door);
        let (client, output) = visitor(wrap(network.connect("game").unwrap()));
        Pair {
            server,
            client,
            output,
            server_output,
        }
    }

    /// What the server's scripts printed.
    fn server_printed(&self) -> Vec<String> {
        texts(&self.server_output)
    }

    /// The server's `Player`.
    fn server_player(&self) -> InstanceId {
        let model = self.server.runtime().model().borrow();
        model.children(model.service("Players").unwrap()).unwrap()[0]
    }

    fn join(&mut self) -> InstanceId {
        let_in(&mut self.server, &mut self.client, &user())
    }

    /// Joins as this user.
    fn join_as(&mut self, user: &User) -> InstanceId {
        let_in(&mut self.server, &mut self.client, user)
    }

    /// Joins, and starts the player's scripts.
    fn enter(&mut self) -> InstanceId {
        let player = self.join();
        self.client.start_scripts(Wanted::ALL).unwrap();
        player
    }

    /// One frame of each side, a step long: the server's turn, then the client's.
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.server.pump_steps(1);
            step(&mut self.client);
        }
    }

    /// The same, with the client's frame the whole of what a host runs.
    fn whole_frames(&mut self, count: usize) {
        for _ in 0..count {
            self.server.pump_steps(1);
            self.client.frame(1, Pace::step_length()).unwrap();
        }
    }

    /// The same as [`frames`](Self::frames), with what the client's loaders bring.
    fn fed_frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frames(1);
            self.client.frame(0, 0.0).unwrap();
        }
    }

    fn printed(&self) -> Vec<String> {
        texts(&self.output)
    }

    /// Runs a script on the server, and gives what the server's scripts then say.
    fn on_server(&mut self, source: &str) -> Vec<String> {
        self.server_output.borrow_mut().clear();
        self.server.run_source("server", source);
        self.server_printed()
    }

    /// Runs a script on the client, and gives what the client's scripts then say.
    fn on_client(&mut self, source: &str) -> Vec<String> {
        self.output.borrow_mut().clear();
        self.client.runtime.run_source("client", source);
        self.printed()
    }

    /// Presses the middle of what the client's interface has at `path`.
    fn click(&mut self, path: &str) {
        let centre = {
            let model = self.client.runtime.model().borrow();
            let id = find(&model, path).unwrap_or_else(|| panic!("there is no {path}"));
            let read = model.read(id);
            let [at, size] = ["AbsolutePosition", "AbsoluteSize"].map(|p| read.pair(p).unwrap());
            [at[0] + size[0] / 2.0, at[1] + size[1] / 2.0 + INSET]
        };
        for event in [
            InputEvent::MouseMove {
                position: centre,
                delta: [0.0; 2],
            },
            InputEvent::MouseButtonDown(MouseButton::Left),
            InputEvent::MouseButtonUp(MouseButton::Left),
        ] {
            self.client.runtime.push_input(event);
            self.fed_frames(1);
        }
    }

    /// The words on each card that stands at something in the world to be used.
    fn cards(&self) -> Vec<Vec<String>> {
        let model = self.client.runtime.model().borrow();
        let core = model.service("CoreGui").unwrap();
        let cards = model.children(core).unwrap().into_iter();
        let cards = cards.filter(|card| &*model.name(*card).unwrap() == "Prompt");
        cards
            .map(|card| {
                let all = model.descendants(card).unwrap().into_iter();
                let texts = all.filter(|id| model.read(*id).flag("Visible", false));
                let texts = texts.filter_map(|id| model.read(id).text("Text"));
                texts
                    .map(|text| text.to_string())
                    .filter(|text| !text.is_empty())
                    .collect()
            })
            .collect()
    }
}

/// A server on a place and a client joined to it, whose scripts' words go nowhere.
fn joined(place: DataModel) -> (GameServer, Client) {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    let_in(&mut server, &mut client, &user());
    (server, client)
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
    let Ok(Value::Instance(Some(character))) = model.get(player, "Character") else {
        return None;
    };
    find_in(model, character, path)
}
