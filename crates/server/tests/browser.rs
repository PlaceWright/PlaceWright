//! The browser checks: a coordinator started with `run` serves a page, and headless
//! Chrome runs it.
//!
//! - In the first, the page, in plain JavaScript (`tests/browser/check.js`), logs two
//!   guests in, joins the game server over WebTransport with their tickets, has one's
//!   movement reach the other as datagrams, and sees a join with no ticket and a wrong
//!   certificate hash refused.
//! - In the second, the browser client itself, built by `scripts/build-web.sh` into the
//!   folder `PLACEWRIGHT_WEB` names, with the client pack `PLACEWRIGHT_PACK` names beside
//!   it, joins the place `PLACEWRIGHT_BASEPLATE` names (or a small one) with a ticket,
//!   draws what the server sent with the pack's images, and leaves;
//!   `tests/browser/client-check.html` watches it and sends back a screenshot.
//!
//! - In the third, the mixed session, the browser client and a native client,
//!   `placewright-player` as `PLACEWRIGHT_PLAYER` names it, join the same game server
//!   on the Baseplate. `tests/browser/mixed.mjs` drives the page over Chrome's DevTools
//!   protocol: it walks and jumps by key events and turns the camera by mouse events,
//!   all through the page's own DOM events, screenshots the page with the native
//!   player in view, and reloads it to see the same user. The native client walks by
//!   recorded input and prints where it sees the browser player.
//!
//! - In the fourth, the browser client's page is served from a second origin, a file
//!   server of the test's own, and joins with `?join=<url>` a coordinator that allows
//!   that origin and keeps a game server ready; in the fifth, one that does not allow
//!   it, and an address where nothing listens, each turn into a fault in words.
//!
//! - In the sixth, the packager's outputs, as `scripts/outputs-check.py --web` builds
//!   them under the folder `PLACEWRIGHT_OUTPUTS` names: the server output's own
//!   executable serves its browser output, which joins; a browser output of a second
//!   build of the game, from another origin, is refused with the words for another
//!   version on its loading screen. Skipped without that folder.
//!
//! - In the seventh, the scripts of a place on both sides talk through every kind of
//!   remote, and the browser's player simulates a loose part.
//!
//! - In the eighth, `tests/browser/devices.mjs` plays a small place as a phone would,
//!   by touch events over the DevTools protocol: it walks, jumps and turns the camera
//!   with the default touch controls, spreads two fingers, and types in a text box, and
//!   hears a sound that the page's audio thread measures. Then
//!   it plays by gamepad. The protocol cannot make one, so the page is given a
//!   `navigator.getGamepads` of the driver's own, which the page reads as it would the
//!   browser's.
//!
//! - In the ninth, the servers of a packaged game of two places teleport the browser's
//!   player from one to the other and back; the client then plays and leaves as in the
//!   second.
//!
//! - In the tenth, `tests/browser/pointer.mjs` watches the page's cursor and its pointer lock while the
//!   right button turns the camera and in first person.
//!
//! - In the eleventh, `tests/browser/menu.mjs` opens the core menu of a packaged game, goes
//!   in and out of fullscreen, leaves and joins again; then plays the game with the menu
//!   hidden and a window to start in, as its developer may choose.
//!
//! The server's log must show each user given a ticket, joining and leaving. They need
//! Chrome, so they are ignored by default: `bash scripts/browser-check.sh` runs them.
//! `PLACEWRIGHT_CHROME` names the browser if it is not where it usually is.

mod support;

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use placewright_pack::image::Effort;
use placewright_pack::{GameOptions, Side};
use placewright_packager::{Built, Project};
use placewright_roles::BUILD_ID;
use placewright_testkit::{remotes, travel};
use support::{folder, Process};

/// How long the page has to finish.
const PAGE_TIMEOUT: Duration = Duration::from_secs(60);

fn chrome() -> PathBuf {
    if let Some(path) = std::env::var_os("PLACEWRIGHT_CHROME") {
        return PathBuf::from(path);
    }
    let known = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    ];
    known
        .iter()
        .map(PathBuf::from)
        .find(|path| path.exists())
        .expect("no Chrome found: set PLACEWRIGHT_CHROME to the browser's executable")
}

/// Reads a child's output a line at a time into a shared log, and sends each line on.
fn collect(
    output: impl std::io::Read + Send + 'static,
) -> (Arc<Mutex<Vec<String>>>, mpsc::Receiver<String>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let (tell, told) = mpsc::channel();
    let kept = log.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { return };
            kept.lock().unwrap().push(line.clone());
            let _ = tell.send(line);
        }
    });
    (log, told)
}

/// A copy of a folder and everything in it.
fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            copy_folder(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// Stops a process when the test ends, however it ends.
struct Stopped(Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A coordinator serving `web`, and its address.
struct Running {
    url: String,
    process: Process,
}

impl Running {
    fn start(command: &mut Command) -> Running {
        let mut process = Process::start(command);
        Running {
            url: process.coordinator_address(),
            process,
        }
    }
}

/// Starts one with `run` in `dir`.
fn run(dir: &Path, web: &Path, place: Option<&Path>, extra: &[&str]) -> Running {
    let place = match place {
        Some(place) => place.to_owned(),
        None => support::place(dir).into(),
    };
    // Plain HTTP on this machine: a browser counts http://127.0.0.1 as a secure origin.
    Running::start(
        support::server()
            .arg("run")
            .arg(&place)
            .args(["--plain-http", "--listen", "127.0.0.1:0", "--web-root"])
            .arg(web)
            .arg("--save")
            .arg(dir.join("save"))
            .args(extra),
    )
}

/// What a page said.
struct Said {
    /// Its `CHECK` lines.
    checks: Vec<String>,
    /// What its `CHECK-DONE` line carried, if it finished.
    done: Option<String>,
    /// The base64 its `CHECK-SHOT` lines carried, in order.
    shot: String,
}

/// Opens `page` in headless Chrome with a profile of its own in `dir`, and returns what
/// it said.
fn open(dir: &Path, page: &str, gpu: bool) -> Said {
    let mut command = Command::new(chrome());
    command.args([
        "--headless=new",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-extensions",
        "--enable-logging=stderr",
        "--v=0",
    ]);
    if gpu {
        // WebGPU in headless Chrome: allowed, and on whatever adapter the machine has.
        command.args(["--enable-unsafe-webgpu", "--ignore-gpu-blocklist"]);
    } else {
        command.arg("--disable-gpu");
    }
    let mut browser = command
        .arg(format!("--user-data-dir={}", dir.join("chrome").display()))
        .arg(page)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (_, lines) = collect(browser.stderr.take().unwrap());
    let _browser = Stopped(browser);

    let mut checks = Vec::new();
    let mut shot = String::new();
    let started = Instant::now();
    while started.elapsed() < PAGE_TIMEOUT {
        let Ok(line) = lines.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        let Some(said) = console(&line) else { continue };
        if let Some(piece) = said.strip_prefix("CHECK-SHOT ") {
            let (_, data) = piece.split_once(' ').unwrap_or_default();
            shot.push_str(data);
            continue;
        }
        eprintln!("page: {said}");
        if let Some(result) = said.strip_prefix("CHECK-DONE ") {
            return Said {
                checks,
                done: Some(result.to_owned()),
                shot,
            };
        }
        if said.starts_with("CHECK") {
            checks.push(said);
        }
    }
    Said {
        checks,
        done: None,
        shot,
    }
}

/// Decodes standard base64.
fn base64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("not base64: {c}"),
    };
    let mut bytes = Vec::new();
    let mut bits = 0u32;
    let mut count = 0;
    for c in text.bytes().filter(|&c| c != b'=') {
        bits = (bits << 6) | u32::from(value(c));
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    bytes
}

/// Waits for the server to hear `users` leave, then stops it, and returns its log.
fn stop(running: Running, users: usize) -> Vec<String> {
    let left = || {
        let log = running.process.lines();
        log.iter()
            .filter(|line| line.contains("left game server"))
            .count()
    };
    let waited = Instant::now();
    while left() < users && waited.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let log = running.process.stop();
    for line in &log {
        eprintln!("server: {line}");
    }
    log
}

/// Checks that the log shows each of `users` given a ticket to the first game server,
/// let in, and leaving it.
fn assert_joined_and_left(log: &[String], users: &[u64]) {
    let has = |text: &str| log.iter().any(|line| line.contains(text));
    for user in users {
        assert!(
            has(&format!("user {user} given a ticket to game server 1")),
            "{log:#?}"
        );
        assert!(has(&format!("user {user} joined")), "{log:#?}");
        assert!(has(&format!("user {user} left game server 1")), "{log:#?}");
    }
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_browser_joins_with_a_ticket_and_plays_over_webtransport() {
    let dir = folder("browser", "join");
    let web = dir.join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), include_str!("browser/index.html")).unwrap();
    std::fs::write(web.join("check.js"), include_str!("browser/check.js")).unwrap();
    let running = run(&dir, &web, None, &[]);

    let page = format!("{}/?build={}", running.url, placewright_roles::BUILD_ID);
    let Said { checks, done, .. } = open(&dir, &page, false);
    let log = stop(running, 2);

    let done = done.expect("the page did not finish");
    assert!(
        done.contains(r#""ok":true"#),
        "the page failed: {checks:#?}"
    );
    assert_joined_and_left(&log, &[1, 2]);
    assert!(
        log.iter()
            .any(|line| line.contains("a message was dropped")),
        "the full-sized datagram arrived: {log:#?}"
    );
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn the_browser_client_completes_a_ticketed_join() {
    let given = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("{name} names no folder: run scripts/browser-check.sh"))
    };
    let dir = folder("browser", "client");
    let web = dir.join("web");
    copy_folder(&given("PLACEWRIGHT_WEB"), &web);
    // The client pack, beside the page where the page looks by default.
    copy_folder(&given("PLACEWRIGHT_PACK"), &web.join("pack"));
    let baseplate = std::env::var_os("PLACEWRIGHT_BASEPLATE").map(PathBuf::from);
    std::fs::write(
        web.join("client-check.html"),
        include_str!("browser/client-check.html"),
    )
    .unwrap();
    let running = run(&dir, &web, baseplate.as_deref(), &[]);

    let page = format!("{}/client-check.html", running.url);
    let Said { checks, done, shot } = open(&dir, &page, true);
    let log = stop(running, 1);
    if !shot.is_empty() {
        let path = dir.join("browser-client.png");
        std::fs::write(&path, base64(&shot)).unwrap();
        eprintln!("the client's picture: {}", path.display());
    }

    let done = done.expect("the page did not finish");
    assert!(
        done.contains(r#""ok":true"#),
        "the client failed: {checks:#?}"
    );
    assert_joined_and_left(&log, &[1]);
}

/// Every kind of remote, and a loose part given to the player, between the browser client
/// and the server over WebTransport.
#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn remotes_and_a_players_parts_cross_to_a_browser() {
    let dir = folder("browser", "remotes");
    let web = client_web(&dir);
    let place = dir.join("remotes.rbxlx");
    std::fs::write(&place, remotes::place()).unwrap();
    let running = run(&dir, &web, Some(&place), &[]);
    let page = format!("{}/client-check.html", running.url);
    let Said { checks, done, .. } = open(&dir, &page, true);
    let log = stop(running, 1).join("\n");
    let done = done.expect("the page did not finish");
    assert!(done.contains(r#""ok":true"#), "{checks:#?}");
    for check in remotes::CHECKS {
        assert!(log.contains(check), "no `{check}` in {log}");
    }
}

/// The packs of a game, compressed quickly.
fn bake(project: &Project) -> Built {
    placewright_packager::build_with(project, BUILD_ID, Effort::Quick, &mut |_| {}).unwrap()
}

/// Starts the server of a packaged game in `dir`, with its browser client.
fn run_packaged(dir: &Path, built: &Built) -> Running {
    let web = client_web(dir);
    std::fs::remove_dir_all(web.join("pack")).unwrap();
    for (pack, folder) in [
        (&built.client, web.join("pack")),
        (&built.server, dir.join("pack")),
    ] {
        placewright_assets::write_folder(pack, &folder).unwrap();
    }
    run(dir, &web, Some(&dir.join("pack")), &[])
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_browsers_player_is_teleported_between_places() {
    let dir = folder("browser", "teleports");
    let project = placewright_packager::read(&travel::write(&dir).unwrap()).unwrap();
    let running = run_packaged(&dir, &bake(&project));
    let page = format!("{}/client-check.html?trips=2", running.url);
    let Said { checks, done, .. } = open(&dir, &page, true);
    let log = stop(running, 1).join("\n");
    let done = done.expect("the page did not finish");
    assert!(done.contains(r#""ok":true"#), "{checks:#?}");
    for check in travel::CHECKS {
        assert!(log.contains(check), "no `{check}` in {log}");
    }
}

/// Serves the files of `root` over plain HTTP on 127.0.0.1, at a port the system
/// chooses, from a thread of its own for as long as the test runs: a second origin
/// for the page. Returns its origin.
fn serve_files(root: &Path) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let root = root.to_owned();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let root = root.clone();
            std::thread::spawn(move || {
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                // The rest of the head is not needed.
                let mut header = String::new();
                while reader.read_line(&mut header).is_ok_and(|n| n > 2) {
                    header.clear();
                }
                let path = line.split(' ').nth(1).unwrap_or("/");
                let path = path.split('?').next().unwrap_or_default();
                let mut file = root.clone();
                for segment in path.split('/').filter(|s| !s.is_empty()) {
                    assert!(!segment.starts_with('.'), "the page asked for {path}");
                    file.push(segment);
                }
                if path.ends_with('/') {
                    file.push("index.html");
                }
                let kind = match file.extension().and_then(|e| e.to_str()) {
                    Some("html") => "text/html; charset=utf-8",
                    Some("js") => "text/javascript; charset=utf-8",
                    Some("wasm") => "application/wasm",
                    _ => "application/octet-stream",
                };
                let answer = match std::fs::read(&file) {
                    Ok(bytes) => {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
                             Cache-Control: no-cache\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        );
                        [head.into_bytes(), bytes].concat()
                    }
                    Err(_) => {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                let _ = stream.write_all(&answer);
            });
        }
    });
    origin
}

/// The browser client's page and its pack in a folder of `dir`, with the check pages.
fn client_web(dir: &Path) -> PathBuf {
    let given = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("{name} names no folder: run scripts/browser-check.sh"))
    };
    let web = dir.join("web");
    copy_folder(&given("PLACEWRIGHT_WEB"), &web);
    copy_folder(&given("PLACEWRIGHT_PACK"), &web.join("pack"));
    std::fs::write(
        web.join("client-check.html"),
        include_str!("browser/client-check.html"),
    )
    .unwrap();
    std::fs::write(
        web.join("fault-check.html"),
        include_str!("browser/fault-check.html"),
    )
    .unwrap();
    web
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_page_from_another_origin_joins_a_ready_server() {
    let dir = folder("browser", "cross-origin");
    let web = client_web(&dir);
    let origin = serve_files(&web);
    let baseplate = std::env::var_os("PLACEWRIGHT_BASEPLATE").map(PathBuf::from);
    let running = run(
        &dir,
        &web,
        baseplate.as_deref(),
        &["--allow-origin", &origin, "--ready-server"],
    );
    // The game server is ready before the page asks.
    let waited = Instant::now();
    let ready = |log: &[String]| log.iter().any(|line| line.contains("is ready"));
    while !ready(&running.process.lines()) && waited.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let page = format!("{origin}/client-check.html?join={}", running.url);
    let Said { checks, done, .. } = open(&dir, &page, true);
    let log = stop(running, 1);
    let done = done.expect("the page did not finish");
    assert!(
        done.contains(r#""ok":true"#),
        "the client failed: {checks:#?}"
    );
    assert_joined_and_left(&log, &[1]);
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_join_that_cannot_reach_its_coordinator_is_a_fault_in_words() {
    let dir = folder("browser", "fault");
    let web = client_web(&dir);
    let origin = serve_files(&web);
    // A coordinator that does not allow the page's origin, and an address where nothing
    // listens.
    let running = run(&dir, &web, None, &[]);
    let nothing = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    for (name, coordinator) in [("refused", &running.url), ("nothing", &nothing)] {
        let page = format!("{origin}/fault-check.html?join={coordinator}");
        let Said { checks, done, .. } = open(&dir.join(name), &page, true);
        let done = done.unwrap_or_else(|| panic!("the page did not finish: {checks:#?}"));
        assert!(done.contains(r#""ok":true"#), "{name}: {done}");
        assert!(done.contains("Cannot reach the game"), "{name}: {done}");
    }
    let log = stop(running, 0);
    assert!(
        !log.iter().any(|line| line.contains("given a ticket")),
        "{log:#?}"
    );
}

/// What a page wrote to its console, from a line of Chrome's log such as
/// `[...:INFO:CONSOLE:12] "CHECK ...", source: http://... (12)`.
fn console(line: &str) -> Option<String> {
    if !line.contains(":CONSOLE") {
        return None;
    }
    let start = line.find("] \"")? + 3;
    let end = line.rfind("\", source:")?;
    line.get(start..end).map(str::to_owned)
}

/// What the native client runs: it prints where it sees each other player's character,
/// four times a second.
const WATCH: &str = r#"
local Players = game:GetService("Players")
while true do
    for _, player in Players:GetPlayers() do
        local character = player.Character
        local root = character and character:FindFirstChild("HumanoidRootPart")
        if player ~= Players.LocalPlayer and root then
            local at = root.Position
            print(`SEEN {player.Name} {at.X} {at.Y} {at.Z}`)
        end
    end
    task.wait(0.25)
end
"#;

/// The native client's seconds of play: long enough for the page to join, watch it,
/// walk, jump, turn and reload.
const NATIVE_SECONDS: u32 = 45;

/// The native client's recorded input: forwards and back again, over and over, and
/// then it closes.
fn native_walk() -> String {
    let mut lines = String::new();
    let mut at = 1;
    while at + 4 < NATIVE_SECONDS {
        lines.push_str(&format!(
            "{at} key down W\n{at}.5 key up W\n{} key down S\n{}.5 key up S\n",
            at + 2,
            at + 2
        ));
        at += 4;
    }
    lines.push_str(&format!("{NATIVE_SECONDS} close\n"));
    lines
}

/// Runs a driver of `tests/browser` by its name, to its end, and returns the JSON it
/// ended with.
fn drive(name: &str, url: &str, work: &Path, extra: &[&str]) -> String {
    let driver = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/browser/{name}.mjs"));
    let mut node = Command::new("node")
        .arg(&driver)
        .arg(url)
        .arg(chrome())
        .arg(work)
        .args(extra)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("cannot start node");
    let (_, lines) = collect(node.stdout.take().unwrap());
    let _node = Stopped(node);
    let end = format!("{}-DONE ", name.to_uppercase());
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(150) {
        let Ok(line) = lines.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        eprintln!("page: {line}");
        if let Some(done) = line.strip_prefix(&end) {
            return done.to_owned();
        }
    }
    panic!("the page did not finish");
}

/// A number field of the driver's JSON result, as `"name":<number>`.
fn number(json: &str, name: &str) -> Option<f64> {
    let start = json.find(&format!("\"{name}\":"))? + name.len() + 3;
    let rest = &json[start..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

#[test]
#[ignore = "opens headless Chrome and a native client: run scripts/browser-check.sh"]
fn a_browser_player_and_a_windows_player_see_each_other_move() {
    let given = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .unwrap_or_else(|| panic!("{name} is not set: run scripts/browser-check.sh"))
    };
    let Some(baseplate) = std::env::var_os("PLACEWRIGHT_BASEPLATE").map(PathBuf::from) else {
        eprintln!("the mixed session needs the Baseplate, which PLACEWRIGHT_BASEPLATE names");
        return;
    };
    let dir = folder("browser", "mixed");
    let web = dir.join("web");
    copy_folder(&given("PLACEWRIGHT_WEB"), &web);
    copy_folder(&given("PLACEWRIGHT_PACK"), &web.join("pack"));
    let running = run(&dir, &web, Some(&baseplate), &[]);

    let watch = dir.join("watch.luau");
    std::fs::write(&watch, WATCH).unwrap();
    let walk = dir.join("walk.txt");
    std::fs::write(&walk, native_walk()).unwrap();
    let mut native = Command::new(given("PLACEWRIGHT_PLAYER"))
        .args(["--join", &running.url, "--hidden", "--save"])
        .arg(dir.join("native"))
        .arg("--script")
        .arg(&watch)
        .arg("--input")
        .arg(&walk)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (native_said, _) = collect(native.stdout.take().unwrap());
    let (native_errors, _) = collect(native.stderr.take().unwrap());
    let mut native = Stopped(native);

    let done = drive("mixed", &running.url, &dir.join("page"), &[]);

    // The native client closes by itself once its recorded input ends.
    let waited = Instant::now();
    while native.0.try_wait().unwrap().is_none() && waited.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let status = native.0.try_wait().unwrap();
    for line in native_errors.lock().unwrap().iter() {
        eprintln!("native: {line}");
    }
    let log = stop(running, 3);
    assert!(
        status.is_some_and(|status| status.success()),
        "the native client did not finish cleanly: {status:?}"
    );

    assert!(done.contains(r#""ok":true"#), "the page failed: {done}");
    let field = |name: &str| number(&done, name).unwrap_or_else(|| panic!("no {name} in {done}"));
    let user = field("user");
    assert_eq!(field("userAfterReload"), user, "a reload is another user");
    assert!(
        field("walked") > 3.0,
        "the browser player did not walk: {done}"
    );
    assert!(
        field("jumped") > 1.0,
        "the browser player did not jump: {done}"
    );
    assert!(field("turned") > 10.0, "the camera did not turn: {done}");
    assert!(
        field("otherMoved") > 2.0,
        "the page did not see the native player move: {done}"
    );

    // The native client saw the browser player move.
    let name = format!("Guest{user}");
    let seen: Vec<[f64; 3]> = native_said
        .lock()
        .unwrap()
        .iter()
        .filter_map(|line| {
            let mut words = line.strip_prefix("SEEN ")?.split(' ');
            (words.next()? == name).then_some(())?;
            let mut at = [0.0; 3];
            for value in &mut at {
                *value = words.next()?.parse().ok()?;
            }
            Some(at)
        })
        .collect();
    let moved = seen
        .iter()
        .map(|at| {
            let d: f64 = (0..3).map(|i| (at[i] - seen[0][i]).powi(2)).sum();
            d.sqrt()
        })
        .fold(0.0, f64::max);
    eprintln!(
        "the native client saw {name} {} times, moving {moved:.1} studs",
        seen.len()
    );
    assert!(
        moved > 3.0,
        "the native client did not see the browser player move"
    );
    let has = |text: &str| log.iter().any(|line| line.contains(text));
    assert!(has(&format!("user {user} joined")), "{log:#?}");
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_browser_plays_by_touch_and_by_gamepad() {
    let dir = folder("browser", "devices");
    let web = client_web(&dir);
    let place = dir.join("devices.rbxlx");
    let client = include_str!("browser/devices.luau");
    std::fs::write(&place, remotes::scripted(client, "")).unwrap();
    let running = run(&dir, &web, Some(&place), &[]);
    let done = drive("devices", &running.url, &dir.join("page"), &[]);
    stop(running, 1);
    assert!(done.contains(r#""ok":true"#), "the page failed: {done}");
    let field = |name: &str| number(&done, name).unwrap_or_else(|| panic!("no {name} in {done}"));
    for (what, least) in [
        ("touchWalked", 3.0),
        ("touchJumped", 1.0),
        ("touchTurned", 10.0),
        ("padWalked", 3.0),
        ("padJumped", 1.0),
        ("padTurned", 10.0),
        ("soundTime", 0.1),
        ("sounds", 0.5),
    ] {
        assert!(field(what) > least, "{what} is too little: {done}");
    }
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_browser_has_one_pointer_and_none_in_first_person() {
    let dir = folder("browser", "pointer");
    let web = client_web(&dir);
    let place = dir.join("pointer.rbxlx");
    std::fs::write(&place, remotes::scripted("", "")).unwrap();
    let running = run(&dir, &web, Some(&place), &[]);
    let done = drive("pointer", &running.url, &dir.join("page"), &[]);
    stop(running, 1);
    assert!(done.contains(r#""ok":true"#), "the page failed: {done}");
    let field = |name: &str| number(&done, name).unwrap_or_else(|| panic!("no {name} in {done}"));
    // What the page wears and what the picture holds are the same, pixel for pixel, on a
    // display of this scale.
    assert_eq!(field("scale"), 1.25);
    assert!(field("arrowHas") > 100.0, "{done}");
    assert!(field("arrowThere") >= field("arrowHas") * 0.98, "{done}");
    assert!(field("arrowInFirstPerson") < 0.5, "{done}");
    assert!(field("turned") > 5.0, "{done}");
    assert!(field("turnedWhileFree") < 0.5, "{done}");
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_browser_has_the_core_menu_unless_its_developer_hid_it() {
    let dir = folder("browser", "menu-game");
    let client = include_str!("browser/menu.luau");
    let server = r#"local out = Instance.new("RemoteEvent")
out.Name = "Out"
out.Parent = game:GetService("ReplicatedStorage")
out.OnServerEvent:Connect(function(player) player:Kick("Enough") end)"#;
    std::fs::write(dir.join("menu.rbxlx"), remotes::scripted(client, server)).unwrap();
    let project = dir.join("placewright.toml");
    std::fs::write(
        &project,
        "[game]\nname = \"Menu\"\n\n[[places]]\nid = 1\nfile = \"menu.rbxlx\"\nstart = true\n",
    )
    .unwrap();
    // One game with three sets of options, which only a pack's index holds.
    let mut built = bake(&placewright_packager::read(&project).unwrap());
    for which in ["shown", "hidden", "bare"] {
        let dir = folder("browser", &format!("menu-{which}"));
        built.game.index.options = GameOptions {
            hide_core_menu: which == "hidden",
            fullscreen: which == "shown",
            chat: which != "bare",
            player_list: which != "bare",
        };
        built.client = built.game.subset(Side::Client);
        built.server = built.game.subset(Side::Server);
        let running = run_packaged(&dir, &built);
        let done = drive("menu", &running.url, &dir.join("page"), &[which]);
        stop(running, 1);
        assert!(done.contains(r#""ok":true"#), "the page failed: {done}");
    }
}

#[test]
#[ignore = "opens headless Chrome: run scripts/outputs-check.py --web"]
fn a_packaged_server_lets_its_own_browser_in_and_refuses_another_builds() {
    let Some(outputs) = std::env::var_os("PLACEWRIGHT_OUTPUTS").map(PathBuf::from) else {
        println!(
            "SKIPPED: PLACEWRIGHT_OUTPUTS names no outputs: run scripts/outputs-check.py --web"
        );
        return;
    };
    let dir = folder("browser", "packaged");
    let server = dir.join("server");
    copy_folder(&outputs.join("first").join("server"), &server);
    std::fs::write(
        server.join("web").join("client-check.html"),
        include_str!("browser/client-check.html"),
    )
    .unwrap();
    let other = dir.join("other-web");
    copy_folder(&outputs.join("second").join("server").join("web"), &other);
    std::fs::write(
        other.join("fault-check.html"),
        include_str!("browser/fault-check.html"),
    )
    .unwrap();
    let origin = serve_files(&other);

    // The server output's own executable, its settings from its server.toml; plain
    // HTTP on this machine, which a browser counts as a secure origin.
    let program = server.join(if cfg!(windows) {
        "placewright-server.exe"
    } else {
        "placewright-server-linux"
    });
    let running = Running::start(
        Command::new(program)
            .args([
                "run",
                "--plain-http",
                "--listen",
                "127.0.0.1:0",
                "--allow-origin",
            ])
            .arg(&origin)
            .arg("--save")
            .arg(dir.join("save"))
            .current_dir(&server),
    );

    let page = format!("{}/client-check.html", running.url);
    let Said { checks, done, .. } = open(&dir.join("own"), &page, true);
    let done = done.expect("the page did not finish");
    assert!(
        done.contains(r#""ok":true"#),
        "the client failed: {checks:#?}"
    );

    let page = format!("{origin}/fault-check.html?join={}", running.url);
    let Said { checks, done, .. } = open(&dir.join("other"), &page, true);
    let done = done.unwrap_or_else(|| panic!("the page did not finish: {checks:#?}"));
    assert!(done.contains("different version"), "{done}");
    eprintln!("the second build's page showed: {done}");

    let log = stop(running, 1);
    assert_joined_and_left(&log, &[1]);
    assert!(
        log.iter()
            .filter(|line| line.contains("given a ticket"))
            .count()
            == 1,
        "{log:#?}"
    );
}
