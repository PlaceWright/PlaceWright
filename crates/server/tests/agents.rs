//! The `coordinator` and `agent` commands: a coordinator alone, and agents that join
//! it and host its game servers. Every process runs on this machine over loopback.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use placewright_http::{CoordinatorUrl, GamePublicKey, HttpsClient};
use placewright_login::GuestKey;
use placewright_roles::{GameId, JoinAnswer, PlaceId};

/// The longest any wait here takes: a server process loads its place first, and an
/// agent that stops answering is dropped after 10 seconds.
const PATIENCE: Duration = Duration::from_secs(60);

fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("agents")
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

/// A `placewright-server` process, with what it writes to standard error kept as it
/// comes.
struct Process {
    child: Child,
    input: Option<ChildStdin>,
    said: Arc<Mutex<Vec<String>>>,
    /// Its first line of standard output, if it was waited for.
    first_line: String,
}

impl Process {
    fn start(args: &[&str], save: &Path, wait_for_line: bool) -> Process {
        let mut child = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
            .args(args)
            .arg("--save")
            .arg(save)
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
        let mut first_line = String::new();
        let output = child.stdout.take().unwrap();
        if wait_for_line {
            BufReader::new(output).read_line(&mut first_line).unwrap();
        }
        let input = child.stdin.take();
        Process {
            child,
            input,
            said,
            first_line,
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

    /// Waits for it to exit by itself.
    fn exit(&mut self) -> std::process::ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(started.elapsed() < PATIENCE, "it ran on: {}", self.said());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn stop(mut self) {
        let mut input = self.input.take().unwrap();
        writeln!(input, "stop").unwrap();
        drop(input);
        let status = self.exit();
        assert!(status.success(), "{}", self.said());
    }

    /// Kills it, as a machine that is switched off would end it.
    fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

impl Drop for Process {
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

/// A coordinator alone, its save folder and how to reach it.
struct Coordinator {
    process: Process,
    save: PathBuf,
    url: CoordinatorUrl,
    key: GamePublicKey,
}

impl Coordinator {
    fn start(dir: &Path, extra: &[&str]) -> Coordinator {
        let save = dir.join("coordinator");
        let mut args = vec!["coordinator"];
        args.extend(extra);
        let process = Process::start(&args, &save, true);
        let url = process
            .first_line
            .trim()
            .strip_prefix("coordinator ")
            .unwrap_or_else(|| panic!("no address in {:?}: {}", process.first_line, process.said()))
            .to_owned();
        let url = CoordinatorUrl::parse(&url).unwrap();
        let text = std::fs::read_to_string(save.join(placewright_http::PUBLIC_FILE)).unwrap();
        let key = GamePublicKey::from_hex(&text).unwrap();
        Coordinator {
            process,
            save,
            url,
            key,
        }
    }

    /// Starts an agent of this coordinator with the secret in `secret`.
    fn agent(&self, dir: &Path, name: &str, secret: &Path, extra: &[&str]) -> Process {
        let place = place(dir);
        let url = self.url.to_string();
        let key = self.save.join(placewright_http::PUBLIC_FILE);
        let secret = secret.to_str().unwrap();
        let mut args = vec![
            "agent",
            &place,
            "--coordinator",
            &url,
            "--game-key",
            key.to_str().unwrap(),
            "--agent-secret",
            secret,
        ];
        args.extend(extra);
        Process::start(&args, &dir.join(name), false)
    }

    fn secret(&self) -> PathBuf {
        self.save.join("agent-secret")
    }

    fn client(&self) -> HttpsClient {
        HttpsClient::new(self.url.clone(), Some(self.key.clone())).unwrap()
    }

    /// Logs in as guest `seed` and joins game 0, place 0.
    fn join(&self, seed: u8) -> Result<JoinAnswer, String> {
        let key = GuestKey::from_seed(&[seed; 32]);
        self.client()
            .join(&key, GameId(0), PlaceId(0))
            .map(|(answer, _)| answer)
    }

    /// How many game servers the coordinator knows.
    fn servers(&self) -> usize {
        let (status, body) = self.client().request("GET", "/v1/health", None).unwrap();
        assert_eq!(status, 200);
        let health: placewright_http::api::Health = serde_json::from_slice(&body).unwrap();
        health.servers.len()
    }
}

#[test]
fn a_coordinator_alone_takes_logins_and_says_no_machine_can_host_yet() {
    let dir = folder("alone");
    let coordinator = Coordinator::start(&dir, &[]);
    coordinator
        .process
        .wait_for("the agents' secret is made in");
    assert!(
        !coordinator.process.said().contains(
            std::fs::read_to_string(coordinator.secret())
                .unwrap()
                .trim()
        ),
        "the secret is never logged"
    );
    let why = coordinator.join(1).unwrap_err();
    assert!(why.contains("no machine can host"), "{why}");
    // The guest logged in before the join was refused: the user is named.
    coordinator
        .process
        .wait_for("cannot join: no machine can host");
    assert_eq!(coordinator.servers(), 0);
    coordinator.process.stop();
}

#[test]
fn an_agent_with_the_wrong_secret_is_refused() {
    let dir = folder("wrong-secret");
    let coordinator = Coordinator::start(&dir, &[]);
    let wrong = dir.join("wrong-secret");
    std::fs::write(&wrong, format!("{}\n", "ab".repeat(32))).unwrap();
    let mut agent = coordinator.agent(&dir, "agent", &wrong, &[]);
    let status = agent.exit();
    assert_eq!(status.code(), Some(1), "{}", agent.said());
    assert!(
        agent
            .said()
            .contains("the coordinator refused this agent: it does not hold"),
        "{}",
        agent.said()
    );
    coordinator
        .process
        .wait_for("an agent was refused: it does not hold the agents' secret");
    assert!(coordinator
        .join(1)
        .unwrap_err()
        .contains("no machine can host"));
    coordinator.process.stop();
}

/// The number of the agent a coordinator line names, from `agent <n> joined`.
fn joined(coordinator: &Coordinator, number: u32) {
    coordinator
        .process
        .wait_for(&format!("agent {number} joined"));
}

#[test]
fn players_are_placed_on_servers_of_both_agents_and_a_dead_agents_are_dropped() {
    let dir = folder("placement");
    let coordinator = Coordinator::start(&dir, &["--max-players", "1"]);
    let secret = coordinator.secret();
    let first = coordinator.agent(&dir, "first", &secret, &["--max-servers", "2"]);
    joined(&coordinator, 1);
    first.wait_for("joined the coordinator as agent 1");
    let mut second = coordinator.agent(&dir, "second", &secret, &["--max-servers", "2"]);
    joined(&coordinator, 2);
    second.wait_for("joined the coordinator as agent 2");

    // A join starts a server on an agent's machine.
    let ada = coordinator.join(1).unwrap();
    first.wait_for(&format!("started game server {} (process", ada.server));
    assert!(
        ada.address.0.starts_with("quic://127.0.0.1:"),
        "{}",
        ada.address
    );
    // The same player is given the same server again.
    assert_eq!(coordinator.join(1).unwrap().server, ada.server);
    // One player to a server: the next goes to a second server, on the agent running
    // the fewest.
    let bob = coordinator.join(2).unwrap();
    assert_ne!(bob.server, ada.server);
    second.wait_for(&format!("started game server {} (process", bob.server));
    // Then the first agent again, as both run one.
    let cid = coordinator.join(3).unwrap();
    first.wait_for(&format!("started game server {} (process", cid.server));
    assert_eq!(coordinator.servers(), 3);

    // The second agent is killed: the coordinator stops hearing from it and drops
    // its server; its server, whose input has ended, stops by itself.
    second.kill();
    coordinator
        .process
        .wait_for("agent 2 has not been heard from in 10 seconds");
    assert_eq!(coordinator.servers(), 2);
    // A new player goes to the agent that is left, which has room for one more.
    // Both its servers are full, so it says the game is full for now.
    let why = coordinator.join(4).unwrap_err();
    assert!(why.contains("the game is full for now"), "{why}");

    // An agent that is stopped stops its servers and tells the coordinator.
    first.stop();
    let started = Instant::now();
    while coordinator.servers() != 0 {
        assert!(
            started.elapsed() < PATIENCE,
            "{}",
            coordinator.process.said()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    coordinator.process.stop();
}
