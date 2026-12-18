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
//! The server's log must show each user given a ticket, joining and leaving. They need
//! Chrome, so they are ignored by default: `bash scripts/browser-check.sh` runs them.
//! `PLACEWRIGHT_CHROME` names the browser if it is not where it usually is.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
</roblox>
"#;

/// How long the page has to finish.
const PAGE_TIMEOUT: Duration = Duration::from_secs(60);

fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("browser")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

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

/// A coordinator serving `web`, started with `run` in `dir`: its address, its log and
/// its standard input.
struct Running {
    url: String,
    log: Arc<Mutex<Vec<String>>>,
    input: std::process::ChildStdin,
    process: Stopped,
}

fn run(dir: &Path, web: &Path, place: Option<&Path>) -> Running {
    let place = match place {
        Some(place) => place.to_owned(),
        None => {
            let place = dir.join("place.rbxlx");
            std::fs::write(&place, PLACE).unwrap();
            place
        }
    };
    // Plain HTTP on this machine: a browser counts http://127.0.0.1 as a secure origin.
    let mut server = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .arg("run")
        .arg(&place)
        .args(["--plain-http", "--listen", "127.0.0.1:0", "--web-root"])
        .arg(web)
        .arg("--save")
        .arg(dir.join("save"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(server.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = line.trim().strip_prefix("coordinator ").unwrap().to_owned();
    let (log, _) = collect(server.stderr.take().unwrap());
    let input = server.stdin.take().unwrap();
    Running {
        url,
        log,
        input,
        process: Stopped(server),
    }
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
fn stop(mut running: Running, users: usize) -> Vec<String> {
    let left = |log: &[String]| {
        log.iter()
            .filter(|line| line.contains("left game server"))
            .count()
    };
    let waited = Instant::now();
    while left(&running.log.lock().unwrap()) < users && waited.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
    }
    writeln!(running.input, "stop").unwrap();
    let status = running.process.0.wait().unwrap();
    let log = running.log.lock().unwrap().clone();
    for line in &log {
        eprintln!("server: {line}");
    }
    assert!(status.success(), "the coordinator did not stop cleanly");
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
    let dir = folder("join");
    let web = dir.join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), include_str!("browser/index.html")).unwrap();
    std::fs::write(web.join("check.js"), include_str!("browser/check.js")).unwrap();
    let running = run(&dir, &web, None);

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
    let dir = folder("client");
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
    let running = run(&dir, &web, baseplate.as_deref());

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
