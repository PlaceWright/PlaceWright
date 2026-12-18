//! The browser check: a coordinator started with `run` serves a test page, and headless
//! Chrome runs it. The page, in plain JavaScript (`tests/browser/check.js`), logs two
//! guests in, joins the game server over WebTransport with their tickets, has one's
//! movement reach the other as datagrams, and sees a join with no ticket and a wrong
//! certificate hash refused. The server's log must show both users joining and
//! leaving.
//!
//! It needs Chrome, so it is ignored by default: `bash scripts/browser-check.sh` runs
//! it. `PLACEWRIGHT_CHROME` names the browser if it is not where it usually is.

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

/// Stops a process when the test ends, however it ends.
struct Stopped(Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "opens headless Chrome: run scripts/browser-check.sh"]
fn a_browser_joins_with_a_ticket_and_plays_over_webtransport() {
    let chrome = chrome();
    let dir = folder("join");
    let place = dir.join("place.rbxlx");
    std::fs::write(&place, PLACE).unwrap();
    let web = dir.join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), include_str!("browser/index.html")).unwrap();
    std::fs::write(web.join("check.js"), include_str!("browser/check.js")).unwrap();

    // Plain HTTP on this machine: a browser counts http://127.0.0.1 as a secure origin.
    let mut server = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .arg("run")
        .arg(&place)
        .args(["--plain-http", "--listen", "127.0.0.1:0", "--web-root"])
        .arg(&web)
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
    let (server_log, _) = collect(server.stderr.take().unwrap());
    let mut input = server.stdin.take().unwrap();
    let server = Stopped(server);

    let page = format!("{url}/?build={}", placewright_roles::BUILD_ID);
    let mut browser = Command::new(&chrome)
        .args([
            "--headless",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--enable-logging=stderr",
            "--v=0",
        ])
        .arg(format!("--user-data-dir={}", dir.join("chrome").display()))
        .arg(&page)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (_, chrome_lines) = collect(browser.stderr.take().unwrap());
    let browser = Stopped(browser);

    let mut checks = Vec::new();
    let mut done = None;
    let started = Instant::now();
    while done.is_none() && started.elapsed() < PAGE_TIMEOUT {
        let Ok(line) = chrome_lines.recv_timeout(Duration::from_millis(200)) else {
            continue;
        };
        let Some(said) = console(&line) else { continue };
        eprintln!("page: {said}");
        match said.strip_prefix("CHECK-DONE ") {
            Some(result) => done = Some(result.to_owned()),
            None => checks.push(said),
        }
    }
    drop(browser);

    // The server hears both leave.
    let left = |log: &[String]| {
        log.iter()
            .filter(|line| line.contains("left game server"))
            .count()
    };
    let waited = Instant::now();
    while left(&server_log.lock().unwrap()) < 2 && waited.elapsed() < Duration::from_secs(15) {
        std::thread::sleep(Duration::from_millis(50));
    }
    writeln!(input, "stop").unwrap();
    let mut server = server;
    let status = server.0.wait().unwrap();
    let log = server_log.lock().unwrap().clone();
    for line in &log {
        eprintln!("server: {line}");
    }

    let done = done.expect("the page did not finish");
    assert!(
        done.contains(r#""ok":true"#),
        "the page failed: {checks:#?}"
    );
    assert!(status.success(), "the coordinator did not stop cleanly");
    let has = |text: &str| log.iter().any(|line| line.contains(text));
    for user in [1, 2] {
        assert!(
            has(&format!("user {user} given a ticket to game server 1")),
            "{log:#?}"
        );
        assert!(has(&format!("user {user} left game server 1")), "{log:#?}");
    }
    assert!(
        has("a message was dropped"),
        "the full-sized datagram arrived: {log:#?}"
    );
}

/// What the page wrote to its console, from a line of Chrome's log such as
/// `[...:INFO:CONSOLE:12] "CHECK ...", source: http://... (12)`.
fn console(line: &str) -> Option<String> {
    if !line.contains(":CONSOLE") {
        return None;
    }
    let start = line.find("] \"")? + 3;
    let end = line.rfind("\", source:")?;
    let said = line.get(start..end)?;
    said.starts_with("CHECK").then(|| said.to_owned())
}
