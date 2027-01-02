//! Teleports between the places of a game of two, made here: the same scripts and the
//! same players' ends of it with every role in this process, with friends on real
//! sockets, and with a coordinator and game servers in processes of their own.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use placewright_assets::{content, write_bundle, write_folder};
use placewright_http::{GamePublicKey, PUBLIC_FILE};
use placewright_pack::image::Effort;
use placewright_pack::{PackBuilder, Place, Sides};
use placewright_roles::BUILD_ID;
use placewright_testkit::process::{build_folder, folder, Process, PATIENCE};

use super::*;
use crate::session::join::{Join, Joined, Progress};
use crate::session::pack::Found;
use crate::session::roles::{JoinWays, PlaceFrom, Places, Roles, ServerSetup, Target};

const TEST_GAME: u64 = 5;
const LOBBY: u64 = 101;
const ARENA: u64 = 102;

/// The scripts of a place: its server's, its client's, and one of `ReplicatedFirst`.
struct Scripts {
    server: &'static str,
    client: &'static str,
    first: &'static str,
}

/// A place with a floor, its usual spawn, one far off named `Far`, and those scripts.
fn place_with(scripts: &Scripts) -> DataModel {
    let mut model = place();
    placewright_testworld::spawn_location(&mut model, "Far", [200.0, 0.5, 0.0]);
    model.create_service("ReplicatedStorage").unwrap();
    let starter = model.create_service("StarterPlayer").unwrap();
    let players_scripts = model.create_unchecked("StarterPlayerScripts").unwrap();
    model.set_parent(players_scripts, Some(starter)).unwrap();
    let own = model.create_service("ServerScriptService").unwrap();
    let first = model.create_service("ReplicatedFirst").unwrap();
    for (parent, class, source) in [
        (own, "Script", scripts.server),
        (players_scripts, "LocalScript", scripts.client),
        (first, "LocalScript", scripts.first),
    ] {
        let script = model.create(class).unwrap();
        model
            .set_unchecked(script, "Source", Value::string(source))
            .unwrap();
        model.set_parent(script, Some(parent)).unwrap();
    }
    model
}

/// The pack of the game of both places.
fn game(lobby: &Scripts, arena: &Scripts, most: u32) -> PackBuilder {
    let mut builder = content::engine_with(Effort::Quick).unwrap();
    for (id, scripts) in [(LOBBY, lobby), (ARENA, arena)] {
        let mut model = place_with(scripts);
        content::add_place(&mut builder, id, &mut model).unwrap();
        content::add_place_view(&mut builder, id, &mut model).unwrap();
    }
    content::set_start(&mut builder, LOBBY);
    let named = |id, start| Place {
        id,
        max_players: most,
        start,
    };
    builder.set_places(TEST_GAME, vec![named(LOBBY, true), named(ARENA, false)]);
    builder
}

/// A fresh folder for a test.
fn files(name: &str) -> PathBuf {
    folder(build_folder(), "test-files/teleports", name)
}

/// What a player's program starts the game's servers with: its pack, in `folder`.
fn setup(folder: &Path, game: &PackBuilder) -> ServerSetup {
    let pack = game.build(BUILD_ID, Sides::BOTH).unwrap();
    let file = folder.join("game.pwpack");
    write_bundle(&pack, &file).unwrap();
    ServerSetup {
        places: Places::of(Some(&pack.index)),
        place: PlaceFrom::Pack {
            name: "teleports".to_owned(),
            found: Found::Given(file.display().to_string()),
        },
        scripts: Vec::new(),
        sells: Default::default(),
        outside: Default::default(),
        failed: Arc::new(AtomicBool::new(false)),
        lag: Duration::ZERO,
    }
}

/// One player, wherever its teleports take it.
struct Traveller {
    roles: Roles,
    join: Option<Join>,
    joined: Option<Box<Joined>>,
    output: placewright_testworld::Output,
    /// The `JobId` of each server it has been let into.
    servers: Vec<String>,
}

impl Traveller {
    fn new(mut roles: Roles) -> Traveller {
        let target = Target {
            game: GameId(TEST_GAME),
            place: PlaceId(LOBBY),
        };
        let join = Join::start(&mut *roles.coordinator, target.game, target.place, 0.0);
        Traveller {
            roles,
            join: Some(join),
            joined: None,
            output: Default::default(),
            servers: Vec::new(),
        }
    }

    /// One frame, as the window's.
    fn frame(&mut self) {
        if let Some(join) = &mut self.join {
            let output = Rc::clone(&self.output);
            let mut make = |connection| {
                let output = Rc::clone(&output);
                let started = Instant::now();
                Client::new(
                    connection,
                    move |level: OutputLevel, text: &str| {
                        output.borrow_mut().push((level, text.to_owned()));
                    },
                    move || started.elapsed().as_secs_f64(),
                )
            };
            let Roles {
                coordinator,
                connector,
                ..
            } = &mut self.roles;
            match join.poll(&mut **coordinator, &mut **connector, &mut make, 0.0) {
                Progress::Going(_) => {}
                Progress::Failed(words) => panic!("{words}; {:?}", self.output.borrow()),
                Progress::Joined(mut joined) => {
                    joined.client.start_scripts(Wanted::ALL).unwrap();
                    let model = joined.client.runtime.model().borrow();
                    let job = model.read(model.root()).text("JobId").unwrap();
                    self.servers.push(job.to_string());
                    drop(model);
                    self.joined = Some(joined);
                    self.join = None;
                }
            }
        }
        let Some(joined) = &mut self.joined else {
            return;
        };
        if let Err(words) = joined.client.frame(1, Pace::step_length()) {
            panic!("{words}; {:?}", self.output.borrow());
        }
        if let Some(departure) = joined.client.take_departure() {
            let user = joined.user;
            self.joined = None;
            self.join = Some(Join::follow(departure, user));
        }
    }

    fn said(&self, text: &str) -> bool {
        self.output.borrow().iter().any(|(_, line)| line == text)
    }

    fn lines(&self) -> Vec<String> {
        let output = self.output.borrow();
        output.iter().map(|(_, line)| line.clone()).collect()
    }
}

/// Plays them all until each has said the line, in frames of 5 milliseconds.
fn until_said(travellers: &mut [&mut Traveller], text: &str) {
    let started = Instant::now();
    while !travellers.iter().all(|one| one.said(text)) {
        for one in travellers.iter_mut() {
            one.frame();
        }
        assert!(
            started.elapsed() < PATIENCE,
            "nobody said {text:?}: {:?}",
            travellers.iter().map(|one| one.lines()).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Prints what the server set on the player, as it is set.
const TELL: &str = r#"
    local player = game.Players.LocalPlayer
    local function tell()
        local text = player:GetAttribute("Told")
        if text then print(text) end
    end
    player:GetAttributeChangedSignal("Told"):Connect(tell)
    tell()
"#;

/// The lobby sends each newcomer on, and says what one who comes back brought.
const LOBBY_SENDS: Scripts = Scripts {
    server: r#"
        local teleports = game:GetService("TeleportService")
        local ready = Instance.new("RemoteEvent")
        ready.Name = "Ready"
        ready.Parent = game.ReplicatedStorage
        local function came(player)
            local join = player:GetJoinData()
            if join.SourcePlaceId then
                player:SetAttribute("Told", `back in {game.PlaceId} from {join.SourcePlaceId}`
                    .. ` of {join.SourceGameId} with {join.TeleportData.score}`)
                return
            end
            -- Its client hears of it from the start.
            ready.OnServerEvent:Wait()
            local options = Instance.new("TeleportOptions")
            options:SetTeleportData({ level = 3, items = { "rope", "lamp" } })
            local result = teleports:TeleportAsync(102, { player }, options)
            assert(result:IsA("TeleportAsyncResult"))
        end
        game.Players.PlayerAdded:Connect(came)
        for _, player in game.Players:GetPlayers() do task.spawn(came, player) end
    "#,
    client: TELL,
    first: r#"
        game.Players.LocalPlayer.OnTeleport:Connect(function(state, place)
            print("on teleport", state.Name, place)
        end)
        game.ReplicatedStorage:WaitForChild("Ready"):FireServer()
    "#,
};

/// The arena says what a player brought, and sends it back once its client says so.
const ARENA_RETURNS: Scripts = Scripts {
    server: r#"
        local teleports = game:GetService("TeleportService")
        local function came(player)
            local join = player:GetJoinData()
            local data = join.TeleportData
            player:SetAttribute("Told", `in {game.PlaceId} of {game.GameId} from`
                .. ` {join.SourcePlaceId} with {data.level} {data.items[2]}`)
            player:GetAttributeChangedSignal("Ready"):Wait()
        end
        game.Players.PlayerAdded:Connect(came)
        for _, player in game.Players:GetPlayers() do task.spawn(came, player) end
        local back = Instance.new("RemoteEvent")
        back.Name = "Back"
        back.Parent = game.ReplicatedStorage
        back.OnServerEvent:Connect(function(player)
            teleports:Teleport(101, player, { score = 7 })
        end)
    "#,
    client: r#"
        local player = game.Players.LocalPlayer
        while not player:GetAttribute("Told") do task.wait() end
        print(player:GetAttribute("Told"))
        game.ReplicatedStorage:WaitForChild("Back"):FireServer()
    "#,
    first: r#"
        local teleports = game:GetService("TeleportService")
        teleports.LocalPlayerArrivedFromTeleport:Connect(function(gui, data)
            print("arrived", gui, data.level, data.items[1], game:IsLoaded())
            print("local data", teleports:GetLocalPlayerTeleportData().level)
        end)
    "#,
};

/// A player goes from the lobby to the arena and back, its data with it both ways, and
/// each side hears of it. The same wherever the servers run.
fn there_and_back(roles: Roles) -> Traveller {
    let mut player = Traveller::new(roles);
    until_said(&mut [&mut player], "back in 101 from 102 of 5 with 7");
    let lines = player.lines();
    let at = |text: &str| {
        let found = lines.iter().position(|line| line == text);
        found.unwrap_or_else(|| panic!("{text:?} in {lines:?}"))
    };
    let told = at("in 102 of 5 from 101 with 3 lamp");
    assert!(at("arrived nil 3 rope false") < told, "{lines:?}");
    assert!(at("local data 3") < told, "{lines:?}");
    let states: Vec<&String> = lines[..told]
        .iter()
        .filter(|line| line.starts_with("on teleport"))
        .collect();
    assert_eq!(
        states,
        [
            "on teleport RequestedFromServer 102",
            "on teleport Started 102",
            "on teleport InProgress 102"
        ]
    );
    assert_eq!(player.servers.len(), 3, "{:?}", player.servers);
    assert_ne!(player.servers[0], player.servers[1]);
    player
}

#[test]
fn a_player_alone_is_teleported_there_and_back_with_data() {
    let folder = files("alone");
    let setup = setup(&folder, &game(&LOBBY_SENDS, &ARENA_RETURNS, 10));
    let failed = Arc::clone(&setup.failed);
    let roles = Roles::single_player(setup, &folder.join("save")).unwrap();
    drop(there_and_back(roles));
    assert!(!failed.load(Ordering::Relaxed));
}

/// The sample game of two project folders, built by the packager from its folders alone: the
/// player goes from one to the other and back.
#[test]
fn a_game_of_two_project_folders_is_built_and_teleported_through() {
    let folder = files("folders");
    placewright_testkit::places::copy_of_project("two-places", &folder.join("game"));
    let file = folder.join("game/placewright.toml");
    let project = placewright_packager::project::read(&file).unwrap();
    let built =
        placewright_packager::build_with(&project, BUILD_ID, Effort::Quick, &mut |_| {}).unwrap();
    let pack = folder.join("game.pwpack");
    write_bundle(&built.game, &pack).unwrap();
    let failed = Arc::new(AtomicBool::new(false));
    let setup = ServerSetup {
        places: Places::of(Some(&built.game.index)),
        place: PlaceFrom::Pack {
            name: "folders".to_owned(),
            found: Found::Given(pack.display().to_string()),
        },
        scripts: Vec::new(),
        sells: Default::default(),
        outside: Default::default(),
        failed: Arc::clone(&failed),
        lag: Duration::ZERO,
    };
    let roles = Roles::single_player(setup, &folder.join("save")).unwrap();
    let mut player = Traveller::new(roles);
    until_said(&mut [&mut player], "back in the lobby with 4 coins");
    assert!(
        player.said("in the arena with 3 coins"),
        "{:?}",
        player.lines()
    );
    assert_eq!(player.servers.len(), 3, "{:?}", player.servers);
    drop(player);
    assert!(!failed.load(Ordering::Relaxed));
}

#[test]
fn a_guest_on_the_network_is_teleported_there_and_back_with_data() {
    let folder = files("friends");
    let setup = setup(&folder, &game(&LOBBY_SENDS, &ARENA_RETURNS, 10));
    let failed = Arc::clone(&setup.failed);
    let localhost = std::net::IpAddr::from([127, 0, 0, 1]);
    let (roles, hosting) = Roles::hosting(setup, &folder.join("save"), localhost).unwrap();
    drop(there_and_back(roles));
    drop(hosting);
    assert!(!failed.load(Ordering::Relaxed));
}

/// A coordinator and its game servers, each a process of the server executable, on the
/// server pack of the game.
fn hosted(folder: &Path, game: &PackBuilder) -> (Process, String, GamePublicKey) {
    let pack = game.build(BUILD_ID, Sides::SERVER).unwrap();
    write_folder(&pack, &folder.join("server-pack")).unwrap();
    let save = folder.join("save");
    let mut process = Process::start(
        Command::new(super::network::server_program())
            .arg("run")
            .arg(folder.join("server-pack"))
            .arg("--save")
            .arg(&save),
    );
    let url = process.coordinator_address();
    let key = std::fs::read_to_string(save.join(PUBLIC_FILE)).unwrap();
    (process, url, GamePublicKey::from_hex(&key).unwrap())
}

#[test]
fn a_guest_is_teleported_between_server_processes_with_data() {
    let folder = files("processes");
    let (process, url, key) = hosted(&folder, &game(&LOBBY_SENDS, &ARENA_RETURNS, 10));
    let roles =
        Roles::joining(&url, Some(key), &folder.join("guest"), JoinWays::default()).unwrap();
    drop(there_and_back(roles));
    drop(process);
}

#[test]
fn a_guest_is_teleported_between_servers_an_agent_runs() {
    let folder = files("agents");
    let game = game(&LOBBY_SENDS, &ARENA_RETURNS, 10);
    let pack = game.build(BUILD_ID, Sides::SERVER).unwrap();
    let server_pack = folder.join("server-pack");
    write_folder(&pack, &server_pack).unwrap();
    let save = folder.join("save");
    let mut coordinator = Process::start(
        Command::new(super::network::server_program())
            .arg("coordinator")
            .arg(&server_pack)
            .arg("--save")
            .arg(&save),
    );
    let url = coordinator.coordinator_address();
    let agent = Process::start(
        Command::new(super::network::server_program())
            .arg("agent")
            .arg(&server_pack)
            .args(["--coordinator", &url, "--game-key"])
            .arg(save.join(PUBLIC_FILE))
            .arg("--agent-secret")
            .arg(save.join("agent-secret"))
            .arg("--save")
            .arg(folder.join("agent")),
    );
    let started = Instant::now();
    let joined = |line: &String| line.contains("joined the coordinator");
    while !agent.lines().iter().any(joined) {
        assert!(started.elapsed() < PATIENCE, "{:?}", agent.lines());
        std::thread::sleep(Duration::from_millis(20));
    }
    let key = std::fs::read_to_string(save.join(PUBLIC_FILE)).unwrap();
    let key = GamePublicKey::from_hex(&key).unwrap();
    let roles =
        Roles::joining(&url, Some(key), &folder.join("guest"), JoinWays::default()).unwrap();
    drop(there_and_back(roles));
    drop((agent, coordinator));
}

/// The lobby waits for two players and sends both to one reserved server; the arena says
/// who came and with whom.
const LOBBY_RESERVES: Scripts = Scripts {
    server: r#"
        local teleports = game:GetService("TeleportService")
        game.Players.PlayerAdded:Connect(function()
            local all = game.Players:GetPlayers()
            if #all ~= 2 then return end
            local code, id = teleports:ReserveServerAsync(102)
            assert(#code > 0 and #id > 0)
            local options = Instance.new("TeleportOptions")
            options.ReservedServerAccessCode = code
            local result = teleports:TeleportAsync(102, all, options)
            assert(result.PrivateServerId == id)
        end)
    "#,
    client: TELL,
    first: "",
};

const ARENA_COUNTS: Scripts = Scripts {
    server: r#"
        game.Players.PlayerAdded:Connect(function()
            local all = game.Players:GetPlayers()
            if #all ~= 2 then return end
            for _, player in all do
                local join = player:GetJoinData()
                player:SetAttribute("Told", `{#all} here, {#join.Members} sent,`
                    .. ` reserved {game.PrivateServerId ~= ""} {game.PrivateServerOwnerId}`)
            end
        end)
    "#,
    client: TELL,
    first: "",
};

#[test]
fn two_guests_are_teleported_together_to_one_reserved_server_process() {
    let folder = files("reserved");
    let (process, url, key) = hosted(&folder, &game(&LOBBY_RESERVES, &ARENA_COUNTS, 10));
    let guest = |name: &str| {
        let roles = Roles::joining(
            &url,
            Some(key.clone()),
            &folder.join(name),
            JoinWays::default(),
        )
        .unwrap();
        Traveller::new(roles)
    };
    let (mut ada, mut bo) = (guest("ada"), guest("bo"));
    until_said(&mut [&mut ada, &mut bo], "2 here, 2 sent, reserved true 0");
    assert_eq!(ada.servers, bo.servers);
    drop((ada, bo));
    drop(process);
}

/// A client's own scripts teleport its player, with an interface to show on the way, a
/// setting that stays, and a spawn to arrive at.
const LOBBY_WISHES: Scripts = Scripts {
    server: "",
    client: r#"
        local teleports = game:GetService("TeleportService")
        local player = game.Players.LocalPlayer
        teleports.TeleportInitFailed:Connect(function(who, result, message, place, options)
            print("failed", who == player, result.Name, place, options.ClassName, #message > 0)
            local gui = Instance.new("ScreenGui")
            gui.Name = "Way"
            local label = Instance.new("TextLabel")
            label.Text = "On the way"
            label.Parent = gui
            teleports:SetTeleportGui(gui)
            teleports:SetTeleportSetting("volume", 0.25)
            teleports:TeleportToSpawnByName(102, "Far", player, { from = "client" })
        end)
        player.OnTeleport:Connect(function(state, place, spawn)
            print("on teleport", state.Name, place, spawn)
        end)
        teleports:Teleport(999)
    "#,
    first: "",
};

const ARENA_LOOKS: Scripts = Scripts {
    server: r#"
        game.Players.PlayerAdded:Connect(function(player)
            local join = player:GetJoinData()
            assert(join.SourcePlaceId == nil and join.TeleportData == nil)
        end)
    "#,
    client: r#"
        local player = game.Players.LocalPlayer
        local character = player.Character or player.CharacterAdded:Wait()
        local at = character:WaitForChild("HumanoidRootPart").Position
        print("arrived at", at.X > 190)
    "#,
    first: r#"
        local teleports = game:GetService("TeleportService")
        teleports.LocalPlayerArrivedFromTeleport:Connect(function(gui, data)
            print("brought", gui.Name, gui.TextLabel.Text, data.from)
            print("the same", teleports:GetArrivingTeleportGui() == gui, gui.Parent.ClassName)
            print("setting", teleports:GetTeleportSetting("volume"))
        end)
    "#,
};

#[test]
fn a_client_teleports_its_own_player_and_brings_an_interface_and_settings() {
    let folder = files("client");
    let setup = setup(&folder, &game(&LOBBY_WISHES, &ARENA_LOOKS, 10));
    let failed = Arc::clone(&setup.failed);
    let roles = Roles::single_player(setup, &folder.join("save")).unwrap();
    let mut player = Traveller::new(roles);
    until_said(&mut [&mut player], "arrived at true");
    let expected = [
        "on teleport Started 999 ",
        "on teleport WaitingForServer 999 ",
        "on teleport Failed 999 ",
        "failed true GameNotFound 999 TeleportOptions true",
        "on teleport Started 102 Far",
        "on teleport WaitingForServer 102 Far",
        "on teleport InProgress 102 Far",
        "brought Way On the way client",
        "the same true CoreGui",
        "setting 0.25",
        "arrived at true",
    ];
    assert_eq!(player.lines(), expected);
    // It is shown until the host says the place can be seen.
    let runtime = &player.joined.as_ref().unwrap().client.runtime;
    assert!(runtime.shows_arriving_gui());
    runtime.arriving_gui_done();
    assert!(!runtime.shows_arriving_gui());
    drop(player);
    assert!(!failed.load(Ordering::Relaxed));
}
