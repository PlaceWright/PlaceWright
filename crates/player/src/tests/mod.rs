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
use placewright_starter::defaults::Wanted;
use placewright_ticket::{Clock, TicketGate, TicketSigner};
use placewright_transport::{
    Channel, Connection, ConnectionState, LoopbackConnection, LoopbackNetwork, SendError,
};

use crate::client::Client;
use crate::pace::Pace;
use crate::server::{Door, GameServer};

mod friends;
mod gui;
mod highlight;
mod join;
mod loading;
mod network;
mod others;
mod packaged;
mod sound;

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
    let Ok(Value::Instance(Some(character))) = model.get(player, "Character") else {
        return None;
    };
    let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
    match model.get(root, "CFrame") {
        Ok(Value::CFrame(cframe)) => Some(cframe.position),
        _ => None,
    }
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

#[test]
fn the_client_starts_empty_and_is_filled_through_the_connection() {
    let mut pair = Pair::new();
    {
        // Before anything has crossed, the client has the root, the `Workspace` its
        // runtime makes for the `workspace` global, and its own camera.
        let model = pair.client.runtime.model().borrow();
        let services = model.children(model.root()).unwrap();
        assert_eq!(services.len(), 1);
        assert_eq!(&*model.class_name(services[0]).unwrap(), "Workspace");
        let own = model.children(services[0]).unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(&*model.class_name(own[0]).unwrap(), "Camera");
        assert_eq!(pair.client.replicated(), 0);
        assert!(model.service("Players").is_none());
    }

    let player = pair.join();
    let client = pair.client.runtime.model().borrow();
    let server = pair.server.runtime().model().borrow();

    // Two trees, each with class data of its own.
    assert!(!Rc::ptr_eq(
        pair.client.runtime.model(),
        pair.server.runtime().model()
    ));
    assert!(!Rc::ptr_eq(client.class_db(), server.class_db()));

    // The place arrived: the floor, the spawn, the player and its character.
    let workspace = client.service("Workspace").unwrap();
    let floor = client.find_first_child(workspace, "Baseplate").unwrap();
    let size = client.get(floor.unwrap(), "Size").unwrap();
    assert_eq!(size, Value::Vector3([2048.0, 16.0, 2048.0]));
    assert_eq!(client.get(player, "Name").unwrap(), Value::string("Ada"));
    assert_eq!(client.get(player, "UserId").unwrap(), Value::Int(42));
    let character = client.find_first_child(workspace, "Ada").unwrap().unwrap();
    let named = client.get(player, "Character").unwrap();
    assert_eq!(named, Value::Instance(Some(character)));
    // The pad's top is at 1, the hip height is 2.191 and the root part is 2 tall.
    assert_eq!(root_position(&client, player), Some([0.0, 4.191, 0.0]));

    // The client knows its player; the server has no local player.
    let players = client.service("Players").unwrap();
    let local = client.get(players, "LocalPlayer").unwrap();
    assert_eq!(local, Value::Instance(Some(player)));
    let players = server.service("Players").unwrap();
    assert_eq!(server.get(players, "LocalPlayer").unwrap(), Value::Nil);

    // What is the server's alone stayed there.
    assert!(server.service("ServerStorage").is_some());
    assert!(client.service("ServerStorage").is_none());
    assert!(client.service("ServerScriptService").is_none());

    // Every instance the server told of is in the client's tree, and nothing else
    // is but the root and the client's camera. The server keeps to itself its two
    // services and what is in them, and its copy of the default scripts: four in
    // the starter containers, three in the player's `PlayerScripts` and one in the
    // character.
    let count = |model: &DataModel, skip: &[&str]| {
        let services = model.children(model.root()).unwrap();
        let kept = services.into_iter().filter(|service| {
            let class = model.class_name(*service).unwrap();
            !skip.contains(&&*class)
        });
        kept.map(|service| 1 + model.descendants(service).unwrap().len())
            .sum::<usize>()
    };
    let told = count(&server, &["ServerScriptService", "ServerStorage"]) - 8;
    assert_eq!(pair.client.replicated(), told);
    assert_eq!(count(&client, &[]), told + 1);
}

#[test]
fn a_fall_is_judged_by_the_server_and_the_new_character_arrives() {
    let mut pair = Pair::new();
    let player = pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.run_source(
        "watch",
        r#"
        local player = game.Players.LocalPlayer
        local first = player.Character
        first.Humanoid.Died:Connect(function() print("died") end)
        player.CharacterRemoving:Connect(function(old) print("removing", old == first) end)
        player.CharacterAdded:Connect(function(new)
            print("added", new ~= first, new.Parent == workspace)
        end)
        print(pcall(function() player:LoadCharacter() end))
        "#,
    );
    // A client cannot load a character.
    let refused =
        "false watch:9: LoadCharacter failed: a character can only be loaded by the game server";
    assert_eq!(pair.printed(), [refused]);
    pair.frames(5);

    // The server puts the character over the void, where it falls on the client. The
    // server hears where it is, takes its parts away, and the client's copy dies of it.
    pair.server.run_source(
        "drop",
        "game.Players:GetPlayers()[1].Character.HumanoidRootPart.CFrame = CFrame.new(0, -450, 0)",
    );
    pair.frames(60);
    assert_eq!(pair.printed()[1..], ["died"]);
    assert_eq!(
        root_position(&pair.client.runtime.model().borrow(), player),
        None
    );

    // Half a second later the server has made another, and it has arrived.
    pair.frames(40);
    let expected = ["died", "removing true", "added true true"];
    assert_eq!(pair.printed()[1..], expected);
    let server_player = pair.server_player();
    let server = pair.server.runtime().model().borrow();
    let at = root_position(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(
        (at[1] - 4.191).abs() < 0.01 && at[0] == 0.0 && at[2] == 0.0,
        "{at:?}"
    );
    assert_eq!(root_position(&server, server_player), Some(at));
}

/// The server is made and run in a thread of its own, and only the loopback network
/// crosses into it. Neither side's tree or runtime can cross a thread, so this
/// compiles only while the two share none of them.
#[test]
fn a_server_in_another_thread_follows_the_client_through_the_transport() {
    let network = LoopbackNetwork::new();
    let stop = Arc::new(AtomicBool::new(false));
    let (ready, is_ready) = mpsc::channel();
    let thread = {
        let (network, stop) = (network.clone(), Arc::clone(&stop));
        std::thread::spawn(move || {
            let listener = network.listen("game").unwrap();
            let mut server =
                GameServer::start(place(), Box::new(listener), door(), stores(), quiet, || 0.0)
                    .unwrap();
            ready.send(()).unwrap();
            while !stop.load(Ordering::Relaxed) {
                server.pump_steps(1);
                std::thread::sleep(Duration::from_millis(1));
            }
            // The client's last word.
            server.pump_steps(1);
            let model = server.runtime().model().borrow();
            let players = model.children(model.service("Players").unwrap()).unwrap();
            (players.len(), root_position(&model, players[0]))
        })
    };
    is_ready.recv().unwrap();

    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    for _ in 0..5000 {
        client.receive().unwrap();
        if client.local_player().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let player = client.local_player().expect("the server named a player");
    client.start_scripts(Wanted::ALL).unwrap();

    // Walk forward for a second and a half, then stand.
    let frame = |client: &mut Client| {
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
        client.runtime.render_step(Pace::step_length());
        std::thread::sleep(Duration::from_millis(1));
    };
    client.runtime.push_input(InputEvent::KeyDown(Key::W));
    for _ in 0..90 {
        frame(&mut client);
    }
    client.runtime.push_input(InputEvent::KeyUp(Key::W));
    for _ in 0..30 {
        frame(&mut client);
    }
    let here = root_position(&client.runtime.model().borrow(), player).unwrap();
    assert!(here[2] < -15.0, "the character walked: {here:?}");

    stop.store(true, Ordering::Relaxed);
    let (players, there) = thread.join().unwrap();
    assert_eq!(players, 1);
    assert_eq!(there, Some(here));
}

/// The saved Baseplate, if this checkout has it: saved places stay out of the repo.
fn baseplate() -> Option<DataModel> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/01-baseplate/Baseplate.rbxlx");
    let bytes = std::fs::read(path).ok()?;
    let classes = Rc::new(placewright_classdata::class_db());
    Some(placewright_place::load(&bytes, &classes).expect("the Baseplate loads"))
}

/// Not a check: prints what a server's turn costs on the Baseplate with one client
/// joined. Run it with `cargo test -p placewright-player --release -- --ignored
/// --nocapture cost`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_a_turn_on_the_baseplate() {
    let Some(place) = baseplate() else {
        return;
    };
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    client.start_scripts(Wanted::ALL).unwrap();
    let frame = |server: &mut GameServer, client: &mut Client| {
        server.pump_steps(1);
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
    };
    for _ in 0..120 {
        frame(&mut server, &mut client);
    }
    // Nothing changes: only the telling is timed.
    let turns = 2000;
    let started = std::time::Instant::now();
    for _ in 0..turns {
        server.send();
    }
    let telling = started.elapsed().as_secs_f64() / f64::from(turns) * 1e6;
    // A whole turn of the server, with the character standing.
    let mut whole = 0.0;
    for _ in 0..600 {
        let started = std::time::Instant::now();
        server.pump_steps(1);
        whole += started.elapsed().as_secs_f64();
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
    }
    println!(
        "telling one client with nothing changed: {telling:.3} microseconds a turn; a whole server turn: {:.1}",
        whole / 600.0 * 1e6
    );
}

fn find(model: &DataModel, path: &str) -> Option<InstanceId> {
    let mut at = model.root();
    for name in path.split('.') {
        at = model.find_first_child(at, name).ok()??;
    }
    Some(at)
}

fn local_script(model: &mut DataModel, name: &str, source: &str, parent: InstanceId) {
    let script = model.create("LocalScript").unwrap();
    model.set(script, "Name", Value::string(name)).unwrap();
    let source = Value::string(source);
    model.set_unchecked(script, "Source", source).unwrap();
    model.set_parent(script, Some(parent)).unwrap();
}

/// The slice's check: the client draws the Baseplate from what the server sent it
/// and from nothing else.
#[test]
fn the_client_draws_the_baseplate_from_replicated_data_alone() {
    let Some(place) = baseplate() else {
        return;
    };
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    assert!(client.local_player().is_some());

    let theirs = server.runtime().model().borrow();
    let ours = client.runtime.model().borrow();
    let blocks = placewright_scene::blocks(&theirs);
    // The floor, the spawn pad and the parts of the character.
    assert!(blocks.len() > 10, "{}", blocks.len());
    assert_eq!(placewright_scene::blocks(&ours), blocks);
    let lighting = placewright_scene::lighting(&theirs);
    assert!(lighting.sky.is_some());
    assert_eq!(placewright_scene::lighting(&ours), lighting);

    // The client looks through a camera of its own, not the one the place saved.
    let saved = find(&theirs, "Workspace.Camera").unwrap();
    assert!(theirs.properties(saved).unwrap().count() > 0);
    let workspace = ours.service("Workspace").unwrap();
    let cameras: Vec<InstanceId> = ours
        .children(workspace)
        .unwrap()
        .into_iter()
        .filter(|child| &*ours.class_name(*child).unwrap() == "Camera")
        .collect();
    assert_eq!(cameras.len(), 1);
    let current = ours.get(workspace, "CurrentCamera").unwrap();
    assert_eq!(current, Value::Instance(Some(cameras[0])));
    // Nothing of the saved one arrived: the client's has only its class's defaults.
    assert_eq!(ours.properties(cameras[0]).unwrap().count(), 0);
}

#[test]
fn the_default_scripts_are_on_both_sides_and_never_cross() {
    let mut place = place();
    // The place's own scripts: one for each container.
    let starter = place.create_service("StarterPlayer").unwrap();
    for (class, name) in [
        ("StarterPlayerScripts", "Own"),
        ("StarterCharacterScripts", "OwnInCharacter"),
    ] {
        let container = place.create_unchecked(class).unwrap();
        place.set(container, "Name", Value::string(class)).unwrap();
        place.set_parent(container, Some(starter)).unwrap();
        local_script(&mut place, name, "print('own', script.Name)", container);
    }
    place
        .set(starter, "CameraMaxZoomDistance", Value::Number(40.0))
        .unwrap();

    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let (output, sink) = recording();
    let mut client = Client::new(Box::new(connection), sink, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    let player = client.local_player().unwrap();

    const SERVER_HAS: [&str; 11] = [
        "StarterPlayer.StarterPlayerScripts.DefaultControl",
        "StarterPlayer.StarterPlayerScripts.DefaultCamera",
        "StarterPlayer.StarterPlayerScripts.DefaultSounds",
        "StarterPlayer.StarterCharacterScripts.DefaultAnimate",
        "Players.Ada.PlayerScripts.DefaultControl",
        "Players.Ada.PlayerScripts.DefaultCamera",
        "Players.Ada.PlayerScripts.DefaultSounds",
        "Workspace.Ada.DefaultAnimate",
        "StarterPlayer.StarterPlayerScripts.Own",
        "Players.Ada.PlayerScripts.Own",
        "Workspace.Ada.OwnInCharacter",
    ];
    {
        // The server has the default scripts where a developer finds them, and
        // copied them and the place's own. Only the place's own crossed.
        let theirs = server.runtime().model().borrow();
        let ours = client.runtime.model().borrow();
        for (index, path) in SERVER_HAS.iter().enumerate() {
            assert!(find(&theirs, path).is_some(), "{path}");
            assert_eq!(find(&ours, path).is_some(), index >= 8, "{path}");
        }
        // The player's settings came from the server.
        let zoom = ours.get(player, "CameraMaxZoomDistance").unwrap();
        assert_eq!(zoom, Value::Number(40.0));
    }

    // The client puts in its own copy, and runs it and the place's own once each.
    client.start_scripts(Wanted::ALL).unwrap();
    {
        let ours = client.runtime.model().borrow();
        for path in SERVER_HAS {
            assert!(find(&ours, path).is_some(), "{path}");
        }
        let scripts = find(&ours, "Players.Ada.PlayerScripts").unwrap();
        assert_eq!(ours.children(scripts).unwrap().len(), 4);
    }
    let mut printed: Vec<String> = output.borrow().iter().map(|(_, t)| t.clone()).collect();
    printed.sort();
    assert_eq!(printed, ["own Own", "own OwnInCharacter"]);

    // Nothing of it reaches the server, and no source of a default script was sent.
    for _ in 0..5 {
        server.pump_steps(1);
        client.receive().unwrap();
        client.runtime.step(Pace::step_length());
        client.send().unwrap();
    }
    let theirs = server.runtime().model().borrow();
    let scripts = find(&theirs, "Players.Ada.PlayerScripts").unwrap();
    assert_eq!(theirs.children(scripts).unwrap().len(), 4);
    assert!(output.borrow().len() == 2);
}

#[test]
fn a_place_that_brings_its_own_scripts_gets_no_default_on_either_side() {
    let mut place = place();
    let starter = place.create_service("StarterPlayer").unwrap();
    for (class, name) in [
        ("StarterPlayerScripts", "PlayerModule"),
        ("StarterCharacterScripts", "Animate"),
    ] {
        let container = place.create_unchecked(class).unwrap();
        place.set(container, "Name", Value::string(class)).unwrap();
        place.set_parent(container, Some(starter)).unwrap();
        local_script(&mut place, name, "", container);
    }
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    client.start_scripts(Wanted::ALL).unwrap();

    let theirs = server.runtime().model().borrow();
    let ours = client.runtime.model().borrow();
    for model in [&*theirs, &*ours] {
        for (path, there) in [
            ("StarterPlayer.StarterPlayerScripts.PlayerModule", true),
            ("StarterPlayer.StarterPlayerScripts.DefaultControl", false),
            ("StarterPlayer.StarterPlayerScripts.DefaultCamera", false),
            (
                "StarterPlayer.StarterCharacterScripts.DefaultAnimate",
                false,
            ),
            ("Players.Ada.PlayerScripts.PlayerModule", true),
            ("Players.Ada.PlayerScripts.DefaultControl", false),
            ("Workspace.Ada.Animate", true),
            ("Workspace.Ada.DefaultAnimate", false),
        ] {
            assert_eq!(find(model, path).is_some(), there, "{path}");
        }
    }
}

#[test]
fn a_second_client_sees_the_first_player_but_not_what_is_only_that_players() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place(), Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let mut clients = Vec::new();
    for (user_id, name) in [(1, "Ada"), (2, "Bob")] {
        let connection = network.connect("game").unwrap();
        let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
        let user = User {
            name: name.to_owned(),
            display_name: name.to_owned(),
            user_id,
        };
        client.join(&ticket(&user)).unwrap();
        server.pump_steps(0);
        client.receive().unwrap();
        client.start_scripts(Wanted::ALL).unwrap();
        clients.push(client);
    }
    // The server puts something into each of Ada's containers.
    server.run_source(
        "fill",
        r#"
        local ada = game.Players.Ada
        Instance.new("ScreenGui", ada.PlayerGui).Name = "Hud"
        Instance.new("Tool", ada.Backpack).Name = "Sword"
        Instance.new("Folder", ada.PlayerScripts).Name = "Kept"
        "#,
    );
    server.pump_steps(1);
    for client in &mut clients {
        client.receive().unwrap();
    }
    let ada = clients[0].runtime.model().borrow();
    let bob = clients[1].runtime.model().borrow();
    for path in [
        "Players.Ada.PlayerGui.Hud",
        "Players.Ada.Backpack.Sword",
        "Players.Ada.PlayerScripts.Kept",
    ] {
        assert!(find(&ada, path).is_some(), "{path}");
        assert!(find(&bob, path).is_none(), "{path}");
    }
    // Each has both players and both characters, and its own containers alone.
    for model in [&*ada, &*bob] {
        for path in [
            "Players.Ada",
            "Players.Bob",
            "Workspace.Ada",
            "Workspace.Bob",
        ] {
            assert!(find(model, path).is_some(), "{path}");
        }
    }
    assert!(find(&ada, "Players.Bob.PlayerGui").is_none());
    assert!(find(&bob, "Players.Ada.PlayerGui").is_none());
    assert!(find(&bob, "Players.Bob.PlayerGui").is_some());
    assert!(find(&bob, "Players.Bob.Backpack").is_some());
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

const WATCH_STATES: &str = r#"
    local player = (game.Players.LocalPlayer or game.Players:GetPlayers()[1])
    local humanoid = player.Character:WaitForChild("Humanoid")
    humanoid.StateChanged:Connect(function(_, new) print("state " .. new.Name) end)
    humanoid.Jumping:Connect(function(active) print("jumping", active) end)
    humanoid.FreeFalling:Connect(function(active) print("falling", active) end)
"#;

/// The lines of an output that begin with one of the words.
fn lines_of(printed: &[String], words: &[&str]) -> Vec<String> {
    printed
        .iter()
        .filter(|line| words.iter().any(|word| line.starts_with(word)))
        .cloned()
        .collect()
}

/// The slice's check: the server's copy of the character follows the client's
/// through the transport. Where it is, how it moves, its states and their signals,
/// and the animation tracks that pose it.
#[test]
fn the_servers_copy_follows_the_clients_walk_jump_and_fall() {
    let mut pair = Pair::new();
    let player = pair.join();
    let server_player = pair.server_player();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.run_source("watch", WATCH_STATES);
    pair.server.run_source("watch", WATCH_STATES);
    pair.server.run_source(
        "running",
        r#"
        local told = false
        game.Players:GetPlayers()[1].Character.Humanoid.Running:Connect(function(speed)
            if speed > 15.9 and not told then
                told = true
                print("running at walk speed")
            end
        end)
        "#,
    );
    pair.frames(10);

    // Each frame the server takes where the client's simulation put the character in
    // the frame before.
    let client_at = |pair: &Pair| root_cframe(&pair.client.runtime.model().borrow(), player);
    let server_at =
        |pair: &Pair| root_cframe(&pair.server.runtime().model().borrow(), server_player);
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    let mut before = client_at(&pair);
    for _ in 0..60 {
        pair.frames(1);
        assert_eq!(server_at(&pair), before);
        before = client_at(&pair);
    }

    // While it walks, the server has what the client has: the walk, the way it
    // moves and what it stands on.
    {
        let ours = pair.client.runtime.model().borrow();
        let theirs = pair.server.runtime().model().borrow();
        let humanoid = |model: &DataModel, player| in_character(model, player, "Humanoid").unwrap();
        let (mine, copy) = (humanoid(&ours, player), humanoid(&theirs, server_player));
        for property in ["MoveDirection", "FloorMaterial"] {
            assert_eq!(
                theirs.get(copy, property),
                ours.get(mine, property),
                "{property}"
            );
        }
        assert_eq!(
            theirs.get(copy, "MoveDirection").unwrap(),
            Value::Vector3([0.0, 0.0, -1.0])
        );
        let root = |model: &DataModel, player| in_character(model, player, ROOT_PART_NAME).unwrap();
        let velocity = theirs
            .get(root(&theirs, server_player), "AssemblyLinearVelocity")
            .unwrap();
        let Value::Vector3([x, _, z]) = velocity else {
            panic!("{velocity:?}");
        };
        assert_eq!((x, z), (0.0, -16.0));
        // The client's own reads the same, a frame on.
        let own = ours.get(root(&ours, player), "AssemblyLinearVelocity");
        assert!(
            matches!(own, Ok(Value::Vector3([0.0, _, -16.0]))),
            "{own:?}"
        );
    }
    assert_same_animation(&pair, player, server_player);

    // A jump, then a fall from where the server puts it.
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    pair.client
        .runtime
        .push_input(InputEvent::KeyDown(Key::Space));
    pair.frames(1);
    pair.client
        .runtime
        .push_input(InputEvent::KeyUp(Key::Space));
    pair.frames(20);
    assert_same_animation(&pair, player, server_player);
    pair.frames(60);
    pair.server.run_source(
        "lift",
        "local root = game.Players:GetPlayers()[1].Character.HumanoidRootPart
         root.CFrame = root.CFrame + Vector3.new(0, 30, 0)",
    );
    pair.frames(90);

    // At rest, the two agree exactly, and so do the parts the animation poses.
    let here = client_at(&pair).unwrap();
    assert_eq!(server_at(&pair), Some(here));
    assert!(here.position[2] < -10.0, "it walked: {here:?}");
    assert!(
        (here.position[1] - 3.191).abs() < 0.01,
        "it landed: {here:?}"
    );
    assert_same_animation(&pair, player, server_player);

    // The same states, in the same order, with the same signals.
    let words = ["state", "jumping", "falling"];
    let ours = lines_of(&pair.printed(), &words);
    let theirs = lines_of(&pair.server_printed(), &words);
    assert_eq!(theirs, ours);
    for expected in [
        "state Jumping",
        "state Freefall",
        "state Landed",
        "state Running",
    ] {
        assert!(ours.iter().any(|line| line == expected), "{ours:?}");
    }
    assert_eq!(
        ours.iter().filter(|line| *line == "state Jumping").count(),
        1,
        "{ours:?}"
    );
    assert_eq!(
        // The first fall is the drop onto the spawn.
        ours.iter().filter(|line| *line == "state Freefall").count(),
        3,
        "{ours:?}"
    );
    // `Running` told the server the walk's speed.
    let running = "running at walk speed".to_owned();
    assert!(pair.server_printed().contains(&running));
}

/// The same tracks play on both sides, a frame apart, and pose the parts alike.
fn assert_same_animation(pair: &Pair, player: InstanceId, server_player: InstanceId) {
    let animator = |model: &DataModel, player| {
        in_character(model, player, "Humanoid.Animator").expect("an animator")
    };
    let ours = {
        let model = pair.client.runtime.model().borrow();
        pair.client
            .runtime
            .animator_tracks(animator(&model, player))
    };
    let theirs = {
        let model = pair.server.runtime().model().borrow();
        pair.server
            .runtime()
            .animator_tracks(animator(&model, server_player))
    };
    let playing = |tracks: &[placewright_script::TrackMirror]| {
        let mut names: Vec<(String, bool, placewright_script::Priority)> = tracks
            .iter()
            .filter(|track| track.weight > 0.05)
            .map(|track| (track.animation.clone(), track.playing, track.priority))
            .collect();
        names.sort();
        names
    };
    assert_eq!(playing(&theirs), playing(&ours));
    assert!(!ours.is_empty());
    for track in &ours {
        let Some(copy) = theirs.iter().find(|t| t.animation == track.animation) else {
            continue;
        };
        // A frame apart, at the track's speed.
        let frame = Pace::step_length() * track.speed.abs() * 2.0;
        let apart = (copy.time - track.time).abs();
        let apart = apart.min((apart - copy.time.max(track.time)).abs());
        assert!(
            apart <= frame + 1e-6 || track.time == 0.0,
            "{track:?} {copy:?}"
        );
        assert!(
            (copy.weight - track.weight).abs() < 0.2,
            "{track:?} {copy:?}"
        );
        assert_eq!(copy.speed, track.speed as f32 as f64, "{track:?} {copy:?}");
    }
    // A foot is where the pose puts it, on both sides.
    let foot = |model: &DataModel, player| {
        let foot = in_character(model, player, "RightFoot").unwrap();
        match model.get(foot, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe.position,
            _ => panic!("a foot has a place"),
        }
    };
    let root = |model: &DataModel, player| root_cframe(model, player).unwrap().position;
    let model = pair.client.runtime.model().borrow();
    let server = pair.server.runtime().model().borrow();
    let (ours, theirs) = (foot(&model, player), foot(&server, server_player));
    let (ours_root, theirs_root) = (root(&model, player), root(&server, server_player));
    for axis in 0..3 {
        let ours = ours[axis] - ours_root[axis];
        let theirs = theirs[axis] - theirs_root[axis];
        assert!((ours - theirs).abs() < 0.25, "{ours} {theirs}");
    }
}

#[test]
fn a_server_script_moves_the_players_character_and_sets_its_humanoid() {
    let mut pair = Pair::new();
    let player = pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    pair.frames(30);

    // In the same turn as the client's word arrives, a server script teleports the
    // character, and sets how fast it walks. The server's word wins.
    pair.server.run_source(
        "teleport",
        r#"
        local character = game.Players:GetPlayers()[1].Character
        character.HumanoidRootPart.CFrame = CFrame.new(100, 3.191, 100)
        character.Humanoid.WalkSpeed = 32
        "#,
    );
    pair.frames(1);
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(
        (here.position[0] - 100.0).abs() < 1.0 && (here.position[2] - 100.0).abs() < 1.0,
        "the client was put there: {here:?}"
    );
    // It walks on from there, twice as fast, and the server follows.
    let started = here.position[2];
    pair.frames(60);
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    pair.frames(30);
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(started - here.position[2] > 25.0, "{started} {here:?}");
    assert!((here.position[0] - 100.0).abs() < 0.01, "{here:?}");
    let server_player = pair.server_player();
    let server = pair.server.runtime().model().borrow();
    assert_eq!(root_cframe(&server, server_player), Some(here));
}

#[test]
fn a_client_that_teleports_its_own_character_is_put_back() {
    let mut pair = Pair::new();
    let player = pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(10);
    let start = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    pair.client.runtime.run_source(
        "cheat",
        "game.Players.LocalPlayer.Character.HumanoidRootPart.CFrame = CFrame.new(500, 3.191, 0)",
    );
    pair.frames(10);
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    for axis in [0, 2] {
        assert!(
            (here.position[axis] - start.position[axis]).abs() < 0.01,
            "{here:?}"
        );
    }
    let server_player = pair.server_player();
    let server = pair.server.runtime().model().borrow();
    assert_eq!(root_cframe(&server, server_player), Some(here));
}

/// A connection that loses, repeats and reorders the datagrams it sends, by a
/// fixed sequence, and passes everything else through.
struct Lossy {
    inner: Box<dyn Connection>,
    /// Held back, to go after the next one.
    held: Option<Vec<u8>>,
    seed: u32,
    dropped: u32,
    repeated: u32,
    reordered: u32,
}

impl Lossy {
    fn new(inner: LoopbackConnection) -> Lossy {
        Lossy {
            inner: Box::new(inner),
            held: None,
            seed: 12345,
            dropped: 0,
            repeated: 0,
            reordered: 0,
        }
    }

    fn roll(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.seed >> 16) % 10
    }
}

impl Connection for Lossy {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        if channel == Channel::Reliable {
            return self.inner.send(channel, bytes);
        }
        match self.roll() {
            // Three in ten are lost.
            0..=2 => {
                self.dropped += 1;
                Ok(())
            }
            // Two in ten go twice.
            3 | 4 => {
                self.repeated += 1;
                self.inner.send(channel, bytes)?;
                self.inner.send(channel, bytes)
            }
            // Two in ten go after the next one.
            5 | 6 if self.held.is_none() => {
                self.reordered += 1;
                self.held = Some(bytes.to_vec());
                Ok(())
            }
            _ => {
                self.inner.send(channel, bytes)?;
                match self.held.take() {
                    Some(late) => self.inner.send(channel, &late),
                    None => Ok(()),
                }
            }
        }
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        self.inner.recv(channel)
    }

    fn state(&self) -> ConnectionState {
        self.inner.state()
    }

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
}

#[test]
fn the_servers_copy_converges_though_datagrams_are_lost_repeated_and_reordered() {
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let mut pair = {
        let counts = Rc::clone(&counts);
        Pair::over(place(), move |connection| {
            Box::new(Counting {
                inner: Lossy::new(connection),
                counts,
            })
        })
    };
    let player = pair.join();
    let server_player = pair.server_player();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::D));
    let mut farthest = 0.0f32;
    for _ in 0..90 {
        pair.frames(1);
        // While it walks, the server's copy is never more than a few frames behind.
        let ours = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
        let theirs = root_cframe(&pair.server.runtime().model().borrow(), server_player).unwrap();
        let apart = (0..3)
            .map(|axis| (ours.position[axis] - theirs.position[axis]).powi(2))
            .sum::<f32>()
            .sqrt();
        farthest = farthest.max(apart);
    }
    assert!(farthest < 2.0, "{farthest}");
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::D));
    pair.frames(30);
    // At rest, the last word went where it cannot be lost.
    let here = root_cframe(&pair.client.runtime.model().borrow(), player).unwrap();
    assert!(
        here.position[2] < -15.0 && here.position[0] > 15.0,
        "{here:?}"
    );
    assert_eq!(
        root_cframe(&pair.server.runtime().model().borrow(), server_player),
        Some(here)
    );
    let (datagrams, _, _) = *counts.borrow();
    assert!(datagrams > 80, "{datagrams}");
}

/// Counts what a connection sends: datagrams, their bytes, and reliable bytes.
struct Counting<C: Connection> {
    inner: C,
    counts: Rc<RefCell<(u64, u64, u64)>>,
}

impl<C: Connection> Connection for Counting<C> {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        let mut counts = self.counts.borrow_mut();
        match channel {
            Channel::Unreliable => {
                counts.0 += 1;
                counts.1 += bytes.len() as u64;
            }
            Channel::Reliable => counts.2 += bytes.len() as u64,
        }
        drop(counts);
        self.inner.send(channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        self.inner.recv(channel)
    }

    fn state(&self) -> ConnectionState {
        self.inner.state()
    }

    fn close(&mut self, code: u32, reason: &str) {
        self.inner.close(code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        self.inner.max_datagram_size()
    }

    fn remote_address(&self) -> &str {
        self.inner.remote_address()
    }
}

#[test]
fn loose_parts_are_the_servers_and_the_client_follows_them() {
    let mut place = place();
    let workspace = place.service("Workspace").unwrap();
    let block = place.create("Part").unwrap();
    place.set(block, "Name", Value::string("Block")).unwrap();
    place
        .set(block, "Size", Value::Vector3([2.0, 2.0, 2.0]))
        .unwrap();
    let high = Value::CFrame(CFrame::from_position([10.0, 20.0, 0.0]));
    place.set(block, "CFrame", high).unwrap();
    place.set_parent(block, Some(workspace)).unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    let place_of = |model: &DataModel| {
        let block = find(model, "Workspace.Block").unwrap();
        match model.get(block, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe,
            _ => panic!("a part has a place"),
        }
    };
    for _ in 0..90 {
        pair.frames(1);
        // The client's copy is where the server last said, whatever its own
        // physics would have done.
        let theirs = place_of(&pair.server.runtime().model().borrow());
        let ours = place_of(&pair.client.runtime.model().borrow());
        assert_eq!(ours, theirs);
    }
    // It fell and came to rest on the floor.
    let rest = place_of(&pair.server.runtime().model().borrow());
    assert!((rest.position[1] - 1.0).abs() < 0.1, "{rest:?}");
}

#[test]
fn a_player_walks_a_loose_ball_along_and_the_client_sees_it_roll() {
    let mut place = place();
    let workspace = place.service("Workspace").unwrap();
    let ball = place.create("Part").unwrap();
    place.set(ball, "Name", Value::string("Ball")).unwrap();
    let item = place
        .class_db()
        .enum_item("PartType", "Ball")
        .unwrap()
        .value;
    place
        .set(ball, "Shape", Value::enum_item("PartType", item))
        .unwrap();
    place
        .set(ball, "Size", Value::Vector3([3.0, 3.0, 3.0]))
        .unwrap();
    // On the ground ahead of the spawn location, which the character walks towards.
    let start = Value::CFrame(CFrame::from_position([0.0, 1.5, -12.0]));
    place.set(ball, "CFrame", start).unwrap();
    place.set_parent(ball, Some(workspace)).unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    let place_of = |model: &DataModel| {
        let ball = find(model, "Workspace.Ball").unwrap();
        match model.get(ball, "CFrame") {
            Ok(Value::CFrame(cframe)) => cframe,
            _ => panic!("a part has a place"),
        }
    };
    let rest = place_of(&pair.server.runtime().model().borrow()).position;
    assert!((rest[2] + 12.0).abs() < 0.01, "{rest:?}");

    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    for _ in 0..150 {
        pair.frames(1);
        // The client's copy is where the server last said.
        let theirs = place_of(&pair.server.runtime().model().borrow());
        let ours = place_of(&pair.client.runtime.model().borrow());
        assert_eq!(ours, theirs);
    }
    pair.client.runtime.push_input(InputEvent::KeyUp(Key::W));
    let server = pair.server.runtime().model();
    let server = server.borrow();
    let now = place_of(&server);
    // Pushed well along the way the character walked, and turned as it rolled.
    assert!(now.position[2] < -25.0, "{now:?}");
    assert!(now.rotation[1][1] < 0.99, "{now:?}");
    // The character went where the ball was.
    let player = pair.client.local_player().unwrap();
    let root = in_character(
        &pair.client.runtime.model().borrow(),
        player,
        ROOT_PART_NAME,
    )
    .unwrap();
    let at = match pair.client.runtime.model().borrow().get(root, "CFrame") {
        Ok(Value::CFrame(cframe)) => cframe.position,
        _ => panic!("a root part has a place"),
    };
    assert!(at[2] < -18.0, "{at:?}");
}

/// Not a check: prints what crosses from the client to the server while the
/// character walks, and what a server turn costs then. Run it with `cargo test -p
/// placewright-player --release -- --ignored --nocapture walking`.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_walking() {
    let counts = Rc::new(RefCell::new((0, 0, 0)));
    let mut pair = {
        let counts = Rc::clone(&counts);
        let place = baseplate().unwrap_or_else(place);
        Pair::over(place, move |connection| {
            Box::new(Counting {
                inner: connection,
                counts,
            })
        })
    };
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(60);
    *counts.borrow_mut() = (0, 0, 0);
    pair.client.runtime.push_input(InputEvent::KeyDown(Key::W));
    let mut server_time = 0.0;
    let frames = 600;
    for index in 0..frames {
        // Turn now and then, so that the walk and its animation change.
        if index % 120 == 60 {
            pair.client.runtime.push_input(InputEvent::KeyDown(Key::D));
        }
        if index % 120 == 90 {
            pair.client.runtime.push_input(InputEvent::KeyUp(Key::D));
        }
        let started = std::time::Instant::now();
        pair.server.pump_steps(1);
        server_time += started.elapsed().as_secs_f64();
        pair.client.receive().unwrap();
        pair.client.runtime.step(Pace::step_length());
        pair.client.send().unwrap();
        pair.client.runtime.render_step(Pace::step_length());
    }
    let (datagrams, datagram_bytes, reliable_bytes) = *counts.borrow();
    let seconds = f64::from(frames) / 60.0;
    println!(
        "walking: {:.0} datagrams a second, {:.0} bytes a second of datagrams and {:.0} of reliable messages; a server turn {:.1} microseconds",
        datagrams as f64 / seconds,
        datagram_bytes as f64 / seconds,
        reliable_bytes as f64 / seconds,
        server_time / f64::from(frames) * 1e6
    );
}

/// Two game servers of one process, as the player runs them, share its memory store
/// and messaging hubs: a script on one publishes, and a script on the other hears it
/// and reads what the first put in the memory store.
#[test]
fn game_servers_of_one_process_reach_each_other_through_its_hubs() {
    let messaging = InProcessMessageHub::new();
    let memory = InProcessMemoryHub::new(Box::new(|| 0));
    let network = LoopbackNetwork::new();
    let mut servers = Vec::new();
    for name in ["one", "two"] {
        let listener = network.listen(name).unwrap();
        let (output, sink) = recording();
        let stores = Stores {
            messaging: Box::new(messaging.connect()),
            memory: Box::new(memory.connect()),
            ..stores()
        };
        let server =
            GameServer::start(place(), Box::new(listener), door(), stores, sink, || 0.0).unwrap();
        servers.push((server, output));
    }
    servers[1].0.run_source(
        "listen",
        r#"
        game:GetService("MessagingService"):SubscribeAsync("news", function(message)
            local map = game:GetService("MemoryStoreService"):GetHashMap("shared")
            print(message.Data, map:GetAsync("note"))
        end)
        "#,
    );
    for _ in 0..3 {
        servers[1].0.pump_steps(1);
    }
    servers[0].0.run_source(
        "publish",
        r#"
        game:GetService("MemoryStoreService"):GetHashMap("shared"):SetAsync("note", "noted", 60)
        game:GetService("MessagingService"):PublishAsync("news", "hello")
        "#,
    );
    for _ in 0..10 {
        for (server, _) in &mut servers {
            server.pump_steps(1);
        }
    }
    let heard: Vec<String> = servers[1]
        .1
        .borrow()
        .iter()
        .map(|(_, text)| text.clone())
        .collect();
    assert_eq!(heard, ["hello noted"]);
    assert!(servers[0].1.borrow().is_empty());
}

/// The terrain reaches a client whole: its grid, its colours and its water, so the
/// client draws the same terrain as the server holds.
#[test]
fn the_client_draws_the_terrain_from_replicated_data_alone() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/04-terrain/Terrain.rbxlx");
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    let mut place = placewright_place::load(&bytes, &classes).unwrap();
    // The place streams, which sends only the terrain near the player; here the
    // whole of it is to cross.
    let workspace = place.service("Workspace").unwrap();
    place
        .set_unchecked(workspace, "StreamingEnabled", Value::Bool(false))
        .unwrap();
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();

    let theirs = server.runtime().model().borrow();
    let ours = client.runtime.model().borrow();
    let workspace = |model: &DataModel| {
        let workspace = model.service("Workspace").unwrap();
        model
            .find_first_child_of_class(workspace, "Terrain")
            .unwrap()
            .unwrap()
    };
    let (server_terrain, client_terrain) = (workspace(&theirs), workspace(&ours));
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
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/04-terrain/Terrain.rbxlx");
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    let place = placewright_place::load(&bytes, &classes).unwrap();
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

/// The kinds of work spread over frames take turns at a frame's budget, skipping
/// those with none; a later kind has what is left once the one whose turn it is is
/// done, and an earlier one never has it.
#[test]
fn the_work_spread_over_frames_takes_turns() {
    use crate::Work;
    let every = |_: Work| true;
    let mut turn = Work::Graphics;
    let mut turns = Vec::new();
    for _ in 0..4 {
        turn = turn.next(every).unwrap();
        turns.push(turn);
    }
    assert!(turns == [Work::Body, Work::Mesh, Work::Images, Work::Graphics]);
    // Only the mesh has work: it has every turn.
    let mesh = |work: Work| work == Work::Mesh;
    assert!(Work::Body.next(mesh) == Some(Work::Mesh));
    assert!(Work::Mesh.next(mesh) == Some(Work::Mesh));
    assert!(Work::Images.next(|_| false).is_none());
    // In the body's turn, with the body done, the mesh and the images may work.
    let done = |work: Work| work != Work::Body;
    assert!(Work::may(Work::Mesh, Some(Work::Body), done));
    assert!(Work::may(Work::Images, Some(Work::Body), done));
    // With the body not done, neither may; nor may the body in the images' turn.
    assert!(!Work::may(Work::Mesh, Some(Work::Body), every));
    assert!(!Work::may(Work::Body, Some(Work::Images), |work| work != Work::Images));
    // With no one's turn, all may.
    assert!(Work::may(Work::Body, None, every));
}

/// The frames of play are summed up by part, a frame without a part counting none of
/// it, and the frames before play are left out.
#[test]
fn the_frames_of_play_are_summed_up_by_part() {
    use crate::dev::timings::{Timings, PLAYING};
    use std::time::Duration;
    let ms = Duration::from_millis;
    let mut timings = Timings::new(true);
    timings.part("draw", || ());
    timings.frame(ms(500), "loading");
    assert!(timings.summary().is_empty());
    for n in 1..=20u64 {
        timings.part("client", || ());
        if n % 2 == 0 {
            // Its share is put in by hand below, through the frame's length.
            timings.part("graphics", || ());
        }
        timings.frame(ms(n), PLAYING);
    }
    let summary = timings.summary();
    assert!(
        summary[0].starts_with("over 20 frames of play"),
        "{summary:?}"
    );
    // 1 to 20 ms: a mean of 10.5, a median of 10, a 95th percentile of 19, 20 the worst.
    let frame: Vec<&str> = summary[1].split_whitespace().collect();
    assert_eq!(frame, ["frame", "10.50", "10.00", "19.00", "20.00"]);
    let names: Vec<&str> = summary[2..]
        .iter()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(names, ["client", "graphics"]);
}

/// `--timings` asks for the load's timeline.
#[test]
fn timings_are_asked_for_with_a_flag() {
    let args = |list: &[&str]| list.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    assert!(
        crate::parse(&args(&["place.rbxlx", "--timings"]))
            .unwrap()
            .timings
    );
    assert!(!crate::parse(&args(&["place.rbxlx"])).unwrap().timings);
}

/// `--quality` fixes a level or has it picked. Without it a window's is picked, and a
/// hidden run draws all there is, so its pictures are the same on any machine.
#[test]
fn the_quality_is_automatic_unless_fixed_or_hidden() {
    use placewright_render::{Level, Quality};
    let quality = |list: &[&str]| {
        let args: Vec<String> = list.iter().map(|arg| arg.to_string()).collect();
        crate::parse(&args).map(|options| options.quality)
    };
    let place = "place.rbxlx";
    assert_eq!(quality(&[place]), Ok(Quality::Automatic));
    let all = Ok(Quality::Fixed(Level::HIGHEST));
    assert_eq!(quality(&[place, "--hidden"]), all);
    let auto = quality(&[place, "--hidden", "--quality", "auto"]);
    assert_eq!(auto, Ok(Quality::Automatic));
    let three = Quality::Fixed(Level::new(3).unwrap());
    assert_eq!(quality(&[place, "--quality", "3"]), Ok(three));
    assert!(quality(&[place, "--quality", "11"]).is_err());
    assert!(quality(&[place, "--quality"]).is_err());
}

/// A client whose host builds the terrain's body a little each frame runs no steps
/// until it is built whole, and then runs them; a budget holds each frame's share.
#[test]
fn a_client_builds_its_terrain_under_a_budget_and_steps_once_it_is_built() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/04-terrain/Terrain.rbxlx");
    let bytes = std::fs::read(path).unwrap();
    let classes = Rc::new(placewright_classdata::class_db());
    let mut place = placewright_place::load(&bytes, &classes).unwrap();
    let workspace = place.service("Workspace").unwrap();
    place
        .set_unchecked(workspace, "StreamingEnabled", Value::Bool(false))
        .unwrap();
    let network = LoopbackNetwork::new();
    let listener = network.listen("game").unwrap();
    let mut server =
        GameServer::start(place, Box::new(listener), door(), stores(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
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

/// The constraints place, driven by its own script: the client sees what the server's
/// physics did with it, and reads the same measures from its constraints.
#[test]
fn the_client_follows_the_constraints_place() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/08-constraints/Constraints.rbxlx");
    let classes = Rc::new(placewright_classdata::class_db());
    let place = placewright_place::load(&std::fs::read(path).unwrap(), &classes).unwrap();
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    // Past the servo's first turn, at two seconds, and the time it takes.
    pair.frames(200);
    assert_eq!(pair.server_printed(), Vec::<String>::new());
    assert_eq!(pair.printed(), Vec::<String>::new());
    let theirs = pair.server.runtime().model().borrow();
    let ours = pair.client.runtime.model().borrow();
    let measure = |model: &DataModel, path: &str, property: &str| {
        let id = find(model, &format!("Workspace.Stations.{path}")).unwrap();
        match placewright_core::constraint::worked_out(model, id, property) {
            Some(Value::Number(n)) => n,
            other => panic!("{path}: {other:?}"),
        }
    };
    for (path, property) in [
        ("07 HingeConstraint: servo.Servo", "CurrentAngle"),
        ("08 PrismaticConstraint.Slide", "CurrentPosition"),
        ("10 SpringConstraint.Free", "CurrentLength"),
        ("14 RodConstraint.Lean", "CurrentDistance"),
    ] {
        let (there, here) = (
            measure(&theirs, path, property),
            measure(&ours, path, property),
        );
        assert!((there - here).abs() < 0.01, "{path}: {there} and {here}");
    }
    let turned = measure(&ours, "07 HingeConstraint: servo.Servo", "CurrentAngle");
    assert!((turned - 60.0).abs() < 1.0, "{turned}");
    let servo = "Workspace.Stations.07 HingeConstraint: servo.Servo";
    let target = ours.get(find(&ours, servo).unwrap(), "TargetAngle");
    assert_eq!(target, Ok(Value::Number(60.0)));
}

/// A part welded to a character's hand goes where the hand is, on both sides.
#[test]
fn a_part_welded_to_a_hand_goes_with_it() {
    let mut pair = Pair::new();
    let player = pair.join();
    pair.client.start_scripts(Wanted::ALL).unwrap();
    pair.frames(30);
    let server_player = pair.server_player();
    {
        let mut model = pair.server.runtime().model().borrow_mut();
        let hand = in_character(&model, server_player, "RightHand").expect("a hand");
        let Ok(Value::CFrame(at)) = model.get(hand, "CFrame") else {
            panic!("a hand has a place");
        };
        let workspace = model.service("Workspace").unwrap();
        let held = model.create("Part").unwrap();
        for (name, value) in [
            ("Name", Value::string("Held")),
            ("Size", Value::Vector3([0.4, 0.4, 3.0])),
            ("CanCollide", Value::Bool(false)),
            (
                "CFrame",
                Value::CFrame(at.times(&CFrame::from_position([0.0, 0.0, -1.5]))),
            ),
        ] {
            model.set(held, name, value).unwrap();
        }
        model.set_parent(held, Some(workspace)).unwrap();
        let weld = model.create("WeldConstraint").unwrap();
        model
            .set(weld, "Part0", Value::Instance(Some(hand)))
            .unwrap();
        model
            .set(weld, "Part1", Value::Instance(Some(held)))
            .unwrap();
        model.set_parent(weld, Some(held)).unwrap();
    }
    pair.frames(60);
    let apart = |model: &DataModel, player: InstanceId| {
        let hand = in_character(model, player, "RightHand").unwrap();
        let held = find(model, "Workspace.Held").expect("the held part");
        let at = |id| match model.get(id, "CFrame") {
            Ok(Value::CFrame(at)) => at,
            _ => panic!("a part has a place"),
        };
        let off = at(hand).inverse().times(&at(held)).position;
        placewright_core::constraint::length([off[0], off[1], off[2] + 1.5])
    };
    let there = apart(&pair.server.runtime().model().borrow(), server_player);
    assert!(there < 0.001, "{there} studs off on the server");
    let here = apart(&pair.client.runtime.model().borrow(), player);
    assert!(here < 0.2, "{here} studs off on the client");
}
