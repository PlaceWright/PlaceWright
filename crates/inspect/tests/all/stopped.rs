//! Scripts stopped at a line in a game that is played in a hidden window, looked at, gone
//! through and let go on. The test is what `placewright-cli dev` is to the program: the link
//! it connects to. Skipped where no window or graphics adapter can be had.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use placewright_testkit::process;
use serde_json::{json, Value};

const PROJECT: &str = r#"{ "name": "Stops", "tree": { "$className": "DataModel",
    "ServerScriptService": { "Main": { "$path": "Main.server.luau" } },
    "StarterPlayer": { "StarterPlayerScripts": { "Main": { "$path": "Main.client.luau" } } },
    "Workspace": { "Floor": { "$className": "Part",
        "$properties": { "Anchored": true, "Size": [64, 1, 64] } } } } }"#;

const SERVER: &str = "\
local total = 0
local function add(n: number)
    local twice = n * 2

    total += twice
    return total
end
local floor = workspace.Floor
local held = { name = \"a\", 7, floor }
while true do
    add(3)
    task.wait(0.05)
end
";

/// Its sort calls a function that cannot wait.
const CLIENT: &str = "\
local count = 0
local runs = game:GetService('RunService')
local function less(a, b)
    return a < b
end
runs.Heartbeat:Connect(function(dt)
    count += 1
    local list = { 2, 1 }
    table.sort(list, less)
end)
";

const SERVER_NAME: &str = "ServerScriptService.Main";
const CLIENT_NAME: &str = "Players.*.PlayerScripts.Main";

/// How long anything may take, with other programs at work too.
const WITHIN: Duration = Duration::from_secs(60);

/// A program of the game, with the connection it made.
struct Plays {
    child: Child,
    said: PathBuf,
    to: TcpStream,
    from: Receiver<Value>,
    /// What came while something else was waited for.
    early: VecDeque<Value>,
    sides: Vec<(String, u64)>,
    asked: u64,
}

fn line(id: u64, name: &str, line: u32) -> Value {
    json!({ "id": id, "line": line, "names": [name] })
}

fn game(name: &str) -> PathBuf {
    let folder = process::folder(env!("CARGO_TARGET_TMPDIR"), "stopped", name);
    std::fs::write(folder.join("default.project.json"), PROJECT).unwrap();
    std::fs::write(folder.join("Main.server.luau"), SERVER).unwrap();
    std::fs::write(folder.join("Main.client.luau"), CLIENT).unwrap();
    folder
}

impl Plays {
    /// Starts it, with these lines set from the start.
    fn start(folder: &Path, name: &str, lines: &Value, more: &[&str]) -> Plays {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let link = folder.join(format!("{name}.json"));
        std::fs::write(&link, json!({ "port": port, "secret": "s" }).to_string()).unwrap();
        let said = folder.join(format!("{name}.txt"));
        let file = File::create(&said).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_placewright-dev-player"))
            .arg(folder)
            .args(["--hidden", "--quality", "1", "--until-input-ends"])
            .arg("--save")
            .arg(folder.join("save"))
            .arg("--link")
            .arg(&link)
            .args(more)
            .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
            .stdin(Stdio::piped())
            .stdout(file.try_clone().unwrap())
            .stderr(file)
            .spawn()
            .unwrap();
        let began = Instant::now();
        let mut to = loop {
            if let Ok((stream, _)) = listener.accept() {
                break stream;
            }
            let ended = child.try_wait().unwrap();
            let said = || std::fs::read_to_string(&said).unwrap();
            assert!(ended.is_none() && began.elapsed() < WITHIN, "{}", said());
            std::thread::sleep(Duration::from_millis(5));
        };
        to.set_nonblocking(false).unwrap();
        let mut reads = BufReader::new(to.try_clone().unwrap());
        let mut secret = String::new();
        reads.read_line(&mut secret).unwrap();
        assert_eq!(secret, "s\n");
        let (tells, from) = mpsc::channel();
        std::thread::spawn(move || {
            for line in reads.lines().map_while(Result::ok) {
                if tells.send(serde_json::from_str(&line).unwrap()).is_err() {
                    return;
                }
            }
        });
        let told = format!("{}\n", json!({ "do": "breakpoints", "breakpoints": lines }));
        to.write_all(told.as_bytes()).unwrap();
        let plays: Value = from.recv_timeout(WITHIN).unwrap();
        assert_eq!(plays["do"], "plays");
        Plays {
            child,
            said,
            to,
            from,
            early: VecDeque::new(),
            sides: Vec::new(),
            asked: 0,
        }
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.said).unwrap()
    }

    fn tell(&mut self, what: &Value) {
        self.to.write_all(format!("{what}\n").as_bytes()).unwrap();
    }

    /// What comes next, and by when.
    fn hear(&mut self, within: Duration) -> Result<Value, RecvTimeoutError> {
        let said = self.from.recv_timeout(within)?;
        if said["event"] == "side" {
            let name = said["name"].as_str().unwrap().to_owned();
            self.sides.push((name, said["side"].as_u64().unwrap()));
        }
        Ok(said)
    }

    /// The next of an event. None once the program has ended.
    fn next(&mut self, event: &str) -> Option<Value> {
        let began = Instant::now();
        loop {
            let said = match self.early.pop_front() {
                Some(said) => Ok(said),
                None => self.hear(Duration::from_millis(100)),
            };
            match said {
                Ok(said) if said["event"] == event => return Some(said),
                Ok(_) => {}
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    assert!(began.elapsed() < WITHIN, "no {event}: {}", self.said());
                }
            }
        }
    }

    fn side(&self, name: &str) -> u64 {
        let mut sides = self.sides.iter().rev();
        sides.find(|(its, _)| its.starts_with(name)).unwrap().1
    }

    /// Waits until a script stops. Gives the side, why, and the name and line of each function.
    fn stops(&mut self) -> (u64, String, Vec<(String, u64)>) {
        let said = self
            .next("stopped")
            .unwrap_or_else(|| panic!("{}", self.said()));
        let frames = said["frames"].as_array().unwrap().iter();
        let frames = frames.map(|it| {
            let name = it["name"].as_str().unwrap().to_owned();
            (name, it["line"].as_u64().unwrap())
        });
        let why = said["why"].as_str().unwrap().to_owned();
        (said["side"].as_u64().unwrap(), why, frames.collect())
    }

    /// The line it stops at, once it has gone on like this.
    fn goes(&mut self, side: u64, how: &str) -> u64 {
        self.tell(&json!({ "do": "go", "side": side, "how": how }));
        let (stopped, _, frames) = self.stops();
        assert_eq!(stopped, side);
        frames[0].1
    }

    fn ask(&mut self, side: u64, what: Value) -> Value {
        self.asked += 1;
        let number = self.asked;
        self.tell(&json!({ "do": "ask", "side": side, "number": number, "what": what }));
        let answer = self.next("answer").unwrap();
        assert_eq!(answer["number"], number);
        answer
    }

    fn is(&mut self, side: u64, expression: &str) -> String {
        let answer = self.ask(side, json!({ "expression": expression, "frame": 0 }));
        let words = answer["value"]["value"].as_str();
        words.map_or_else(|| answer["problem"].to_string(), str::to_owned)
    }

    /// The names of a function that is stopped in, each with its value in words.
    fn holds(&mut self, side: u64, frame: u64, which: &str) -> Vec<(String, String, u64)> {
        let inside = self.ask(side, json!({ "frame": frame }))[which].clone();
        self.inside(side, &inside)
    }

    fn inside(&mut self, side: u64, number: &Value) -> Vec<(String, String, u64)> {
        let answer = self.ask(side, json!({ "inside": number }));
        let text = |it: &Value| it.as_str().unwrap().to_owned();
        let values = answer["values"].as_array().unwrap().iter();
        let values = values.map(|it| {
            let inside = it["inside"].as_u64().unwrap();
            (text(&it["name"]), text(&it["value"]), inside)
        });
        values.collect()
    }

    /// Its input ends, and so does it, whatever is stopped.
    fn close(mut self) -> String {
        drop(self.child.stdin.take());
        let status = self.child.wait().unwrap();
        assert!(status.success(), "{}", self.said());
        self.said()
    }

    /// Whether it ended as there is no window or graphics adapter, which is no failure here.
    fn has_no_graphics(&mut self) -> bool {
        let began = Instant::now();
        loop {
            // The server's scripts run before there is a window.
            if self.child.try_wait().unwrap().is_some() {
                let said = self.said();
                assert!(process::says_no_graphics(&said), "{said}");
                process::no_graphics(std::env::var_os(process::REQUIRE_VARIABLE), &said);
                return true;
            }
            if self
                .sides
                .iter()
                .any(|(name, _)| name.starts_with("Player"))
            {
                return false;
            }
            assert!(began.elapsed() < WITHIN, "{}", self.said());
            while let Ok(said) = self.hear(Duration::from_millis(50)) {
                self.early.push_back(said);
            }
        }
    }
}

impl Drop for Plays {
    fn drop(&mut self) {
        // One that has ended cannot be stopped.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn names(held: &[(String, String, u64)]) -> Vec<(&str, &str)> {
    let held = held.iter();
    held.map(|(name, value, _)| (name.as_str(), value.as_str()))
        .collect()
}

#[test]
fn a_script_of_the_server_is_stopped_as_it_starts_looked_at_and_gone_through() {
    let folder = game("server");
    let mut plays = Plays::start(&folder, "said", &json!([line(1, SERVER_NAME, 1)]), &[]);
    let (server, why, frames) = plays.stops();
    assert_eq!(
        (why.as_str(), &frames[..]),
        ("breakpoint", &[(String::new(), 1)][..])
    );
    assert_eq!(server, plays.side("Server"));

    // A line with no code is put on the next that has some, and one after the last nowhere.
    let lines = json!([line(2, SERVER_NAME, 4), line(3, SERVER_NAME, 90)]);
    plays.tell(&json!({ "do": "breakpoints", "breakpoints": lines }));
    let told = [(); 2].map(|()| plays.next("line").unwrap());
    assert_eq!((&told[0]["id"], &told[0]["line"]), (&json!(2), &json!(5)));
    assert_eq!((&told[1]["id"], &told[1]["line"]), (&json!(3), &json!(0)));

    assert_eq!(plays.goes(server, "on"), 5);
    if plays.has_no_graphics() {
        return;
    }
    let locals = plays.holds(server, 0, "locals");
    assert_eq!(names(&locals), [("n", "3"), ("twice", "6")]);
    let upvalues = plays.holds(server, 0, "upvalues");
    assert_eq!(names(&upvalues), [("total", "0")]);
    // What called it, with a table that is opened.
    let above = plays.holds(server, 1, "locals");
    let held = above.iter().find(|(name, ..)| name == "held").unwrap();
    let inside = plays.inside(server, &json!(held.2));
    assert_eq!(inside.len(), 3, "{inside:?}");
    assert!(names(&inside).contains(&("name", "\"a\"")), "{inside:?}");
    let floor = inside.iter().find(|(name, ..)| name == "[2]").unwrap();
    let own = plays.inside(server, &json!(floor.2));
    assert!(names(&own).contains(&("Anchored", "true")), "{own:?}");

    assert_eq!(plays.is(server, "total + twice * 2"), "12");
    assert_eq!(plays.is(server, "workspace.Floor.Name"), "\"Floor\"");
    assert!(plays.is(server, "nothing.here").contains("index nil"));
    assert!(plays
        .is(server, "(function() while true do end end)()")
        .contains("too long"));
    assert!(plays.is(server, "task.wait()").contains("waits"));

    // Out of the function, past a wait, and into the function again, which breaks at none of
    // the lines that were set for a step once it has ended.
    assert_eq!(plays.goes(server, "over"), 6);
    assert_eq!(plays.is(server, "total"), "6");
    plays.tell(&json!({ "do": "breakpoints", "breakpoints": [] }));
    let after = plays.goes(server, "out");
    assert!([10, 11, 12].contains(&after), "{after}");
    while plays.goes(server, "over") != 11 {}
    assert_eq!(plays.goes(server, "into"), 3);
    assert_eq!(plays.goes(server, "over"), 5);
    plays.tell(&json!({ "do": "go", "side": server, "how": "on" }));
    plays.next("going").unwrap();

    // Only where a condition is true, and one that fails stops and says why.
    let mut when = line(4, SERVER_NAME, 6);
    when["condition"] = json!("total >= 60");
    plays.tell(&json!({ "do": "breakpoints", "breakpoints": [when] }));
    plays.stops();
    let total: f64 = plays.is(server, "total").parse().unwrap();
    assert!(total >= 60.0);
    when["condition"] = json!("total.x.y");
    plays.tell(&json!({ "do": "breakpoints", "breakpoints": [when] }));
    plays.tell(&json!({ "do": "go", "side": server, "how": "on" }));
    let stopped = plays.next("stopped").unwrap();
    assert!(stopped["words"].as_str().unwrap().contains("index number"));
    // It is closed while that is stopped.
    let said = plays.close();
    assert!(!said.contains("error"), "{said}");
}

#[test]
fn a_script_of_the_client_is_stopped_while_the_whole_game_stands_still() {
    let folder = game("client");
    let lines = json!([line(1, CLIENT_NAME, 7)]);
    let mut plays = Plays::start(&folder, "said", &lines, &[]);
    if plays.has_no_graphics() {
        return;
    }
    let (client, _, frames) = plays.stops();
    assert_eq!(client, plays.side("Player 1"));
    assert_eq!(frames[0].1, 7);
    let held = plays.holds(client, 0, "locals");
    assert_eq!(held[0].0, "dt");

    // The server's script waits for the game's clock too.
    let server = plays.side("Server");
    let total = |plays: &mut Plays| plays.is(server, "time()");
    let before = total(&mut plays);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(total(&mut plays), before);

    assert_eq!(plays.goes(client, "over"), 8);
    assert_eq!(plays.goes(client, "over"), 9);
    // The comparison is called by the sort, which cannot wait, so the window does.
    plays.tell(&json!({ "do": "breakpoints", "breakpoints": [line(2, CLIENT_NAME, 4)] }));
    assert_eq!(plays.goes(client, "on"), 4);
    assert_eq!(names(&plays.holds(client, 0, "locals")).len(), 2);
    assert_eq!(plays.is(client, "a + b"), "3");
    plays.tell(&json!({ "do": "breakpoints", "breakpoints": [] }));
    plays.tell(&json!({ "do": "go", "side": client, "how": "on" }));
    plays.next("going").unwrap();

    // Stopped from outside, at no line, and gone on with.
    plays.tell(&json!({ "do": "pause", "side": client }));
    assert_eq!(plays.stops().1, "pause");
    let count = |plays: &mut Plays| plays.is(client, "time()");
    let stood = count(&mut plays);
    assert_eq!(count(&mut plays), stood);
    plays.tell(&json!({ "do": "go", "side": client, "how": "on" }));
    plays.next("going").unwrap();
    // With nobody at the other end nothing stays stopped.
    plays.tell(&json!({ "do": "breakpoints", "breakpoints": [line(3, CLIENT_NAME, 8)] }));
    plays.stops();
    plays.to.shutdown(std::net::Shutdown::Both).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let said = plays.close();
    assert!(!said.contains("error"), "{said}");
}

#[test]
fn a_script_stops_in_a_process_of_its_own_and_the_servers_with_it() {
    let folder = game("apart");
    let meeting = folder.join("servers");
    let at = meeting.to_str().unwrap();
    let mut servers = Plays::start(&folder, "serves", &json!([]), &["--serve", at]);
    let began = Instant::now();
    while !meeting.is_file() {
        assert!(began.elapsed() < WITHIN, "{}", servers.said());
        std::thread::sleep(Duration::from_millis(5));
    }
    let more = ["--with", at, "--player", "1", "--of", "1"];
    let lines = json!([line(1, CLIENT_NAME, 7)]);
    let mut player = Plays::start(&folder, "plays", &lines, &more);
    if player.has_no_graphics() {
        return;
    }
    let (client, ..) = player.stops();
    while servers.sides.is_empty() {
        servers.next("side").unwrap();
    }
    let server = servers.side("Server");
    // The word that all is to stand still is on its way for a moment.
    std::thread::sleep(Duration::from_millis(300));
    let time = |servers: &mut Plays| servers.is(server, "time()");
    let stood = time(&mut servers);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(time(&mut servers), stood);
    assert_eq!(player.goes(client, "over"), 8);
    player.tell(&json!({ "do": "breakpoints", "breakpoints": [] }));
    player.tell(&json!({ "do": "go", "side": client, "how": "on" }));
    player.next("going").unwrap();

    servers.tell(&json!({ "do": "breakpoints", "breakpoints": [line(2, SERVER_NAME, 5)] }));
    let (stopped, ..) = servers.stops();
    assert_eq!(stopped, server);
    assert_eq!(servers.is(server, "twice"), "6");
    assert_eq!(servers.goes(server, "over"), 6);
    servers.tell(&json!({ "do": "breakpoints", "breakpoints": [] }));
    servers.tell(&json!({ "do": "go", "side": server, "how": "on" }));
    servers.next("going").unwrap();
    for said in [player.close(), servers.close()] {
        assert!(!said.contains("error"), "{said}");
    }
}
