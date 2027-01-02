//! The inspector on a game server and a client in this thread, with no window.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use egui::{pos2, Context, RawInput, Rect};
use placewright_client::Client;
use placewright_core::{DataModel, InstanceId};
use placewright_native::clock::GameClock;
use placewright_player::tool::{Started, WindowTool};
use placewright_roles::{
    GameId, InProcessMemoryHub, InProcessMessageHub, MemoryDataStore, PlaceId, Seat, ServerId,
    TicketIssuer, UserId,
};
use placewright_script::{InputEvent, Key, MouseButton, OutputLevel, Stores};
use placewright_server::host::Beside;
use placewright_server::server::{Door, GameServer};
use placewright_starter::defaults::Wanted;
use placewright_ticket::{Clock, TicketGate, TicketSigner};
use placewright_transport::LoopbackNetwork;

use crate::look::{number, Look};
use crate::panel::{Inspector, Options};
use crate::say::{Answer, PassedKind, Side, ToWindow, What, Which};
use crate::{wire, Hub};

const GAME: GameId = GameId(9);
const PLACE: PlaceId = PlaceId(8);
const SERVER: ServerId = ServerId(7);
const SEED: [u8; 32] = [5; 32];

fn clock() -> Clock {
    Box::new(|| 1_000_000)
}

/// A project whose server and client each say something else of a door, and that has remotes.
fn project(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("pw-inspect-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    for (file, text) in [
        (
            "default.project.json",
            r#"{ "name": "Shop", "tree": { "$className": "DataModel",
                "ServerScriptService": { "$path": "server" },
                "ReplicatedStorage": {
                    "Buy": { "$className": "RemoteEvent" },
                    "Price": { "$className": "RemoteFunction" } },
                "StarterPlayer": { "StarterPlayerScripts": { "$path": "client" } },
                "StarterGui": { "Menu": { "$className": "ScreenGui" } },
                "Workspace": { "Door": { "$className": "Part",
                    "$properties": { "Anchored": true } } } } }"#,
        ),
        (
            "server/Main.server.luau",
            "local storage = game.ReplicatedStorage
            workspace.Door:SetAttribute('Owner', 'server')
            storage.Price.OnServerInvoke = function() return 25 end
            storage.Buy.OnServerEvent:Connect(function(player, what)
                storage.Buy:FireClient(player, 'bought', what)
            end)
            local made = Instance.new('Folder')
            made.Name = 'Made'
            made.Parent = workspace",
        ),
        (
            "client/Shop.client.luau",
            "local storage = game.ReplicatedStorage
            local door = workspace:WaitForChild('Door')
            door.Transparency = 0.5
            while true do
                storage.Buy:FireServer('sword', { count = 2 })
                storage.Price:InvokeServer('sword')
                task.wait(0.1)
            end",
        ),
    ] {
        let file = folder.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    folder
}

struct Played {
    server: GameServer,
    client: Client,
    beside: Box<dyn Beside>,
    hub: Hub,
    clock: GameClock,
}

fn quiet(_: OutputLevel, _: &str) {}

impl Played {
    fn of(folder: &Path) -> Played {
        let classes = Rc::new(placewright_classdata::class_db());
        let alone = placewright_project::alone(folder);
        let opened = alone.open(&classes).unwrap();
        let clock = GameClock::default();
        let hub = Hub::apart(clock.clone(), None);
        let beside = hub.server_tool().started(Started {
            place: PLACE,
            alone: &alone,
            file: None,
            sources: opened.sources,
            numbers: opened.numbers,
            clock: &clock,
        });
        let mut signer = TicketSigner::from_seed(SEED, self::clock());
        let door = Door {
            max_players: None,
            player_list: true,
            gate: TicketGate::new(&signer.key(), GAME, PLACE, SERVER, self::clock()).unwrap(),
            notices: Box::new(|_| {}),
            job: "job".to_owned(),
            private_server: String::new(),
            replies: None,
        };
        let stores = Stores {
            game: GAME,
            data: Box::new(MemoryDataStore::new()),
            messaging: Box::new(InProcessMessageHub::new().connect()),
            memory: Box::new(InProcessMemoryHub::new(Box::new(|| 0)).connect()),
            unix_ms: Box::new(|| 1_000_000),
            outside: Default::default(),
        };
        let network = LoopbackNetwork::new();
        let listener = Box::new(network.listen("game").unwrap());
        let model = opened.model;
        let sink = Box::new(quiet);
        let server = GameServer::start(model, listener, door, stores, sink, || 0.0).unwrap();
        let connection = Box::new(network.connect("game").unwrap());
        let client = Client::new(connection, Box::new(quiet), || 0.0).unwrap();
        let mut played = Played {
            server,
            client,
            beside,
            hub,
            clock,
        };
        let seat = Seat {
            game: GAME,
            place: PLACE,
            server: SERVER,
            user: UserId(42),
            name: "Ada".to_owned(),
            display_name: "Ada".to_owned(),
            arrival: None,
        };
        played.client.join(&signer.issue(&seat)).unwrap();
        played.server.pump_steps(0);
        for _ in 0..1000 {
            played.client.receive().unwrap();
            if played.client.local_player().is_some() {
                break;
            }
        }
        played.client.start_scripts(Wanted::ALL).unwrap();
        played
    }

    fn frame(&mut self) {
        self.server.pump_steps(1);
        self.beside.turn(&self.server);
        self.client.frame(1, 1.0 / 60.0).unwrap();
    }
}

/// All of a tree in words, and how often anything in it was changed.
fn whole(model: &DataModel) -> (String, u64) {
    let look = Look {
        model,
        net: &|_| None,
        named: &|_| None,
    };
    let mut all: Vec<InstanceId> = model.instances().collect();
    all.sort_by_key(|id| number(*id));
    let told = all.into_iter().map(|id| format!("{:?}\n", look.about(id)));
    (told.collect(), model.below_revision(model.root()).unwrap())
}

/// A window that is laid out and not drawn.
struct Window {
    panel: Inspector,
    context: Context,
    time: f64,
    clock: GameClock,
}

impl Window {
    fn of(played: &Played) -> Window {
        let link = played.hub.link(1);
        Window {
            panel: Inspector::new(link, 1, true, Options::default()),
            context: Context::default(),
            time: 0.0,
            clock: GameClock::default(),
        }
    }

    fn frame(&mut self, client: &Client) {
        self.time += 1.0 / 60.0;
        self.panel.turn(client, &self.clock);
        if !self.panel.is_open() {
            return;
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 720.0))),
            time: Some(self.time),
            focused: true,
            ..RawInput::default()
        };
        let (panel, clock) = (&mut self.panel, &self.clock);
        let mut out = (self.context).run_ui(input, |ui| panel.show(ui, client, clock, true));
        // Nothing draws it.
        out.textures_delta.clear();
    }

    fn key(&mut self, key: Key) -> bool {
        self.panel.takes(&InputEvent::KeyDown(key), [0.0; 2])
    }
}

#[test]
fn looking_at_a_game_changes_nothing_in_it() {
    let folder = project("same");
    let run = |looks: bool| {
        let mut played = Played::of(&folder);
        let mut window = Window::of(&played);
        for n in 0..90 {
            if looks && n == 5 {
                assert!(window.key(Key::F8));
            }
            if looks && n == 20 {
                let model = played.server.runtime().model().borrow();
                let door = model.children(model.service("Workspace").unwrap());
                let door = *door.unwrap().last().unwrap();
                let net = played.server.net_name(door).map(|name| name.0);
                drop(model);
                window.panel.look_at_server(number(door), net);
            }
            let revision = |model: &DataModel| model.below_revision(model.root()).unwrap();
            let before = revision(&played.client.runtime.model().borrow());
            window.frame(&played.client);
            let after = revision(&played.client.runtime.model().borrow());
            assert_eq!(before, after);
            played.frame();
        }
        assert_eq!(window.panel.is_open(), looks);
        assert_eq!(window.panel.has_looked(), looks);
        let server = whole(&played.server.runtime().model().borrow());
        let client = whole(&played.client.runtime.model().borrow());
        (server, client)
    };
    let (alone, looked_at) = (run(false), run(true));
    assert_eq!(alone.0 .1, looked_at.0 .1, "the server's tree was changed");
    assert_eq!(alone.1 .1, looked_at.1 .1, "the client's tree was changed");
    assert!(alone == looked_at, "something in the trees is not the same");
    std::fs::remove_dir_all(folder).unwrap();
}

/// Asks the server over a link and has it answer.
fn asked(played: &mut Played, link: &crate::Link, side: Side, what: What) -> Answer {
    (link.send)(crate::say::ToHub::Ask {
        number: 1,
        side,
        what,
    });
    played.beside.turn(&played.server);
    loop {
        if let ToWindow::Answer { answer, .. } = link.from.try_recv().unwrap() {
            return answer;
        }
    }
}

#[test]
fn both_sides_values_are_seen_and_the_file_it_came_from() {
    let folder = project("both");
    let mut played = Played::of(&folder);
    (0..30).for_each(|_| played.frame());
    let link = played.hub.link(2);
    let Ok(ToWindow::State(state)) = link.from.try_recv() else {
        panic!("a window is told at once how the game is");
    };
    let server = Side::Server(state.servers[0].number);
    let found = |played: &mut Played, search: &str| {
        let what = What::Rows {
            open: Vec::new(),
            search: search.to_owned(),
        };
        let Answer::Rows { rows, .. } = asked(played, &link, server, what) else {
            panic!("no rows");
        };
        rows
    };
    let door = found(&mut played, "door")[0].clone();
    assert_eq!(
        (door.class.as_str(), door.within.as_str()),
        ("Part", "Workspace")
    );
    let mut window = Window::of(&played);
    window.key(Key::F8);
    window.frame(&played.client);
    window.panel.look_at_server(door.own, door.net);
    for _ in 0..3 {
        window.frame(&played.client);
        played.frame();
    }
    window.frame(&played.client);
    let differs = window.panel.differing();
    let is = |name: &str, server: &str, player: &str| {
        let wanted = (name.to_owned(), server.to_owned(), player.to_owned());
        assert!(differs.contains(&wanted), "{differs:?}");
    };
    is("Transparency", "0", "0.5");
    assert_eq!(differs.len(), 1, "{differs:?}");

    let file = |played: &mut Played, which: Which| {
        let Answer::About(about) = asked(played, &link, server, What::About(which)) else {
            panic!("no answer");
        };
        let file = about.unwrap().file?;
        Some((file.file.replace('\\', "/"), file.part))
    };
    let of = |file: &str, part: &str| Some((file.to_owned(), part.to_owned()));
    let door = file(&mut played, Which::Own(door.own));
    assert_eq!(door, of("default.project.json", "a node of it"));
    let main = found(&mut played, "main")[0].own;
    let main = file(&mut played, Which::Own(main));
    assert_eq!(main, of("server/Main.server.luau", ""));
    let made = found(&mut played, "made")[0].own;
    assert_eq!(file(&mut played, Which::Own(made)), None);
    // A client's own copy is known by what it is a copy of.
    let copy = ["Players", "Ada", "PlayerGui", "Menu"].map(str::to_owned);
    let menu = file(&mut played, Which::Copy(copy.to_vec()));
    assert_eq!(menu, of("default.project.json", "a node of it"));
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn remotes_are_told_of_as_they_pass_once_somebody_looks() {
    let folder = project("remotes");
    let mut played = Played::of(&folder);
    (0..30).for_each(|_| played.frame());
    let link = played.hub.link(1);
    let server = Side::Server(1);
    let remotes = |played: &mut Played| {
        let Answer::Remotes(passed) = asked(played, &link, server, What::Remotes { after: 0 })
        else {
            panic!("no remotes");
        };
        passed
    };
    assert_eq!(remotes(&mut played), [], "nobody looked before");
    (0..30).for_each(|_| played.frame());
    let passed = remotes(&mut played);
    let has = |kind: PassedKind, to_server: bool, remote: &str, args: &str| {
        let is = passed.iter().any(|it| {
            (it.kind, it.to_server, &*it.remote, &*it.args) == (kind, to_server, remote, args)
                && it.player.as_deref() == Some("Ada")
        });
        assert!(is, "{args}: {passed:#?}");
    };
    has(
        PassedKind::Fired,
        true,
        "ReplicatedStorage.Buy",
        "\"sword\", {count = 2}",
    );
    has(
        PassedKind::Fired,
        false,
        "ReplicatedStorage.Buy",
        "\"bought\", \"sword\"",
    );
    has(
        PassedKind::Invoked,
        true,
        "ReplicatedStorage.Price",
        "\"sword\"",
    );
    has(PassedKind::Returned, false, "ReplicatedStorage.Price", "25");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_search_is_typed_in_and_the_game_hears_what_is_not_the_inspectors() {
    let folder = project("typed");
    let played = Played::of(&folder);
    let mut window = Window::of(&played);
    let press = InputEvent::MouseButtonDown(MouseButton::Left);
    assert!(!window.panel.takes(&press, [1000.0, 70.0]));
    assert!(window.key(Key::F8) && window.panel.has_pointer());
    window.frame(&played.client);
    assert!(window.panel.takes(&press, [1000.0, 70.0]));
    assert!(!window.key(Key::W), "nothing is typed in yet");
    // A press on the game is the game's, and so is the pointer then.
    assert!(!window.panel.takes(&press, [100.0, 70.0]));
    assert!(window.panel.is_open() && !window.panel.has_pointer());
    assert!(window.key(Key::F8) && !window.panel.is_open());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_window_in_another_process_follows_the_servers_clock() {
    let folder = project("clock");
    let played = Played::of(&folder);
    let mut window = Window::of(&played);
    window.frame(&played.client);
    let control = |control| {
        let link = played.hub.link(2);
        (link.send)(crate::say::ToHub::Control(control));
    };
    control(crate::say::Control::Pause);
    window.frame(&played.client);
    assert!(played.clock.stands() && window.clock.stands());
    for n in 1..=3 {
        control(crate::say::Control::Step);
        window.frame(&played.client);
        assert_eq!((played.clock.steps(), window.clock.steps()), (n, n));
    }
    control(crate::say::Control::Resume);
    window.frame(&played.client);
    assert!(!played.clock.stands() && !window.clock.stands());
    std::fs::remove_dir_all(folder).unwrap();
}

/// Any program of this computer can knock, and a web page in its browser too.
#[test]
fn nobody_without_the_secret_is_answered() {
    use std::io::{Read, Write};
    let hub = Hub::apart(GameClock::default(), None);
    let (address, secret) = wire::listen(&hub).unwrap();
    let wrong = format!("placewright-inspector-1{}", "0".repeat(secret.len()));
    let page = format!(
        "GET / HTTP/1.1\r\nHost: {address}\r\n\r\n{}",
        " ".repeat(200)
    );
    for knock in [wrong, page] {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream.write_all(knock.as_bytes()).unwrap();
        let mut said = Vec::new();
        // It is closed, which some systems tell as an error.
        let _ = stream.read_to_end(&mut said);
        assert_eq!(said, b"");
    }
    let meeting = |secret: String| wire::Meeting {
        join: String::new(),
        inspector: address,
        secret,
    };
    let link = wire::connect(&meeting(secret), 3).unwrap();
    let wait = Duration::from_secs(20);
    let Ok(ToWindow::State(state)) = link.from.recv_timeout(wait) else {
        panic!("one with the secret is not told how the game is");
    };
    assert_eq!(state.players, [3]);
    let link = wire::connect(&meeting("0".repeat(64)), 4).unwrap();
    assert!(link.from.recv_timeout(wait).is_err());
}
