//! A folder of a test's own, and a program run beside the test. A test passes its own
//! `CARGO_TARGET_TMPDIR` and `CARGO_BIN_EXE_…` in: cargo gives them to it alone.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use placewright_pack::image::{decode_png, Rgba};

/// The longest any wait for a process takes: a server loads its place first, and an
/// agent that stops answering is dropped after 10 seconds.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// An empty folder of one test's own, `name` in the tests' `group` under `target`.
pub fn folder(target: impl AsRef<Path>, group: &str, name: &str) -> PathBuf {
    let path = target.as_ref().join(group).join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The variable that has the tests draw in software, as a machine with no graphics card
/// does, when it is set.
pub const SOFTWARE_VARIABLE: &str = "PLACEWRIGHT_SOFTWARE_GRAPHICS";

/// The variable that makes a test fail, and not be skipped, for want of a window or a
/// graphics adapter when it is set, as it is in CI.
pub const REQUIRE_VARIABLE: &str = "PLACEWRIGHT_REQUIRE_GRAPHICS";

/// What a test gives the player it starts, for [`SOFTWARE_VARIABLE`]'s value.
pub fn gpu(software: Option<OsString>) -> &'static [&'static str] {
    match software {
        Some(_) => &["--gpu", "software"],
        None => &[],
    }
}

/// Notes that a test, or a part of one, cannot run for want of a window or a graphics
/// adapter: a failure if [`REQUIRE_VARIABLE`], whose value is `required`, is set.
#[track_caller]
pub fn no_graphics(required: Option<OsString>, why: &str) {
    assert!(
        required.is_none(),
        "no window or graphics adapter here: {why}"
    );
    println!("SKIPPED: no window or graphics adapter here: {why}");
}

/// Whether a player says that it can have no window or graphics adapter.
pub fn says_no_graphics(said: &str) -> bool {
    let words = [
        "no graphics adapter",
        "cannot open a window",
        "cannot start",
        "cannot draw to the window",
    ];
    words.iter().any(|words| said.contains(words))
}

/// Runs a player to its end, with the graphics [`SOFTWARE_VARIABLE`] asks for. `None`,
/// [noted](no_graphics), where it can have no window or graphics adapter. `variable` reads
/// one of the environment's: a test passes `std::env::var_os`.
#[track_caller]
pub fn drawn(
    player: &mut Command,
    variable: impl Fn(&'static str) -> Option<OsString>,
) -> Option<Output> {
    let output = player
        .args(gpu(variable(SOFTWARE_VARIABLE)))
        .output()
        .unwrap_or_else(|error| panic!("cannot start {player:?}: {error}"));
    let said = String::from_utf8_lossy(&output.stderr);
    if says_no_graphics(&said) {
        no_graphics(variable(REQUIRE_VARIABLE), &said);
        return None;
    }
    Some(output)
}

/// A picture a player wrote.
///
/// # Panics
/// If there is none there.
pub fn picture(path: &Path) -> Rgba {
    let png = std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    decode_png(&png).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The colour of a picture's pixel, from its top left.
pub fn pixel(picture: &Rgba, x: u32, y: u32) -> [u8; 3] {
    let at = ((y * picture.width + x) * 4) as usize;
    [0, 1, 2].map(|channel| picture.rgba[at + channel])
}

/// How many of the pixels of two pictures are plainly not the same.
pub fn apart(a: &Rgba, b: &Rgba) -> usize {
    assert_eq!([a.width, a.height], [b.width, b.height]);
    let differs = |x, y| {
        let (a, b) = (pixel(a, x, y), pixel(b, x, y));
        a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 24)
    };
    let row = |y| (0..a.width).filter(|x| differs(*x, y)).count();
    (0..a.height).map(row).sum()
}

/// The folder this build's programs are in, `target/<profile>`, for a test inside a
/// crate, which cargo gives neither its own folder nor the other crates' programs.
pub fn build_folder() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    // target/<profile>/deps/<this test>
    test.parent().unwrap().parent().unwrap().to_owned()
}

/// A small real executable of Windows' own, which says this machine's name: what stands
/// in for a runtime where a test needs a program that starts and has resources.
/// `windows` is the value of the environment's `SystemRoot`.
pub fn small_program(windows: Option<OsString>) -> PathBuf {
    PathBuf::from(windows.expect("this is run on Windows"))
        .join("System32")
        .join("hostname.exe")
}

/// Puts a program in a test's folder, to be run or read there and not written to: another
/// name for the same file where there can be one, since programs are large.
pub fn place_program(from: impl AsRef<Path>, to: impl AsRef<Path>) {
    let (from, to) = (from.as_ref(), to.as_ref());
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to).unwrap();
    }
}

/// Keeps each line a process writes, as it comes.
pub fn keep_lines(output: impl Read + Send + 'static) -> Arc<Mutex<Vec<String>>> {
    let said = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&said);
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            kept.lock().unwrap().push(line);
        }
    });
    said
}

/// A running program that stops when its input says `stop`, as the server executable
/// does, with what it writes to standard error kept as it comes. One a test did not
/// stop is stopped when the test ends, and killed if it will not.
pub struct Process {
    child: Child,
    input: Option<ChildStdin>,
    said: Arc<Mutex<Vec<String>>>,
    output: BufReader<std::process::ChildStdout>,
}

impl Process {
    pub fn start(command: &mut Command) -> Process {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("cannot start {command:?}: {error}"));
        Process {
            input: child.stdin.take(),
            said: keep_lines(child.stderr.take().unwrap()),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }

    /// Waits for the next line of its standard output.
    pub fn read_line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        line
    }

    /// The rest of its standard output, once it has ended.
    pub fn read_rest(&mut self) -> String {
        let mut rest = String::new();
        self.output.read_to_string(&mut rest).unwrap();
        rest
    }

    /// Waits for a coordinator's first line, and gives the address it says.
    pub fn coordinator_address(&mut self) -> String {
        let line = self.read_line();
        line.trim()
            .strip_prefix("coordinator ")
            .unwrap_or_else(|| panic!("no address in {line:?}: {}", self.said()))
            .to_owned()
    }

    /// The lines of its standard error so far.
    pub fn lines(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    /// Its standard error so far.
    pub fn said(&self) -> String {
        self.lines().join("\n")
    }

    /// Waits for a line of standard error holding `text`, and returns it.
    pub fn wait_for(&self, text: &str) -> String {
        let started = Instant::now();
        loop {
            if let Some(line) = self.lines().into_iter().find(|line| line.contains(text)) {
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

    /// Waits until a coordinator says it started that game server, and gives the
    /// server's process id.
    pub fn game_server(&self, server: u64) -> String {
        let line = self.wait_for(&format!("started game server {server} (process "));
        line.split_once("(process ")
            .and_then(|(_, rest)| rest.split_once(')'))
            .unwrap_or_else(|| panic!("no process id in {line:?}"))
            .0
            .to_owned()
    }

    /// The system's number for it.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn is_running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// Waits for it to exit by itself.
    pub fn exit(&mut self) -> ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(started.elapsed() < PATIENCE, "it ran on: {}", self.said());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Ends its input, saying nothing more.
    pub fn close_input(&mut self) {
        self.input = None;
    }

    /// Asks it to stop, as a line on its input, and waits until it has.
    pub fn ask_to_stop(&mut self) -> ExitStatus {
        let mut input = self.input.take().unwrap();
        writeln!(input, "stop").unwrap();
        drop(input);
        self.exit()
    }

    /// Stops it, which must go cleanly, and gives all it wrote to standard error.
    pub fn stop(mut self) -> Vec<String> {
        let status = self.ask_to_stop();
        // Its standard error is read to the end on another thread.
        std::thread::sleep(Duration::from_millis(100));
        assert!(status.success(), "{}", self.said());
        self.lines()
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

/// Kills the process with that id, as a crash would end it.
pub fn kill(process: &str) {
    let killed = if cfg!(windows) {
        Command::new("taskkill")
            .args(["/F", "/PID", process])
            .output()
    } else {
        Command::new("kill").args(["-9", process]).output()
    };
    assert!(killed.unwrap().status.success());
}

/// `count` UDP ports in a row on 127.0.0.1 that the system says are free now, each
/// held by a socket until the test lets it go. They are drawn at random from below
/// the ports the system hands out itself (from 32768 on Linux, 49152 on Windows), so
/// that neither another test's port nor one the system chooses lands in them.
pub fn free_ports(count: u16) -> (u16, Vec<UdpSocket>) {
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
