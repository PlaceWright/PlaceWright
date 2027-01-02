//! The admin panel's Settings and its restart, over HTTP against a server process that was
//! started with a config file: what is shown and never told, each refusal, and the game
//! started again in the same process with players able to join it after.
//!
//! The last test drives the page in headless Chrome, so it is ignored by default:
//! `scripts/browser-check.sh` runs it.

mod support;

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use placewright_quic::QuicConnector;
use placewright_replication::ToServer;
use placewright_roles::BUILD_ID;
use placewright_testkit::process::PATIENCE;
use placewright_transport::{encode, Channel, Connection, ConnectionState, Connector};
use serde_json::{json, Value};
use support::panel::{free_port, panel_of, set_password, Answer, Hosted, NAME, PASSWORD};
use support::{chrome, folder, place, server, Coordinator, Process};

const SETTINGS: &str = "/v1/admin/settings";
const RESTART: &str = "/v1/admin/restart";

/// Writes the config file of a test's game, with `more` in it, and sets the password.
fn configured(name: &str, more: &str) -> PathBuf {
    let dir = folder("admin-settings", name);
    place(&dir);
    std::fs::create_dir_all(dir.join("save")).unwrap();
    set_password(&dir.join("save"), NAME, PASSWORD);
    let text = format!(
        "# My game's settings.\npack = \"place.rbxlx\"\nsave = \"save\"\nplain-http = true   # nginx has the certificate\n\
         admin-listen = \"{}\"\n{more}",
        free_port()
    );
    std::fs::write(dir.join("server.toml"), text).unwrap();
    dir
}

fn hosted(process: Process, dir: &Path) -> Hosted {
    let game = Coordinator::of(process, dir.join("save"));
    let panel = panel_of(&game.process);
    Hosted { game, panel }
}

/// A game started with the config file in `dir`.
fn start(dir: &Path, command: &str, flags: &[&str]) -> Hosted {
    let mut server = server();
    server
        .args([command, "--config"])
        .arg(dir.join("server.toml"));
    hosted(Process::start(server.args(flags)), dir)
}

fn file(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("server.toml")).unwrap()
}

/// Has the page save those changes over the file as it is now.
fn save(hosted: &Hosted, cookie: &str, changes: Value, password: &str) -> Answer {
    let revision = hosted.get(SETTINGS, cookie).json()["revision"].clone();
    let body = json!({ "revision": revision, "changes": changes, "password": password });
    hosted.send(SETTINGS, cookie, &body)
}

fn shown<'a>(settings: &'a Value, name: &str) -> &'a Value {
    let groups = settings["groups"].as_array().unwrap().iter();
    let mut fields = groups.flat_map(|group| group["fields"].as_array().unwrap());
    fields.find(|field| field["name"] == name).unwrap()
}

/// Waits until the panel says the game was started at another time, and gives how that went.
fn restarted(hosted: &Hosted, cookie: &str, started: &Value) -> Value {
    let began = Instant::now();
    loop {
        assert!(began.elapsed() < PATIENCE, "{}", hosted.game.process.said());
        std::thread::sleep(Duration::from_millis(30));
        if std::net::TcpStream::connect_timeout(&hosted.panel, Duration::from_millis(200)).is_err()
        {
            continue;
        }
        // One that is ending may take a connection and close it.
        let Some(answer) = hosted.try_get(RESTART, cookie) else {
            continue;
        };
        if answer.status == 200 && answer.json()["started"] != *started {
            return answer.json()["restarted"].clone();
        }
        assert!([200, 503].contains(&answer.status), "{}", answer.body);
    }
}

/// Restarts the game and gives how that went.
fn restart(hosted: &Hosted, cookie: &str) -> Value {
    let started = hosted.get(RESTART, cookie).json()["started"].clone();
    let body = json!({ "password": PASSWORD, "warn": 0 });
    let answer = hosted.send(RESTART, cookie, &body);
    assert_eq!(answer.status, 200, "{}", answer.body);
    restarted(hosted, cookie, &started)
}

#[test]
fn a_field_is_saved_with_the_files_comments_and_a_new_server_takes_it() {
    let dir = configured(
        "save",
        "max-players = 1   # a duel\ngoogle-client-secret = \"hunter2\"\nallow-origin = \"https://a.example\"\n",
    );
    let hosted = start(&dir, "run", &["--keep-empty-servers"]);
    let cookie = hosted.sign_in(PASSWORD);
    let settings = hosted.get(SETTINGS, &cookie);
    assert!(!settings.body.contains("hunter2"), "{}", settings.body);
    let settings = settings.json();
    assert_eq!(settings["locked"], Value::Null);
    assert_eq!(settings["wrong"], Value::Null);
    assert_eq!(shown(&settings, "max-players")["value"], 1);
    assert_eq!(shown(&settings, "max-players")["effect"], "new-servers");
    assert_eq!(shown(&settings, "no-quic-warning")["effect"], "at-once");
    assert_eq!(shown(&settings, "google-client-secret")["set"], true);
    assert_eq!(shown(&settings, "listen")["default"], "127.0.0.1:0");
    let kept = shown(&settings, "keep-empty-servers");
    assert_eq!(
        (&kept["flag"], &kept["value"]),
        (&json!(true), &json!(true))
    );

    let servers = |seed: u8| {
        hosted.game.join(seed).unwrap();
        hosted.game.servers()
    };
    assert_eq!(servers(1), 1);
    let before = file(&dir);
    let changes =
        json!({ "max-players": 2, "google-client-secret": "hunter3", "allow-origin": null });
    let saved = save(&hosted, &cookie, changes, "");
    assert_eq!(saved.status, 200, "{}", saved.body);
    assert_eq!(
        file(&dir),
        before
            .replace("max-players = 1 ", "max-players = 2 ")
            .replace("hunter2", "hunter3")
            .replace("allow-origin = \"https://a.example\"\n", "")
    );
    let kept = std::fs::read_to_string(dir.join("server.toml.before")).unwrap();
    assert_eq!(kept, before);
    // The server that runs goes on with one; the next takes two.
    assert_eq!((servers(2), servers(3)), (2, 2));

    let settings = hosted.get(SETTINGS, &cookie);
    assert!(!settings.body.contains("hunter"), "{}", settings.body);
    let waits = settings.json()["waiting"].clone();
    assert_eq!(
        waits,
        json!([
            { "name": "allow-origin", "values": ["https://a.example", null] },
            { "name": "google-client-secret", "values": null },
        ])
    );
    let done = hosted.get("/v1/admin/access", &cookie);
    assert!(!done.body.contains("hunter"), "{}", done.body);
    let done = done.json()["actions"][0]["action"].clone();
    let done = done.as_str().unwrap();
    assert!(done.contains("max-players from 1 to 2"), "{done}");
    assert!(done.contains("google-client-secret"), "{done}");
}

#[test]
fn what_may_not_be_changed_is_refused_and_leaves_the_file_alone() {
    let dir = configured("refuse", "admin-origin = \"https://play.example.com\"\n");
    let hosted = start(&dir, "run", &["--ready-server"]);
    assert_eq!(hosted.get(SETTINGS, "").status, 401);
    let cookie = hosted.sign_in(PASSWORD);
    let before = file(&dir);
    let refused = |changes: Value, status: u16, words: &str| {
        let answer = save(&hosted, &cookie, changes.clone(), "");
        assert_eq!(answer.status, status, "{changes}: {}", answer.body);
        assert!(
            answer.error().contains(words),
            "{changes}: {}",
            answer.error()
        );
        assert_eq!(file(&dir), before, "{changes}");
    };
    // What only the machine may change, asked for by hand, alone and beside another.
    for name in [
        "data-url",
        "users-url",
        "redis-url",
        "payments",
        "secrets",
        "certificate",
        "private-key",
        "game-key",
        "agent-secret",
        "save",
        "pack",
        "command",
        "web-root",
        "text-filter",
        "http-allow-private",
        "allow-plain-http-on-network",
        "admin-panel",
        "game-id",
        "place-id",
        "config",
        "nonsense",
        "max-players\nsave",
        // A coordinator's alone.
        "agent-timeout",
    ] {
        refused(
            json!({ "max-players": 9, name: "x" }),
            403,
            "not changed from this panel",
        );
    }
    refused(json!({ "ready-server": false }), 403, "given as a flag");
    refused(json!({}), 400, "Nothing is changed");
    refused(json!({ "plain-http": true }), 400, "Nothing is changed");
    refused(json!({ "max-players": "9" }), 400, "whole number");
    // The words of the code that reads it at a start.
    refused(
        json!({ "max-players": 0 }),
        400,
        "`--max-players` needs at least one",
    );
    refused(
        json!({ "login": ["guess"] }),
        400,
        "which is no way to log in",
    );
    refused(json!({ "login": [] }), 400, "players need a way to log in");
    refused(json!({ "login": ["google"] }), 400, "OAuth client id");
    refused(
        json!({ "listen": "here" }),
        400,
        "needs an IP address and a port",
    );
    refused(
        json!({ "listen": "0.0.0.0:0" }),
        400,
        "plain HTTP is served only on this machine",
    );
    refused(json!({ "page-origin": "x" }), 400, "must be a list");
    refused(json!({ "page-origin": ["x"] }), 400, "would not start");
    // How the panel is reached: with the password, and never so that its maker is shut out.
    refused(
        json!({ "admin-listen": "127.0.0.1:1" }),
        403,
        "password is wrong",
    );
    refused(
        json!({ "admin-origin": "http://play.example.com" }),
        400,
        "in the clear",
    );
    let host = hosted.panel.to_string();
    let revision = hosted.get(SETTINGS, &cookie).json()["revision"].clone();
    let from_the_proxy = |changes: Value| {
        let headers = [
            ("Host", host.as_str()),
            ("Origin", "https://play.example.com"),
            ("Content-Type", "application/json"),
            ("Cookie", cookie.as_str()),
        ];
        let body = json!({ "revision": revision, "changes": changes, "password": PASSWORD });
        hosted.raw("POST", SETTINGS, &headers, &body.to_string())
    };
    for origin in [json!("https://other.example.com"), Value::Null] {
        let out = from_the_proxy(json!({ "admin-origin": origin }));
        assert_eq!(out.status, 400, "{}", out.body);
        assert!(out.error().contains("shut you out"), "{}", out.error());
    }
    assert_eq!(file(&dir), before);
    // From this machine's own address the same is no lock-out.
    let moved = json!({ "admin-origin": "https://other.example.com" });
    assert_eq!(save(&hosted, &cookie, moved, PASSWORD).status, 200);

    // One made over a file that somebody has edited since.
    let edited = file(&dir) + "chat = false\n";
    std::fs::write(dir.join("server.toml"), &edited).unwrap();
    let stale = from_the_proxy(json!({ "chat": true }));
    assert_eq!(stale.status, 409, "{}", stale.body);
    assert!(stale.error().contains("has changed since"));
    assert_eq!(file(&dir), edited);

    // A file that may not be written, and one that is broken by hand.
    let path = dir.join("server.toml");
    let free = std::fs::metadata(&path).unwrap().permissions();
    let mut locked = free.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&path, locked).unwrap();
    let writes = std::fs::OpenOptions::new().write(true).open(&path).is_ok();
    if !writes {
        let why = hosted.get(SETTINGS, &cookie).json()["locked"].clone();
        assert!(why.as_str().unwrap().contains("may not write"), "{why}");
        let no = save(&hosted, &cookie, json!({ "chat": true }), "");
        assert_eq!(no.status, 400);
        assert!(no.error().contains("may not write"), "{}", no.error());
        assert_eq!(file(&dir), edited);
    }
    std::fs::set_permissions(&path, free).unwrap();
    std::fs::write(&path, "max-players = \n").unwrap();
    let broken = hosted.get(SETTINGS, &cookie).json();
    assert!(
        broken["wrong"].as_str().unwrap().contains("not TOML"),
        "{broken}"
    );
    // The game goes on: a restart with it is refused.
    let body = json!({ "password": PASSWORD, "warn": 0 });
    let no = hosted.send(RESTART, &cookie, &body);
    assert_eq!(no.status, 400, "{}", no.body);
    assert!(no.error().contains("goes on as it is"), "{}", no.error());
    std::fs::write(&path, edited + "admin-panel = false\n").unwrap();
    let no = hosted.send(RESTART, &cookie, &body);
    assert!(no.error().contains("admin-panel = false"), "{}", no.error());
    assert_eq!(hosted.game.servers(), 1);
}

#[test]
fn a_game_with_no_config_file_shows_its_flags_and_still_restarts() {
    let hosted = Hosted::start(
        "flags",
        &[
            "--max-players",
            "7",
            "--admin-listen",
            &free_port().to_string(),
        ],
    );
    let cookie = hosted.sign_in(PASSWORD);
    let settings = hosted.get(SETTINGS, &cookie).json();
    assert!(settings["locked"]
        .as_str()
        .unwrap()
        .contains("no config file"));
    assert_eq!(shown(&settings, "max-players")["value"], 7);
    let no = hosted.send(
        SETTINGS,
        &cookie,
        &json!({ "revision": "", "changes": { "chat": true } }),
    );
    assert_eq!(no.status, 400);

    // A wrong password and too long a wait do nothing; a wait may be called off.
    for (password, warn, status) in [("x", 0, 403), (PASSWORD, 4000, 400)] {
        let body = json!({ "password": password, "warn": warn });
        assert_eq!(hosted.send(RESTART, &cookie, &body).status, status);
    }
    let off = "/v1/admin/restart/call-off";
    assert_eq!(hosted.send(off, &cookie, &json!({})).status, 400);
    let body = json!({ "password": PASSWORD, "warn": 300 });
    let coming = hosted.send(RESTART, &cookie, &body).json();
    assert_eq!(coming, json!({ "restarts_in": 300, "told": 0 }));
    let left = hosted.get("/v1/admin/game", &cookie).json()["restarts_in"].as_u64();
    assert!((290..=300).contains(&left.unwrap()), "{left:?}");
    assert_eq!(hosted.send(off, &cookie, &json!({})).status, 200);
    let game = hosted.get("/v1/admin/game", &cookie).json();
    assert_eq!(game["restarts_in"], Value::Null);

    // The port the system chose stays, so players find the game where it was. Each start has
    // its own hands on the saved data and the sales, and none of the one before is left.
    let asks = || {
        for path in ["data", "purchases"] {
            let answer = hosted.get(&format!("/v1/admin/{path}"), &cookie);
            assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        }
    };
    asks();
    for _ in 0..3 {
        assert_eq!(restart(&hosted, &cookie), json!({ "failed": null }));
        asks();
        #[cfg(target_os = "linux")]
        has_one_of_each_thread(&hosted);
    }
    hosted.game.join(1).unwrap();
}

/// Waits until the threads that read the game's records, watch the machine, serve the panel
/// and keep the log are as many as one start makes. Only Linux says a thread's name without a program to ask.
#[cfg(target_os = "linux")]
fn has_one_of_each_thread(hosted: &Hosted) {
    let tasks = format!("/proc/{}/task", hosted.game.process.id());
    let began = Instant::now();
    loop {
        let all = std::fs::read_dir(&tasks).unwrap().flatten();
        // One may end while it is looked at.
        let names = all.filter_map(|task| std::fs::read_to_string(task.path().join("comm")).ok());
        let mut names: Vec<String> = names.map(|name| name.trim().to_owned()).collect();
        // The system keeps 15 characters of `coordinator output`.
        let once = [
            "admin panel",
            "coordinator out",
            "log",
            "machine",
            "panel data",
            "panel people",
            "panel sales",
            "terminal",
        ];
        names.retain(|name| once.contains(&name.as_str()));
        names.sort();
        if names == once {
            return;
        }
        assert!(began.elapsed() < PATIENCE, "{names:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until a player is sent those words.
fn told(player: &mut dyn Connection, words: &str) {
    let began = Instant::now();
    loop {
        while let Some(message) = player.recv(Channel::Reliable) {
            let mut parts = message.windows(words.len());
            if parts.any(|part| part == words.as_bytes()) {
                return;
            }
        }
        assert!(began.elapsed() < PATIENCE, "never told {words:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn players_are_told_of_a_restart_again_as_it_nears_and_of_one_called_off() {
    let dir = configured("told", "");
    let hosted = start(&dir, "run", &[]);
    let cookie = hosted.sign_in(PASSWORD);
    let joined = hosted.game.join(1).unwrap();
    let mut player = QuicConnector::new().connect(&joined.address.0).unwrap();
    let began = Instant::now();
    while player.state() != ConnectionState::Open {
        assert!(began.elapsed() < PATIENCE, "{:?}", player.state());
        std::thread::sleep(Duration::from_millis(5));
    }
    let join = ToServer::Join {
        build_id: BUILD_ID.to_owned(),
        ticket: joined.ticket.0,
        data: Vec::new(),
        locale: "en-us".to_owned(),
        platform: 0,
    };
    player
        .send(Channel::Reliable, &encode(&join).unwrap())
        .unwrap();
    while hosted.get("/v1/admin/game", &cookie).json()["players"] != 1 {
        assert!(began.elapsed() < PATIENCE, "{}", hosted.game.process.said());
        std::thread::sleep(Duration::from_millis(30));
    }

    let body = json!({ "password": PASSWORD, "warn": 12 });
    let coming = hosted.send(RESTART, &cookie, &body).json();
    assert_eq!(coming, json!({ "restarts_in": 12, "told": 1 }));
    told(&mut *player, "The game restarts in 12 seconds.");
    told(&mut *player, "The game restarts in 10 seconds.");
    let off = hosted.send("/v1/admin/restart/call-off", &cookie, &json!({}));
    assert_eq!(off.status, 200, "{}", off.body);
    told(&mut *player, "The game does not restart after all.");
}

/// A double-click's start: no argument, and the file beside the program.
#[test]
fn a_restart_reads_the_file_in_the_same_process_and_undoes_one_it_cannot_start_with() {
    let dir = configured("restart", "");
    let program = dir.join(format!(
        "placewright-server{}",
        std::env::consts::EXE_SUFFIX
    ));
    placewright_testkit::process::place_program(env!("CARGO_BIN_EXE_placewright-server"), &program);
    let mut hosted = hosted(Process::start(&mut Command::new(&program)), &dir);
    let cookie = hosted.sign_in(PASSWORD);
    hosted.game.join(1).unwrap();
    let first = hosted.game.process.game_server(1);

    // Its address is changed, and is taken up.
    let listen = free_port().to_string();
    let saved = save(&hosted, &cookie, json!({ "listen": listen }), "");
    assert_eq!(saved.status, 200, "{}", saved.body);
    assert_eq!(restart(&hosted, &cookie), json!({ "failed": null }));
    assert!(hosted.game.process.is_running());
    assert_eq!(
        hosted.game.process.coordinator_address(),
        format!("http://{listen}")
    );
    hosted.game.url = placewright_http::CoordinatorUrl::parse(&format!("http://{listen}")).unwrap();
    // The session goes on, the server before is gone, and a player joins a new one.
    let settings = hosted.get(SETTINGS, &cookie).json();
    assert_eq!(settings["waiting"], json!([]));
    assert_eq!(hosted.game.servers(), 0);
    hosted.game.join(1).unwrap();
    let said = hosted.game.process.said();
    assert_eq!(
        said.matches("started game server 1 (process ").count(),
        2,
        "{said}"
    );
    assert_eq!(
        said.matches("Close this window or press Ctrl+C").count(),
        2,
        "{said}"
    );
    assert!(said.contains(&format!("(process {first})")));

    // A port that another program holds reads well and cannot be had.
    let good = file(&dir);
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = held.local_addr().unwrap().to_string();
    assert_eq!(
        save(&hosted, &cookie, json!({ "listen": taken }), "").status,
        200
    );
    let bad = file(&dir);
    let why = restart(&hosted, &cookie)["failed"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(why.contains(&format!("cannot listen on {taken}")), "{why}");
    assert!(why.contains("server.toml.not-started"), "{why}");
    assert_eq!(file(&dir), good);
    let kept = std::fs::read_to_string(dir.join("server.toml.not-started")).unwrap();
    assert_eq!(kept, bad);
    hosted.game.join(1).unwrap();
    let settings = hosted.get(SETTINGS, &cookie).json();
    assert_eq!(settings["undone"], why);
    let access = hosted.get("/v1/admin/access", &cookie).json();
    let noted = &access["actions"][0];
    assert_eq!(noted["address"], "the server");
    assert!(
        noted["action"].as_str().unwrap().contains(&taken),
        "{noted}"
    );

    // And it is stopped as ever.
    assert!(hosted.game.process.ask_to_stop().success());
}

/// The log as its files have it, but for what the admin did: a text for each line written.
fn logged(dir: &Path) -> Vec<String> {
    let files = std::fs::read_dir(dir.join("save/log")).unwrap();
    let texts = files.map(|file| std::fs::read_to_string(file.unwrap().path()).unwrap());
    let mut all = Vec::new();
    for line in texts.collect::<String>().lines() {
        let parts: Vec<&str> = line.splitn(5, '\t').collect();
        if parts[2] != "admin" {
            let text = parts[4].replace("\\\\", "\0").replace("\\n", "\n");
            all.extend(text.replace('\0', "\\").lines().map(str::to_owned));
        }
    }
    all
}

/// The log and the samples over a restart, and over one that fails: each line that the
/// server wrote is in the log once, and the charts go on.
#[test]
fn the_log_and_the_samples_go_on_over_a_restart_with_no_line_lost_or_doubled() {
    let dir = configured("log", "");
    let script = dir.join("script.luau");
    let source =
        "local n = 0 while true do n += 1 print(`tick {n} of {game.JobId}`) task.wait() end";
    std::fs::write(&script, source).unwrap();
    let flags = [
        "--ready-server",
        "--server-script",
        script.to_str().unwrap(),
    ];
    let mut hosted = start(&dir, "run", &flags);
    let cookie = hosted.sign_in(PASSWORD);
    // Until so many starts of a game server are in the charts, each a server of its own.
    let sampled = |hosted: &Hosted, least: usize| {
        let began = Instant::now();
        loop {
            let asked = "/v1/admin/performance/charts?hours=1&of=servers";
            let charts = hosted.get(asked, &cookie).json();
            let servers = charts["servers"].as_array().unwrap().len();
            if servers == least {
                return;
            }
            assert!(servers < least && began.elapsed() < PATIENCE, "{charts}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    sampled(&hosted, 1);
    assert_eq!(restart(&hosted, &cookie), json!({ "failed": null }));
    sampled(&hosted, 2);

    // Why it could not start is in the log too, which is when one is wanted most.
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = held.local_addr().unwrap().to_string();
    let saved = save(&hosted, &cookie, json!({ "listen": taken }), "");
    assert_eq!(saved.status, 200, "{}", saved.body);
    assert!(restart(&hosted, &cookie)["failed"].is_string());
    sampled(&hosted, 3);
    assert!(hosted.game.process.ask_to_stop().success());

    let mut wrote = hosted.game.process.lines();
    wrote.retain(|line| !line.is_empty());
    for line in &mut wrote {
        for before in ["placewright-server: ", "warning: ", "error: "] {
            if let Some(text) = line.strip_prefix(before) {
                *line = text.to_owned();
            }
        }
    }
    let mut kept = logged(&dir);
    let ticks = kept.iter().filter(|line| line.starts_with("tick ")).count();
    assert!(ticks > 100, "{ticks}");
    for (words, times) in [
        ("the admin panel is at", 3),
        ("could not start again", 1),
        ("cannot listen on", 1),
    ] {
        let found = kept.iter().filter(|line| line.contains(words)).count();
        assert_eq!(found, times, "{words}");
    }
    wrote.sort();
    kept.sort();
    let only = |here: &[String], there: &[String]| -> Vec<String> {
        let gone = here.iter().filter(|line| !there.contains(line));
        gone.cloned().collect()
    };
    assert!(
        wrote == kept,
        "only shown: {:?}, only kept: {:?}, {} and {} lines",
        only(&wrote, &kept),
        only(&kept, &wrote),
        wrote.len(),
        kept.len()
    );
}

#[test]
fn agents_join_a_coordinator_again_that_restarts() {
    let dir = configured("agents", "agent-timeout = 9\n");
    let mut hosted = start(&dir, "coordinator", &["--ready-server"]);
    let save = dir.join("save");
    let mut agent = server();
    agent.args(["agent"]).arg(dir.join("place.rbxlx"));
    agent.args([
        "--coordinator",
        &hosted.game.url.to_string(),
        "--agent-secret",
    ]);
    agent
        .arg(save.join("agent-secret"))
        .arg("--save")
        .arg(dir.join("agent"));
    let agent = Process::start(&mut agent);
    agent.wait_for("joined the coordinator as agent 1");
    hosted.game.join(1).unwrap();

    let cookie = hosted.sign_in(PASSWORD);
    let settings = hosted.get(SETTINGS, &cookie).json();
    assert_eq!(shown(&settings, "agent-timeout")["value"], 9);
    assert_eq!(restart(&hosted, &cookie), json!({ "failed": null }));
    let began = Instant::now();
    while let Err(why) = hosted.game.join(1) {
        assert!(began.elapsed() < PATIENCE, "{why}: {}", agent.said());
        std::thread::sleep(Duration::from_millis(50));
    }
    let joined = agent
        .lines()
        .iter()
        .filter(|l| l.contains("joined the coordinator"))
        .count();
    assert_eq!(joined, 2, "{}", agent.said());
    assert!(hosted.game.process.ask_to_stop().success());
}

/// The page in headless Chrome at 1360 and 390 pixels wide, as
/// `tests/browser/admin-settings.mjs` drives it: a change undone, one saved, one that waits
/// for a restart, the restart, and one that the server undoes. Its pictures are in
/// `target/tmp/admin-settings/page`.
#[test]
#[ignore = "needs Chrome and Node: scripts/browser-check.sh"]
fn the_page_saves_a_setting_and_restarts_the_game() {
    let dir = configured(
        "browser",
        "max-players = 50   # the most\nready-server = true\nlogin = [\"guest\", \"email\"]\n\
         page-origin = \"https://play.example.com\"\n",
    );
    let hosted = start(&dir, "run", &["--keep-empty-servers"]);
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/browser/admin-settings.mjs");
    let output = Command::new("node")
        .arg(script)
        .arg(format!("http://{}", hosted.panel))
        .arg(chrome())
        .arg(dir.with_file_name("page"))
        .args([NAME, PASSWORD, &held.local_addr().unwrap().to_string()])
        .output()
        .expect("node runs");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    println!("{said}");
    let done = said
        .lines()
        .find_map(|line| line.strip_prefix("ADMIN-DONE "));
    let done: Value = serde_json::from_str(done.expect("the script ends")).unwrap();
    assert_eq!(done["ok"], true, "{said}");
    assert!(
        file(&dir).contains("max-players = 42   # the most"),
        "{}",
        file(&dir)
    );
}
