//! The player that runs the game, as a process of its own.
//!
//! It closes when its input ends, and the system ends that with this process, so it does not
//! outlive the command however that ends.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use placewright_packager::outputs::{Runtimes, PLAYER};
use placewright_roles::BUILD_ID;

use super::link::{Errors, Link};
use super::names::Names;
use crate::CliError;

/// How long a game may take to close before the next is started without waiting for it: less
/// than a server gives what its scripts do as it closes.
const CLOSES_IN: Duration = Duration::from_secs(3);

/// How long the last words of a player that has ended are waited for.
const LAST_WORDS: Duration = Duration::from_millis(500);

const LOOK: Duration = Duration::from_millis(5);

/// What the player ends with when it does not take its options.
const REFUSED: i32 = 2;

/// The player to run: the one named, the one beside this program, as in a build of the source,
/// or the one of a release's runtimes.
pub(super) fn find(named: Option<&Path>) -> Result<PathBuf, CliError> {
    if let Some(named) = named {
        return Ok(named.to_owned());
    }
    let this = std::env::current_exe().unwrap_or_default();
    let beside = this.with_file_name(format!("{PLAYER}{}", std::env::consts::EXE_SUFFIX));
    if beside.is_file() {
        return Ok(beside);
    }
    let runtimes = Runtimes::beside(&this);
    let player = runtimes.player().ok_or_else(|| {
        CliError::failed(format!(
            "there is no {PLAYER} in `{}`. Install PlaceWright again, or give --player",
            runtimes.folder.display()
        ))
    })?;
    runtimes.check(BUILD_ID).map_err(CliError::failed)?;
    Ok(player)
}

/// What every run of the game is started with.
pub(super) struct Launch {
    program: PathBuf,
    options: Vec<String>,
    /// What is before the place on the command line, and the environment's variable that is
    /// set: for a program that stands in for the player in a test.
    before: Vec<String>,
    variable: Option<(&'static str, PathBuf)>,
    /// Where each run keeps its window's place on the screen for the next.
    window: PathBuf,
}

impl Launch {
    pub fn new(program: PathBuf, options: Vec<String>) -> Launch {
        let window = format!("placewright-dev-{}.window", std::process::id());
        let window = std::env::temp_dir().join(window);
        // One of an earlier process of this number.
        let _ = std::fs::remove_file(&window);
        Launch {
            program,
            options,
            before: Vec::new(),
            variable: None,
            window,
        }
    }

    #[cfg(test)]
    pub fn standing_in(mut self, before: &[&str], name: &'static str, value: &Path) -> Launch {
        self.before = before.iter().map(|word| (*word).to_owned()).collect();
        self.variable = Some((name, value.to_owned()));
        self
    }

    /// Runs the place. `names` tells the files of the scripts in what it prints.
    /// Their errors are told over the link too.
    pub fn start(&self, place: &Path, names: Arc<Names>, link: &Link) -> Result<Player, String> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.before)
            .envs(self.variable.clone())
            .arg(place)
            .arg("--until-input-ends")
            .arg("--keep-window")
            .arg(&self.window)
            .args(&self.options)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        by_itself(&mut command);
        let program = self.program.display();
        let mut child = command
            .spawn()
            .map_err(|why| format!("the player `{program}` cannot be started: {why}"))?;
        let input = child.stdin.take();
        let out = child.stdout.take().map(|out| {
            hand_on(out, |line| {
                let _ = io::stdout().write_all(line);
            })
        });
        let mut errors = Errors::to(link.clone());
        let err = child.stderr.take().map(|err| {
            hand_on(err, move |line| {
                let line = String::from_utf8_lossy(line);
                errors.hear(&names, &line);
                let line = names.in_place(&line);
                let _ = io::stderr().write_all(line.as_bytes());
            })
        });
        Ok(Player {
            child,
            input,
            readers: out.into_iter().chain(err).collect(),
        })
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.window);
    }
}

/// Keeps the terminal's Ctrl-C from the player, which is closed by its input and so has time
/// to save.
fn by_itself(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        command.creation_flags(CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
}

/// Hands on what comes, a line at a time, on a thread of its own.
pub(super) fn hand_on(
    from: impl Read + Send + 'static,
    mut take: impl FnMut(&[u8]) + Send + 'static,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
            take(&line);
            line.clear();
        }
    })
}

/// How a player ended that was not asked to.
#[derive(Debug, PartialEq)]
pub(super) enum Ended {
    /// Its window was closed.
    Closed,
    /// It did not take its options.
    Refused,
    /// Otherwise: how, in words.
    Failed(String),
}

/// A game that runs. Dropping it closes it.
pub(super) struct Player {
    child: Child,
    input: Option<ChildStdin>,
    readers: Vec<JoinHandle<()>>,
}

impl Player {
    /// How it ended, if it has.
    pub fn ended(&mut self) -> Option<Ended> {
        let status = self.child.try_wait().ok()??;
        self.hear_out();
        Some(how(status))
    }

    /// Closes it, and waits until it is.
    pub fn stop(self) {}

    fn close(&mut self) {
        if let Some(mut input) = self.input.take() {
            // It is told that what it still says is read. Then its input ends.
            let _ = input.write_all(b"close\n");
        }
        let asked = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) {
            if asked.elapsed() > CLOSES_IN {
                super::say("the game took too long to close, and was stopped");
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            std::thread::sleep(LOOK);
        }
        self.hear_out();
    }

    /// Waits for the last of what it said. A program it opened may hold its output for longer.
    fn hear_out(&mut self) {
        let began = Instant::now();
        while began.elapsed() < LAST_WORDS && !self.readers.iter().all(JoinHandle::is_finished) {
            std::thread::sleep(LOOK);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.close();
    }
}

fn how(status: ExitStatus) -> Ended {
    match status.code() {
        Some(0) => Ended::Closed,
        Some(REFUSED) => Ended::Refused,
        Some(1) => Ended::Failed("for what is said above".to_owned()),
        _ => Ended::Failed(format!("by itself, with {status}")),
    }
}
