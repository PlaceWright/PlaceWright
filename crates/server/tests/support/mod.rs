//! What the server executable's tests share: a place, a folder for each test, and the
//! executable's process with what it says.
#![allow(dead_code)]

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
pub const PATIENCE: Duration = Duration::from_secs(60);

/// An empty folder of one test's own, under the target folder. `tests` is the file of
/// tests it is in.
pub fn folder(tests: &str, name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(tests)
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A place with nothing in it.
pub const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
</roblox>
"#;

/// Writes [`PLACE`] in the folder and returns its path.
pub fn place(dir: &Path) -> String {
    let path = dir.join("place.rbxlx");
    std::fs::write(&path, PLACE).unwrap();
    path.to_str().unwrap().to_owned()
}

/// Keeps each line a process writes, as it comes.
pub fn keep_lines(output: impl std::io::Read + Send + 'static) -> Arc<Mutex<Vec<String>>> {
    let said = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&said);
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            kept.lock().unwrap().push(line);
        }
    });
    said
}

/// A `placewright-server` process, with what it writes to standard error kept as it
/// comes.
pub struct Process {
    child: Child,
    input: Option<ChildStdin>,
    said: Arc<Mutex<Vec<String>>>,
    /// Its first line of standard output, if it was waited for.
    first_line: String,
}

impl Process {
    pub fn start(args: &[&str], save: &Path, wait_for_line: bool) -> Process {
        let mut child = Command::new(env!("CARGO_BIN_EXE_placewright-server"))
            .args(args)
            .arg("--save")
            .arg(save)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = keep_lines(child.stderr.take().unwrap());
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

    pub fn said(&self) -> String {
        self.said.lock().unwrap().join("\n")
    }

    /// Waits for a line of standard error holding `text`, and returns it.
    pub fn wait_for(&self, text: &str) -> String {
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
    pub fn exit(&mut self) -> std::process::ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(started.elapsed() < PATIENCE, "it ran on: {}", self.said());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn stop(mut self) {
        let mut input = self.input.take().unwrap();
        writeln!(input, "stop").unwrap();
        drop(input);
        let status = self.exit();
        assert!(status.success(), "{}", self.said());
    }

    /// Kills it, as a machine that is switched off would end it.
    pub fn kill(&mut self) {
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

/// A coordinator's process, its save folder and how to reach it.
pub struct Coordinator {
    pub process: Process,
    pub save: PathBuf,
    pub url: CoordinatorUrl,
    /// The game key's public half, if it serves with one.
    pub key: Option<GamePublicKey>,
}

impl Coordinator {
    /// Starts the executable with `args`, which make it a coordinator, and waits until
    /// it says where it is.
    pub fn start(args: &[&str], save: PathBuf) -> Coordinator {
        let process = Process::start(args, &save, true);
        let url = process
            .first_line
            .trim()
            .strip_prefix("coordinator ")
            .unwrap_or_else(|| {
                panic!("no address in {:?}: {}", process.first_line, process.said())
            });
        let url = CoordinatorUrl::parse(url).unwrap();
        let key = std::fs::read_to_string(save.join(placewright_http::PUBLIC_FILE))
            .ok()
            .and_then(|text| GamePublicKey::from_hex(&text));
        Coordinator {
            process,
            save,
            url,
            key,
        }
    }

    fn client(&self) -> HttpsClient {
        HttpsClient::new(self.url.clone(), self.key.clone()).unwrap()
    }

    /// Logs in as guest `seed` and joins game 0, place 0.
    pub fn join(&self, seed: u8) -> Result<JoinAnswer, String> {
        let key = GuestKey::from_seed(&[seed; 32]);
        self.client()
            .join(&key, GameId(0), PlaceId(0))
            .map(|(answer, _)| answer)
    }

    /// How many game servers the coordinator knows, by its health check, which shows it
    /// still works.
    pub fn servers(&self) -> usize {
        let (status, body) = self.client().request("GET", "/v1/health", None).unwrap();
        assert_eq!(status, 200);
        let health: placewright_http::api::Health = serde_json::from_slice(&body).unwrap();
        health.servers.len()
    }
}
