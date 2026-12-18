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
use placewright_script::{InputEvent, Key, OutputLevel, User};
use placewright_starter::defaults::Wanted;
use placewright_transport::LoopbackNetwork;

use crate::client::Client;
use crate::pace::Pace;
use crate::server::GameServer;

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
        let server = GameServer::start(place(), Box::new(listener), quiet, || 0.0).unwrap();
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
        self.client.join(&user()).unwrap();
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
        // Before anything has crossed, the client has the root and the empty
        // `Workspace` its runtime makes for the `workspace` global.
        let model = pair.client.runtime.model().borrow();
        let services = model.children(model.root()).unwrap();
        assert_eq!(services.len(), 1);
        assert_eq!(&*model.class_name(services[0]).unwrap(), "Workspace");
        assert!(model.children(services[0]).unwrap().is_empty());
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
    // is but the root.
    let count = |model: &DataModel, skip: &[&str]| {
        let services = model.children(model.root()).unwrap();
        let kept = services.into_iter().filter(|service| {
            let class = model.class_name(*service).unwrap();
            !skip.contains(&&*class)
        });
        kept.map(|service| 1 + model.descendants(service).unwrap().len())
            .sum::<usize>()
    };
    let told = count(&server, &["ServerScriptService", "ServerStorage"]);
    assert_eq!(pair.client.replicated(), told);
    assert_eq!(count(&client, &[]), told);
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
            let mut server = GameServer::start(place(), Box::new(listener), quiet, || 0.0).unwrap();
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
    client.join(&user()).unwrap();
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
