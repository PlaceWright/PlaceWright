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
use placewright_roles::{GameId, PlaceId, Seat, ServerId, Ticket, TicketIssuer, UserId};
use placewright_script::{InputEvent, Key, OutputLevel, User};
use placewright_starter::defaults::Wanted;
use placewright_ticket::{Clock, TicketGate, TicketSigner};
use placewright_transport::LoopbackNetwork;

use crate::client::Client;
use crate::pace::Pace;
use crate::server::{Door, GameServer};

mod join;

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
}

impl Pair {
    fn new() -> Pair {
        let network = LoopbackNetwork::new();
        let listener = network.listen("game").unwrap();
        let server = GameServer::start(place(), Box::new(listener), door(), quiet, || 0.0).unwrap();
        let connection = network.connect("game").unwrap();
        let (output, sink) = recording();
        let client = Client::new(Box::new(connection), sink, || 0.0).unwrap();
        Pair {
            server,
            client,
            output,
        }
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
    // services and what is in them, and its copy of the default scripts: three in
    // the starter containers, two in the player's `PlayerScripts` and one in the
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
    let told = count(&server, &["ServerScriptService", "ServerStorage"]) - 6;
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
        first.HumanoidRootPart.CFrame = CFrame.new(0, -495, 0)
        "#,
    );
    // A client cannot load a character.
    let refused =
        "false watch:9: LoadCharacter failed: a character can only be loaded by the game server";
    assert_eq!(pair.printed(), [refused]);

    // It falls on the client. The server hears where it is, takes its parts away,
    // and the client's copy dies of it.
    pair.frames(30);
    assert_eq!(pair.printed()[1..], ["died"]);
    assert_eq!(
        root_position(&pair.client.runtime.model().borrow(), player),
        None
    );

    // Half a second later the server has made another, and it has arrived.
    pair.frames(40);
    let expected = ["died", "removing true", "added true true"];
    assert_eq!(pair.printed()[1..], expected);
    let server = pair.server.runtime().model().borrow();
    let server_player = server.children(server.service("Players").unwrap()).unwrap()[0];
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
                GameServer::start(place(), Box::new(listener), door(), quiet, || 0.0).unwrap();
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
        .join("../../places/01-baseplate/Baseplate.rbxl");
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
    let mut server = GameServer::start(place, Box::new(listener), door(), quiet, || 0.0).unwrap();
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
    let mut server = GameServer::start(place, Box::new(listener), door(), quiet, || 0.0).unwrap();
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
    let mut server = GameServer::start(place, Box::new(listener), door(), quiet, || 0.0).unwrap();
    let connection = network.connect("game").unwrap();
    let (output, sink) = recording();
    let mut client = Client::new(Box::new(connection), sink, || 0.0).unwrap();
    client.join(&ticket(&user())).unwrap();
    server.pump_steps(0);
    client.receive().unwrap();
    let player = client.local_player().unwrap();

    const SERVER_HAS: [&str; 9] = [
        "StarterPlayer.StarterPlayerScripts.DefaultControl",
        "StarterPlayer.StarterPlayerScripts.DefaultCamera",
        "StarterPlayer.StarterCharacterScripts.DefaultAnimate",
        "Players.Ada.PlayerScripts.DefaultControl",
        "Players.Ada.PlayerScripts.DefaultCamera",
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
            assert_eq!(find(&ours, path).is_some(), index >= 6, "{path}");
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
        assert_eq!(ours.children(scripts).unwrap().len(), 3);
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
    assert_eq!(theirs.children(scripts).unwrap().len(), 3);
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
    let mut server = GameServer::start(place, Box::new(listener), door(), quiet, || 0.0).unwrap();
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
    let mut server = GameServer::start(place(), Box::new(listener), door(), quiet, || 0.0).unwrap();
    let mut clients = Vec::new();
    for name in ["Ada", "Bob"] {
        let connection = network.connect("game").unwrap();
        let mut client = Client::new(Box::new(connection), quiet, || 0.0).unwrap();
        let user = User {
            name: name.to_owned(),
            display_name: name.to_owned(),
            user_id: name.len() as i64,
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
