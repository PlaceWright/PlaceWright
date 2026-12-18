//! The `run` command's own checks; clients that join one are in the player's tests.

use std::io::{BufRead, BufReader, Write};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use placewright_http::{CoordinatorUrl, GamePublicKey, HttpsClient};
use placewright_login::GuestKey;
use placewright_roles::{GameId, JoinAnswer, PlaceId};

fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("run")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
</roblox>
"#;

fn place(dir: &Path) -> String {
    let path = dir.join("place.rbxlx");
    std::fs::write(&path, PLACE).unwrap();
    path.to_str().unwrap().to_owned()
}

#[test]
fn plain_http_on_an_address_other_than_this_machines_is_refused() {
    let dir = folder("plain");
    let place = place(&dir);
    let save = dir.join("save");
    let output = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .args([
            "run",
            &place,
            "--plain-http",
            "--listen",
            "0.0.0.0:0",
            "--save",
        ])
        .arg(&save)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let err = String::from_utf8(output.stderr).unwrap();
    assert!(
        err.contains("plain HTTP is served only on this machine"),
        "{err}"
    );
    assert!(err.contains("--allow-plain-http-on-network"), "{err}");
    assert!(output.stdout.is_empty(), "it never listened");
}

/// A certificate and its key given as files are served in place of the game key's,
/// and a client that trusts that certificate's key is answered.
#[test]
fn a_certificate_from_files_is_served() {
    let dir = folder("certificate");
    let place = place(&dir);
    let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).unwrap();
    let certificate = rcgen::CertificateParams::new(vec!["localhost".to_owned()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    std::fs::write(dir.join("cert.pem"), certificate.pem()).unwrap();
    std::fs::write(dir.join("key.pem"), key.serialize_pem()).unwrap();
    let trusted = GamePublicKey(rcgen::PublicKeyData::subject_public_key_info(&key));

    let mut child = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .args(["run", &place, "--certificate"])
        .arg(dir.join("cert.pem"))
        .arg("--private-key")
        .arg(dir.join("key.pem"))
        .arg("--save")
        .arg(dir.join("save"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = CoordinatorUrl::parse(line.trim().strip_prefix("coordinator ").unwrap()).unwrap();
    let answered = HttpsClient::new(url.clone(), Some(trusted))
        .unwrap()
        .request("GET", "/v1/health", None);
    // The game key was not made: the certificate stands in for it.
    assert!(!dir.join("save").join("game-key.pem").exists());
    let other = GamePublicKey(vec![1, 2, 3]);
    let refused = HttpsClient::new(url, Some(other))
        .unwrap()
        .request("GET", "/v1/health", None);
    writeln!(child.stdin.take().unwrap(), "stop").unwrap();
    assert!(child.wait().unwrap().success());
    let (status, body) = answered.unwrap();
    assert_eq!((status, body.as_slice()), (200, &br#"{"servers":[]}"#[..]));
    assert!(refused.is_err());
}

/// A `run` process, with what it writes to standard error kept as it comes.
struct Run {
    child: std::process::Child,
    input: Option<std::process::ChildStdin>,
    url: CoordinatorUrl,
    key: Option<GamePublicKey>,
    said: Arc<Mutex<Vec<String>>>,
}

/// The longest any wait here takes: a server process loads its place first.
const PATIENCE: Duration = Duration::from_secs(60);

impl Run {
    fn start(dir: &Path, extra: &[&str]) -> Run {
        let place = place(dir);
        let save = dir.join("save");
        let mut child = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
            .args(["run", &place, "--save"])
            .arg(&save)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = Arc::new(Mutex::new(Vec::new()));
        let errors = child.stderr.take().unwrap();
        let kept = Arc::clone(&said);
        std::thread::spawn(move || {
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                kept.lock().unwrap().push(line);
            }
        });
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let url = line
            .trim()
            .strip_prefix("coordinator ")
            .unwrap_or_else(|| panic!("no address in {line:?}: {:?}", said.lock().unwrap()));
        let url = CoordinatorUrl::parse(url).unwrap();
        let key = std::fs::read_to_string(save.join(placewright_http::PUBLIC_FILE))
            .ok()
            .and_then(|text| GamePublicKey::from_hex(&text));
        let input = child.stdin.take();
        Run {
            child,
            input,
            url,
            key,
            said,
        }
    }

    fn said(&self) -> String {
        self.said.lock().unwrap().join("\n")
    }

    /// Waits for a line of standard error holding `text`, and returns it.
    fn wait_for(&self, text: &str) -> String {
        let started = Instant::now();
        loop {
            let found = self
                .said
                .lock()
                .unwrap()
                .iter()
                .find(|line| line.contains(text))
                .cloned();
            if let Some(line) = found {
                return line;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "no `{text}` in {}",
                self.said()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Logs in as guest `seed` and joins game 0, place 0.
    fn join(&self, seed: u8) -> Result<JoinAnswer, String> {
        let client = HttpsClient::new(self.url.clone(), self.key.clone()).unwrap();
        let key = GuestKey::from_seed(&[seed; 32]);
        client
            .join(&key, GameId(0), PlaceId(0))
            .map(|(answer, _)| answer)
    }

    /// The coordinator's answer to its health check, which shows it still works.
    fn servers(&self) -> usize {
        let client = HttpsClient::new(self.url.clone(), self.key.clone()).unwrap();
        let (status, body) = client.request("GET", "/v1/health", None).unwrap();
        assert_eq!(status, 200);
        let health: placewright_http::api::Health = serde_json::from_slice(&body).unwrap();
        health.servers.len()
    }

    /// Kills the process of a game server, as a crash would end it, and waits until
    /// the coordinator has seen it go.
    fn kill_server(&self, server: u64) {
        let line = self.wait_for(&format!("started game server {server} (process "));
        let process = line
            .split("(process ")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .unwrap_or_else(|| panic!("no process id in {line:?}"));
        let killed = if cfg!(windows) {
            Command::new("taskkill")
                .args(["/F", "/PID", process])
                .output()
        } else {
            Command::new("kill").args(["-9", process]).output()
        };
        assert!(killed.unwrap().status.success());
        self.wait_for(&format!("game server {server} failed"));
    }

    fn stop(mut self) {
        let mut input = self.input.take().unwrap();
        writeln!(input, "stop").unwrap();
        drop(input);
        let status = self.child.wait().unwrap();
        assert!(status.success(), "{}", self.said());
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        if let Some(mut input) = self.input.take() {
            let _ = writeln!(input, "stop");
        }
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(20) {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `count` UDP ports in a row on 127.0.0.1 that the system says are free now, each
/// held by a socket until the test lets it go. They are drawn at random from below
/// the ports the system hands out itself (from 32768 on Linux, 49152 on Windows), so
/// that neither another test's port nor one the system chooses lands in them.
fn free_ports(count: u16) -> (u16, Vec<UdpSocket>) {
    use std::hash::{BuildHasher, Hasher};
    for _ in 0..500 {
        let random = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        let first = 20_000 + (random % 12_000) as u16;
        let held: Result<Vec<_>, _> = (0..count)
            .map(|offset| UdpSocket::bind(("127.0.0.1", first + offset)))
            .collect();
        if let Ok(held) = held {
            return (first, held);
        }
    }
    panic!("no {count} free UDP ports in a row");
}

/// The port of a `quic://` address.
fn port_of(answer: &JoinAnswer) -> u16 {
    let address = &answer.address.0;
    let authority = address
        .strip_prefix("quic://")
        .and_then(|rest| rest.split('/').next())
        .unwrap_or_else(|| panic!("not a QUIC address: {address}"));
    authority.rsplit(':').next().unwrap().parse().unwrap()
}

#[test]
fn game_servers_take_the_lowest_free_ports_of_the_range_and_a_full_range_refuses_the_join() {
    let dir = folder("ports-full");
    let (first, held) = free_ports(2);
    drop(held);
    let range = format!("{first}-{}", first + 1);
    let run = Run::start(&dir, &["--server-ports", &range, "--max-players", "1"]);
    run.wait_for(&format!("game servers listen on UDP ports {range}"));

    let ada = run.join(1).unwrap();
    let bob = run.join(2).unwrap();
    assert_eq!((port_of(&ada), port_of(&bob)), (first, first + 1));

    // Every port is in use: the join is refused in words a player can be shown, and
    // the coordinator works on.
    let why = run.join(3).unwrap_err();
    assert!(why.contains("the game is full for now"), "{why}");
    assert_eq!(run.servers(), 2);
    assert!(run.said().contains("every port of"), "{}", run.said());

    // A server that exits gives its port back, and it is bound again at once.
    run.kill_server(ada.server.0);
    let cid = run.join(3).unwrap();
    assert_eq!(port_of(&cid), first);
    assert_eq!(run.servers(), 2);
    run.stop();
}

#[test]
fn a_port_of_the_range_held_by_another_program_is_skipped() {
    let dir = folder("ports-taken");
    let (first, mut held) = free_ports(2);
    // This test holds the first port, as another program would; the second is let go.
    held.truncate(1);
    let range = format!("{first}-{}", first + 1);
    let run = Run::start(&dir, &["--server-ports", &range, "--max-players", "1"]);

    let ada = run.join(1).unwrap();
    assert_eq!(port_of(&ada), first + 1);
    let skipped = run.wait_for(&format!("port {first} is held by another program"));
    assert!(skipped.contains("skipped"), "{skipped}");
    // The only other port is still held: the game is full.
    let why = run.join(2).unwrap_err();
    assert!(why.contains("the game is full for now"), "{why}");

    // Once the other program lets it go, the port set aside is tried again.
    drop(held);
    let bob = run.join(2).unwrap();
    assert_eq!(port_of(&bob), first);
    run.stop();
}

#[test]
fn a_range_that_is_malformed_empty_reversed_or_holds_port_0_is_refused_at_startup() {
    let dir = folder("ports-wrong");
    let place = place(&dir);
    for (range, words) in [
        ("50010-50000", "is empty: its first port is above its last"),
        ("0-10", "cannot hold port 0"),
        ("ports", "needs a port or a range of ports"),
        ("", "needs a port or a range of ports"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
            .args(["run", &place, "--server-ports", range, "--save"])
            .arg(dir.join("save"))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{range:?}");
        let err = String::from_utf8(output.stderr).unwrap();
        assert!(err.contains(words), "{range:?}: {err}");
        assert!(output.stdout.is_empty(), "it never listened");
    }
}

/// A launched server told to listen on a port another program holds says so to its
/// launcher, which then tries another port.
#[test]
fn a_launched_server_whose_port_is_taken_says_so() {
    let dir = folder("taken");
    let place = place(&dir);
    let (port, _held) = free_ports(1);
    let address = format!("127.0.0.1:{port}");
    let output = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .args([
            "place",
            &place,
            "--launched",
            "--listen",
            &address,
            "--save",
        ])
        .arg(dir.join("save"))
        .stdin(Stdio::piped())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let out = String::from_utf8(output.stdout).unwrap();
    assert_eq!(out.trim(), format!("taken {address}"));
}
