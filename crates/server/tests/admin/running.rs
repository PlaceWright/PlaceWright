//! What the host does to a running game, from the panel's route to what a player sees, with
//! `run` and with a coordinator and an agent: kicking, announcing, draining, stopping and
//! starting a server, and bans. The last test drives those screens in headless Chrome, where
//! the players' names are markup.

use std::path::Path;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use placewright_login::GuestKey;
use placewright_native::worker::ask_and_wait;
use placewright_quic::QuicConnector;
use placewright_replication::{close, ToServer};
use placewright_roles::{
    Credential, DataKey, DataRequest, GameId, Goods, JoinAnswer, Money, Network, Order, OrderId,
    Outcome, Sale, UserAsk, UserRecords, Write, BUILD_ID,
};
use placewright_store::{SqliteDataStore, SqliteUserRecords};
use placewright_testkit::process::PATIENCE;
use placewright_transport::{encode, Channel, CloseInfo, Connection, ConnectionState, Connector};
use serde_json::{json, Value};

use super::data::now;
use super::support::{folder, place, server, Coordinator, Process};
use super::{free_port, panel_of, set_password, Hosted, NAME, PASSWORD};

/// Tries until `get` gives something.
pub(super) fn until<T>(what: &str, mut get: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    loop {
        if let Some(got) = get() {
            return got;
        }
        assert!(began.elapsed() < PATIENCE, "never {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A player's connection to a game server.
pub(super) struct Player(Box<dyn Connection>);

impl Player {
    /// Comes to the server of a ticket, and is let in or sees why not.
    pub(super) fn arrive(answer: JoinAnswer) -> Player {
        let mut connection = QuicConnector::new().connect(&answer.address.0).unwrap();
        let join = ToServer::Join {
            build_id: BUILD_ID.to_owned(),
            ticket: answer.ticket.0,
            data: Vec::new(),
            locale: "en-us".to_owned(),
            platform: 0,
        };
        until("connected", || {
            (connection.state() == ConnectionState::Open).then_some(())
        });
        let join = encode(&join).unwrap();
        connection.send(Channel::Reliable, &join).unwrap();
        let mut player = Player(connection);
        until("answered", || player.0.recv(Channel::Reliable));
        player
    }

    fn is_told(&mut self, words: &str) {
        until("told", || {
            let message = self.0.recv(Channel::Reliable)?;
            let mut parts = message.windows(words.len());
            parts.any(|part| part == words.as_bytes()).then_some(())
        });
    }

    /// What they read once they are disconnected.
    pub(super) fn closed(&mut self) -> CloseInfo {
        until("disconnected", || {
            while self.0.recv(Channel::Reliable).is_some() {}
            match self.0.state() {
                ConnectionState::Closed(why) => Some(why),
                _ => None,
            }
        })
    }
}

/// The host, signed in to the panel.
pub(super) struct Host<'h> {
    pub(super) hosted: &'h Hosted,
    pub(super) cookie: String,
}

impl Host<'_> {
    pub(super) fn read(&self, path: &str) -> Value {
        let answer = self.hosted.get(&format!("/v1/admin/{path}"), &self.cookie);
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer.json()
    }

    pub(super) fn done(&self, path: &str, body: &Value) -> Value {
        let path = format!("/v1/admin/{path}");
        let answer = self.hosted.send(&path, &self.cookie, body);
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer.json()
    }

    pub(super) fn refused(&self, path: &str, body: &Value) -> String {
        let path = format!("/v1/admin/{path}");
        let answer = self.hosted.send(&path, &self.cookie, body);
        assert!(answer.status >= 400, "{path}: {}", answer.body);
        answer.error()
    }

    /// Guest `seed` joins. They come for the first time in that order, so it is their user
    /// id too.
    pub(super) fn joined(&self, seed: u8) -> (u64, Player) {
        let answer = self.hosted.game.join(seed).unwrap();
        (answer.server.0, Player::arrive(answer))
    }

    fn server(&self, id: u64) -> Option<Value> {
        let all = self.read("servers")["servers"].take();
        let mut all = all.as_array().unwrap().iter();
        all.find(|one| one["id"] == id).cloned()
    }

    pub(super) fn last_action(&self) -> String {
        let access = self.read("access");
        access["actions"][0]["action"].as_str().unwrap().to_owned()
    }
}

fn host_runs_servers(hosted: &Hosted, machine: &str) {
    let host = Host {
        hosted,
        cookie: hosted.sign_in(PASSWORD),
    };
    let (first, mut ada) = host.joined(1);
    let (_, bob) = host.joined(2);
    let (ada_is, bob_is) = (1_i64, 2_i64);

    // Who plays, as their server says.
    let now = until("a report with both players", || {
        let now = host.read("players/now?from=0");
        let all = now["players"].as_array().unwrap().clone();
        let known = all.iter().all(|one| !one["seconds"].is_null());
        (all.len() == 2 && known).then_some(now)
    });
    assert_eq!(now["all"], 2);
    let is_ada = &now["players"][0];
    assert_eq!(
        (&is_ada["id"], &is_ada["server"]),
        (&json!(ada_is), &json!(first))
    );
    assert_eq!(is_ada["websocket"], false);
    let found = host.read(&format!("players/now?from=0&text=guest{bob_is}"));
    assert_eq!(found["players"].as_array().unwrap().len(), 1);
    let shown = host.server(first).unwrap();
    assert_eq!(
        (&shown["machine"], &shown["state"]),
        (&json!(machine), &json!("Running"))
    );
    assert!(shown["steps"].as_f64().unwrap() > 1.0 && shown["memory"].as_u64() > Some(1_000_000));
    let machines = host.read("servers")["machines"].clone();
    assert_eq!(
        (&machines[0]["name"], &machines[0]["servers"]),
        (&json!(machine), &json!(1))
    );
    assert_eq!(
        machines[0]["came"],
        json!({ "of": 2, "websocket": 0, "warns": false })
    );

    let words = "Back at \"nine\"\nstop";
    let told = host.done("announce", &json!({ "text": words }));
    assert_eq!(told, json!({ "servers": 1, "failed": null }));
    ada.is_told(words);
    assert!(host
        .last_action()
        .starts_with("Announced to all players: \"Back at"));
    assert!(host
        .refused("announce", &json!({ "text": " " }))
        .contains("nothing to announce"));

    let kick = json!({ "user": ada_is, "message": "No <b>running</b>" });
    host.done("players/kick", &kick);
    let why = ada.closed();
    assert_eq!(
        (why.code, &*why.reason),
        (close::KICKED, "No <b>running</b>")
    );
    let what = format!("Kicked Guest{ada_is} (user {ada_is}): \"No <b>running</b>\"");
    assert_eq!(host.last_action(), what);
    until("only Bob is left", || {
        let players = host.server(first)?["players"].take();
        (players.as_array().unwrap().len() == 1).then_some(())
    });
    let why = host.refused("players/kick", &kick);
    assert!(why.contains("is not playing"), "{why}");
    assert!(
        host.last_action().contains("which failed"),
        "{}",
        host.last_action()
    );

    // A drained server takes nobody more, and is gone once it is empty.
    host.done("servers/drain", &json!({ "server": first }));
    assert_eq!(host.server(first).unwrap()["state"], "Draining");
    let (second, mut cid) = host.joined(3);
    assert_ne!(second, first);
    assert!(host.server(first).is_some(), "who is in plays on");
    let mut bob = bob;
    bob.0.close(0, "bye");
    until("the drained server is gone", || {
        host.server(first).is_none().then_some(())
    });
    // They played for some time, which is kept.
    until("the time they played", || {
        let mut records = SqliteUserRecords::open_in(&hosted.game.save).unwrap();
        let played = |records: &mut SqliteUserRecords, user| {
            records
                .person(placewright_roles::UserId(user))
                .unwrap()
                .unwrap()
                .played_ms
        };
        (played(&mut records, ada_is) > 0 && played(&mut records, bob_is) > 0).then_some(())
    });

    let stop = json!({ "server": second, "message": "Repairs until noon" });
    host.done("servers/stop", &stop);
    let why = cid.closed();
    assert_eq!(
        (why.code, &*why.reason),
        (close::SHUT_DOWN, "Repairs until noon")
    );
    until("the stopped server is gone", || {
        host.server(second).is_none().then_some(())
    });
    let gone = host.refused("servers/stop", &stop);
    assert!(gone.contains("No such server"), "{gone}");

    let started = host.done("servers/start", &json!({ "place": 0 }));
    let third = started["server"].as_u64().unwrap();
    assert_eq!(host.server(third).unwrap()["machine"], machine);
    assert!(host.refused("servers/start", &json!({ "place": 77 })).len() > 5);

    let overview = host.read("overview?from=1");
    // The disk of the machine the test runs on may well be nearly full.
    let wrong = overview["wrong"].as_array().unwrap().iter();
    let wrong: Vec<_> = wrong
        .filter(|one| {
            !one["title"]
                .as_str()
                .unwrap()
                .ends_with("out of disk space.")
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(overview["today"]["players"], json!([3, 3]));
    let on = machine.replace("This", "this");
    let started = format!("Game server {third} (place) started on {on}");
    until("the start among what happened", || {
        let events = host.read("overview?from=1")["events"].to_string();
        events.contains(&started).then_some(())
    });
}

fn host_bans(hosted: &Hosted, address: Option<&str>) {
    let host = Host {
        hosted,
        cookie: hosted.sign_in(PASSWORD),
    };
    let ban = |seed: u8, hours: Option<u64>, address| {
        let (user, told, note) = (seed, "Be <i>kind</i>!", "the third time");
        json!({ "user": user, "hours": hours, "told": told, "note": note, "address": address })
    };
    let (_, mut dan) = host.joined(4);
    let dan_is = 4;
    let done = host.done("players/ban", &ban(4, Some(24), false));
    assert_eq!(done, json!({ "playing": "gone", "address": null }));
    let words = "You are banned from this game. Be <i>kind</i>! The ban ends in 24 hours.";
    let why = dan.closed();
    assert_eq!((why.code, &*why.reason), (close::KICKED, words));
    assert_eq!(hosted.game.join(4).unwrap_err(), words);
    let what = host.last_action();
    assert!(
        what.contains(") for 1 day: \"Be") && !what.contains("third"),
        "{what}"
    );
    let banned = host.read("players/banned?text=GUEST");
    assert_eq!(banned["players"][0]["id"], dan_is);
    assert_eq!(banned["players"][0]["note"], "the third time");
    let one = host.read(&format!("players/one?user={dan_is}"));
    assert_eq!(
        (&one["ban"]["told"], &one["ways"]),
        (&json!("Be <i>kind</i>!"), &json!(["guest-key"]))
    );
    let lift = json!({ "user": dan_is });
    host.done("players/lift", &lift);
    assert!(host.refused("players/lift", &lift).contains("not banned"));

    // One who was given a seat just before, and arrives after.
    let ticket = hosted.game.join(4).unwrap();
    let done = host.done("players/ban", &ban(4, None, false));
    assert_eq!(done["playing"], "coming");
    let why = Player::arrive(ticket).closed();
    assert_eq!(
        why.reason,
        "You are banned from this game. Be <i>kind</i>! The ban has no end."
    );
    host.done("players/lift", &lift);

    // An address holds for a new guest key too, until it is lifted. Behind a proxy that does
    // not say where a player comes from there is none to ban.
    let done = host.done("players/ban", &ban(4, None, true));
    assert_eq!(done["address"], json!(address));
    if address.is_some() {
        let why = hosted.game.join(5).unwrap_err();
        assert!(why.contains("The ban ends in 30 days"), "{why}");
    }
    host.done("players/lift", &lift);
    hosted.game.join(5).unwrap();

    for (wrong, says) in [
        (
            json!({ "user": 99, "hours": 1, "told": "", "note": "", "address": false }),
            "no player",
        ),
        (
            json!({ "user": dan_is, "hours": 0, "told": "", "note": "", "address": false }),
            "an hour",
        ),
    ] {
        let why = host.refused("players/ban", &wrong);
        assert!(why.contains(says), "{why}");
    }
}

#[test]
fn a_host_runs_the_servers_of_this_machine_and_bans_players() {
    let hosted = Hosted::start("running", &["--keep-empty-servers"]);
    host_runs_servers(&hosted, "This machine");
    host_bans(&hosted, None);
}

/// A coordinator with its panel, and an agent that hosts its game servers.
fn with_agent(name: &str) -> (Hosted, Process) {
    let dir = folder("admin", name);
    let (place, save) = (place(&dir), dir.join("save"));
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let args = [
        "coordinator",
        &place,
        "--keep-empty-servers",
        "--admin-listen",
        "127.0.0.1:0",
    ];
    let game = Coordinator::start(&args, save.clone());
    let agent = Process::start(
        server()
            .args(["agent", &place, "--coordinator", &game.url.to_string()])
            .args([
                "--server-host",
                "127.0.0.1",
                "--max-servers",
                "4",
                "--agent-secret",
            ])
            .arg(save.join("agent-secret"))
            .arg("--game-key")
            .arg(save.join(placewright_http::PUBLIC_FILE))
            .arg("--save")
            .arg(dir.join("agent")),
    );
    game.process.wait_for("agent 1 joined");
    let panel = panel_of(&game.process);
    (Hosted { game, panel }, agent)
}

#[test]
fn a_host_runs_the_servers_of_an_agents_machine_and_bans_players() {
    let (hosted, agent) = with_agent("agent");
    host_runs_servers(&hosted, "127.0.0.1");
    host_bans(&hosted, Some("127.0.0.1"));
    let host = Host {
        hosted: &hosted,
        cookie: hosted.sign_in(PASSWORD),
    };
    let now = host.read("servers");
    assert_eq!((&now["room"], &now["agents"]), (&json!(4), &json!(true)));
    let machines = host.read("overview?from=1")["machines"].clone();
    assert_eq!(machines[0]["name"], "Coordinator");
    agent.stop();
}

/// The restart is in the same process, so what the panel keeps of the running game ends with
/// one start and begins with the next.
#[test]
fn what_is_kept_of_the_game_ends_and_begins_again_over_a_restart() {
    let listen = free_port().to_string();
    let hosted = Hosted::start(
        "restarted",
        &["--keep-empty-servers", "--admin-listen", &listen],
    );
    let host = Host {
        hosted: &hosted,
        cookie: hosted.sign_in(PASSWORD),
    };
    let restart = || {
        let path = "/v1/admin/restart";
        let started = host.read("restart")["started"].clone();
        host.done("restart", &json!({ "password": PASSWORD, "warn": 0 }));
        until("started again", || {
            let answer = hosted.try_get(path, &host.cookie)?;
            (answer.status == 200 && answer.json()["started"] != started).then_some(())
        });
    };
    let one = || host.read("players/one?user=1");
    let began = Instant::now();
    let mut played = 0;
    for _ in 0..2 {
        let (_, mut ada) = host.joined(1);
        // Kicked and back, so that there is an outcome to wait for on each start.
        host.done("players/kick", &json!({ "user": 1, "message": "" }));
        assert_eq!(ada.closed().code, close::KICKED);
        let (_, mut ada) = host.joined(1);
        until("in for a second", || {
            (one()["now"]["seconds"].as_u64()? >= 1).then_some(())
        });
        restart();
        assert_eq!(ada.closed().code, close::SHUT_DOWN);
        // The time of who was in when it ended is kept, once.
        let now = one();
        assert_eq!(now["now"], Value::Null);
        let whole = now["played"].as_u64().unwrap();
        assert!(whole > played, "{whole} after {played}");
        assert!(whole <= began.elapsed().as_secs(), "{whole}");
        played = whole;
        let events = host.read("overview?from=1")["events"].to_string();
        assert!(!events.contains("joined game server"), "{events}");
    }
}

/// A place whose script saves what a player has as they come, and again as they leave.
pub(super) const SAVING: &str = r#"<roblox version="4">
<Item class="ServerScriptService" referent="RBXSSS"><Properties><string name="Name">ServerScriptService</string></Properties>
<Item class="Script" referent="RBXS"><Properties><string name="Name">Saves</string><ProtectedString name="Source"><![CDATA[
local store = game:GetService("DataStoreService"):GetDataStore("Save")
local function save(player, coins)
    store:SetAsync("Player_" .. player.UserId, { coins = coins }, { player.UserId })
end
local players = game:GetService("Players")
players.PlayerAdded:Connect(function(player) save(player, 1) end)
players.PlayerRemoving:Connect(function(player) save(player, 7) end)
]]></ProtectedString></Properties></Item></Item>
</roblox>
"#;

#[test]
fn a_kicked_players_last_save_is_not_written_over() {
    let dir = folder("admin", "kick-and-save");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let place = dir.join("saving.rbxlx");
    std::fs::write(&place, SAVING).unwrap();
    let hosted = Hosted::run(&dir, place.to_str().unwrap(), &["--keep-empty-servers"]);
    let host = Host {
        hosted: &hosted,
        cookie: hosted.sign_in(PASSWORD),
    };
    let (_, mut ada) = host.joined(1);
    let at = json!({ "ordered": false, "store": "Save", "scope": "global", "key": "Player_1" });
    let entry = || host.read("data/entry?ordered=false&store=Save&scope=global&key=Player_1");
    let coins = |entry: &Value| {
        let value = entry["latest"]["value"].as_str()?;
        serde_json::from_str::<Value>(value).unwrap()["coins"].as_u64()
    };
    let shown = until("the first save", || {
        let entry = entry();
        (coins(&entry) == Some(1)).then_some(entry)
    });
    assert_eq!(shown["playing"][0]["user"], 1);
    let save = |version: &Value| {
        let value = "{\"coins\": 100}";
        let body = json!({
            "password": PASSWORD, "at": at, "version": version, "value": value, "kick": 1,
        });
        hosted.send("/v1/admin/data/save", &host.cookie, &body)
    };

    // They are out, and what the game saved as they left is shown in place of the edit.
    let refused = save(&shown["latest"]["version"]);
    assert_eq!(refused.status, 409, "{}", refused.body);
    let why = ada.closed();
    assert_eq!(why.code, close::KICKED);
    assert!(
        why.reason.contains("changing your saved data"),
        "{}",
        why.reason
    );
    assert!(
        host.last_action().starts_with("Kicked user 1 to change"),
        "{}",
        host.last_action()
    );
    let newer = refused.json()["now"].clone();
    assert_eq!((coins(&newer), coins(&entry())), (Some(7), Some(7)));

    // Made again from that, with nobody left to kick, it stays.
    let done = save(&newer["latest"]["version"]);
    assert_eq!(done.status, 200, "{}", done.body);
    assert_eq!(coins(&entry()), Some(100));
}

/// The Overview, Game servers and Players screens in headless Chrome at 1360 and 390 pixels
/// wide, as `tests/browser/admin-running.mjs` drives them, with players whose names are markup:
/// an announcement, a kick, a ban and its end, and a server started, drained and stopped. Its
/// pictures are in `target/tmp/admin/running-page/page`. Before that, `admin-demo.mjs` holds
/// the demo in `PLACEWRIGHT_ADMIN_DEMO` to this panel and drives it, with its pictures in
/// `running-page/demo`.
#[test]
#[ignore = "needs Chrome and Node: scripts/browser-check.sh"]
fn the_page_runs_servers_and_bans_players() {
    let dir = folder("admin", "running-page");
    let save = dir.join("save");
    std::fs::create_dir_all(&save).unwrap();
    set_password(&save, NAME, PASSWORD);
    let mut records = SqliteUserRecords::open_in(&save).unwrap();
    // The last is deleted as the demo is compared.
    for seed in 1..=8u8 {
        let key = GuestKey::from_seed(&[seed; 32]).public();
        let name = match seed {
            1 => "<img src=x onerror=\"document.title='taken'\">".to_owned(),
            2 => "</td><script>document.title='taken'</script>".to_owned(),
            n => format!("rider_{n}"),
        };
        let key = Credential::GuestKey(key);
        let user = records.user_named(&key, Some(&name)).unwrap().user;
        // The game is behind a proxy that says nothing, so where they came from is from before.
        let from = Some(Network::parse("192.0.2.7").unwrap());
        let came = UserAsk::Came {
            user,
            from,
            now_ms: 1_000,
        };
        records.ask(came).unwrap();
    }
    drop(records);
    // What three of them have saved, one of it to be erased, and a sale of today.
    let mut store = SqliteDataStore::open_in(&save).unwrap();
    let game = GameId(0);
    for user in [4, 5, 6] {
        let key = DataKey::new(game, "Save", "global", format!("Player_{user}"));
        let write = DataRequest::Set(key, Write::new("{\"coins\":5}", now()));
        ask_and_wait(&mut store, write).unwrap();
    }
    let order = Order {
        goods: Goods::Product,
        item: 71,
        robux: 300,
        through: "paypal".to_owned(),
        amount: Money::new(300, "USD"),
        place: 0,
        made_ms: now(),
        begun: Some("5O1".to_owned()),
        token: None,
        paid: Some("8AB".to_owned()),
    };
    let unique = "a1".to_owned();
    let id = OrderId {
        game,
        user: 5,
        unique,
    };
    let sale = Sale::of(&id, &order, None, Outcome::Given, now());
    ask_and_wait(&mut store, sale.request(None)).unwrap();
    drop(store);
    super::log::a_day(&save);
    // A config file, so that the settings are shown as they are with one.
    let config = dir.join("server.toml");
    let text = format!(
        "pack = '{}'\nkeep-empty-servers = true\nmax-players = 4\nplain-http = true\nadmin-listen = \"127.0.0.1:0\"\n",
        place(&dir)
    );
    std::fs::write(&config, text).unwrap();
    let args = ["run", "--config", config.to_str().unwrap()];
    let game = Coordinator::start(&args, save);
    let panel = panel_of(&game.process);
    let hosted = Hosted { game, panel };
    let answers: Vec<_> = (1..=6u8)
        .map(|seed| hosted.game.join(seed).unwrap())
        .collect();
    // They play on while the page is driven, on a thread that has the connections.
    let (stop, stopped) = channel::<()>();
    let (came, all_came) = channel();
    let playing = std::thread::spawn(move || {
        let mut players: Vec<_> = answers.into_iter().map(Player::arrive).collect();
        came.send(()).unwrap();
        let a_while = Duration::from_millis(50);
        while stopped.recv_timeout(a_while) == Err(RecvTimeoutError::Timeout) {
            for player in &mut players {
                while player.0.recv(Channel::Reliable).is_some() {}
            }
        }
    });
    all_came.recv_timeout(PATIENCE).unwrap();
    // What the panel answers now is also what its demo is held to.
    let demo = std::env::var("PLACEWRIGHT_ADMIN_DEMO").expect("PLACEWRIGHT_ADMIN_DEMO is set");
    let given = [NAME, PASSWORD, &demo];
    super::drive(&hosted, Path::new("admin-demo.mjs"), &given);
    super::drive(&hosted, Path::new("admin-running.mjs"), &[NAME, PASSWORD]);
    drop(stop);
    playing.join().unwrap();
}
