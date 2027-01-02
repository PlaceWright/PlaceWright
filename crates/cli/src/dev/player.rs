//! The player that runs the game, as a process of its own; or, for a game of several players,
//! the process with its servers and one for each player's window.
//!
//! It closes when its input ends, and the system ends that with this process, so it does not
//! outlive the command however that ends.

use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use placewright_packager::outputs::{Runtimes, DEV_PLAYER, PLAYER};
use placewright_roles::BUILD_ID;

use super::debug::Relay;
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

/// A program that plays games.
#[derive(Clone, Debug)]
pub(super) struct Program {
    pub path: PathBuf,
    /// Whether it has the inspector, and plays a game with several windows and with lag.
    pub has_tools: bool,
}

/// The player to run: the one named, the one beside this program, as in a build of the source,
/// or the one of a release's runtimes. Of the last two it is the one with the inspector, where
/// that is there.
pub(super) fn find(named: Option<&Path>) -> Result<Program, CliError> {
    if let Some(named) = named {
        return Ok(Program {
            path: named.to_owned(),
            has_tools: named.file_stem().is_some_and(|name| name == DEV_PLAYER),
        });
    }
    let this = std::env::current_exe().unwrap_or_default();
    for (name, has_tools) in [(DEV_PLAYER, true), (PLAYER, false)] {
        let path = this.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        if path.is_file() {
            return Ok(Program { path, has_tools });
        }
    }
    let runtimes = Runtimes::beside(&this);
    let with_tools = runtimes.dev_player();
    let has_tools = with_tools.is_some();
    let path = with_tools.or_else(|| runtimes.player()).ok_or_else(|| {
        CliError::failed(format!(
            "there is no {PLAYER} in `{}`. Install PlaceWright again, or give --player",
            runtimes.folder.display()
        ))
    })?;
    runtimes.check(BUILD_ID).map_err(CliError::failed)?;
    Ok(Program { path, has_tools })
}

/// What is played, and by how many.
#[derive(Clone, Debug)]
pub(super) struct Plays {
    /// What the command was given: a place, or a whole game.
    pub from: PathBuf,
    /// Which place of a game is played first.
    pub place: Option<u64>,
    /// The copy of a place that is played in its stead.
    pub tree: Option<PathBuf>,
    pub clients: u32,
    /// What is added to the way to the server and back, in milliseconds.
    pub lag: u64,
}

/// What every run of the game is started with.
pub(super) struct Launch {
    program: Program,
    plays: Plays,
    options: Vec<String>,
    /// What is before the place on the command line, and the environment's variable that is
    /// set: for a program that stands in for the player in a test.
    before: Vec<String>,
    variable: Option<(&'static str, PathBuf)>,
    /// Where each run keeps its windows' places on the screen for the next, and says where
    /// its servers are. Nobody else may look into it.
    folder: PathBuf,
    /// Is told how the game gets on, with the errors of its scripts.
    pub link: Link,
    /// The file that says where the link is, for a player that stops its scripts at a line.
    linked: Option<PathBuf>,
}

/// What is said for which player it is, in the options that are handed on.
const NUMBER: &str = "{player}";

impl Launch {
    pub fn new(program: Program, plays: Plays, options: Vec<String>) -> Result<Launch, String> {
        // Two in one process are told apart too.
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let folder = format!("placewright-dev-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        // One of an earlier process of this number.
        let _ = std::fs::remove_dir_all(&folder);
        own_folder(&folder)
            .map_err(|why| format!("`{}` cannot be made: {why}", folder.display()))?;
        Ok(Launch {
            program,
            plays,
            options,
            before: Vec::new(),
            variable: None,
            folder,
            link: Link::default(),
            linked: None,
        })
    }

    /// `file` says where the link is.
    pub fn telling(mut self, link: Link, file: Option<&Path>) -> Launch {
        self.link = link;
        self.linked = file.filter(|_| self.program.has_tools).map(Path::to_owned);
        self
    }

    /// Whether the game is not to start yet, as a code editor is waited for.
    pub fn waits(&self) -> bool {
        self.link.debug().is_some_and(Relay::waits)
    }

    #[cfg(test)]
    pub fn standing_in(mut self, before: &[&str], name: &'static str, value: &Path) -> Launch {
        self.before = before.iter().map(|word| (*word).to_owned()).collect();
        self.variable = Some((name, value.to_owned()));
        self
    }

    fn meeting(&self) -> PathBuf {
        self.folder.join("servers")
    }

    /// Runs the game. `names` tells the files of the scripts in what it prints.
    pub fn start(&self, names: &Arc<Names>) -> Result<Running, String> {
        if let Some(debug) = self.link.debug() {
            debug.plays(names);
        }
        let mut running = Running {
            link: self.link.clone(),
            windows: Vec::new(),
            servers: None,
            waits: false,
            last: Ended::Closed,
        };
        if self.plays.clients == 1 {
            running.windows.push((1, self.window(1, names)?));
            return Ok(running);
        }
        let meeting = self.meeting();
        for left in [meeting.clone(), meeting.with_extension("part")] {
            let _ = std::fs::remove_file(left);
        }
        let mut more = self.lag();
        more.extend(["--serve".into(), meeting.into_os_string()]);
        running.servers = Some(self.run(0, "[server] ", more, names)?);
        running.waits = true;
        Ok(running)
    }

    /// Opens the players' windows once their servers can be joined.
    pub fn go_on(&self, running: &mut Running, names: &Arc<Names>) -> Result<(), String> {
        if running.waits && self.meeting().is_file() {
            running.waits = false;
            for player in 1..=self.plays.clients {
                running.windows.push((player, self.window(player, names)?));
            }
        }
        Ok(())
    }

    /// It is the servers that have it.
    fn lag(&self) -> Vec<OsString> {
        match self.plays.lag {
            0 => Vec::new(),
            lag => vec!["--lag".into(), lag.to_string().into()],
        }
    }

    fn window(&self, player: u32, names: &Arc<Names>) -> Result<Player, String> {
        let of = self.plays.clients;
        let kept = self.folder.join(format!("window-{player}"));
        let mut more = vec!["--keep-window".into(), kept.into_os_string()];
        if of == 1 {
            more.extend(self.lag());
            return self.run(player, "", more, names);
        }
        more.extend(["--with".into(), self.meeting().into_os_string()]);
        more.extend(["--player".into(), player.to_string().into()]);
        more.extend(["--of".into(), of.to_string().into()]);
        self.run(player, &format!("[player {player}] "), more, names)
    }

    /// Starts one program, what it says with `before` at the start of each line.
    fn run(
        &self,
        number: u32,
        before: &str,
        more: Vec<OsString>,
        names: &Arc<Names>,
    ) -> Result<Player, String> {
        let number = number.to_string();
        let options = self.options.iter();
        let options = options.map(|option| option.replace(NUMBER, &number));
        let place = self.plays.place.map(|id| id.to_string());
        let place = place.iter().flat_map(|id| ["--place", id.as_str()]);
        let mut command = Command::new(&self.program.path);
        command
            .args(&self.before)
            .envs(self.variable.clone())
            .arg(&self.plays.from)
            .args(place)
            .args((self.plays.tree.iter()).flat_map(|tree| [OsStr::new("--tree"), tree.as_ref()]))
            .arg("--until-input-ends")
            .args(more)
            .args(
                self.linked
                    .iter()
                    .flat_map(|link| [OsStr::new("--link"), link.as_ref()]),
            )
            .args(options)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        by_itself(&mut command);
        let program = self.program.path.display();
        let mut child = command
            .spawn()
            .map_err(|why| format!("the player `{program}` cannot be started: {why}"))?;
        let input = child.stdin.take();
        let (first, second) = (before.to_owned(), before.to_owned());
        let out = child.stdout.take().map(|out| {
            hand_on(out, move |line| {
                let line = [first.as_bytes(), line].concat();
                let _ = io::stdout().write_all(&line);
            })
        });
        let names = Arc::clone(names);
        let mut errors = Errors::to(self.link.clone());
        let err = child.stderr.take().map(|err| {
            hand_on(err, move |line| {
                let line = String::from_utf8_lossy(line);
                errors.hear(&names, &line);
                let line = names.in_place(&line);
                let _ = io::stderr().write_all(format!("{second}{line}").as_bytes());
            })
        });
        Ok(Player {
            child,
            input,
            readers: out.into_iter().chain(err).collect(),
            asked: None,
        })
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Makes a folder that this user alone may look into, which was not there.
fn own_folder(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    std::fs::create_dir(path)
}

/// The game that runs: a program for each player's window, and of several players one with
/// the servers before them. Dropping it closes it all.
pub(super) struct Running {
    link: Link,
    windows: Vec<(u32, Player)>,
    servers: Option<Player>,
    /// Whether the windows are still to come.
    waits: bool,
    /// How the last window ended that did.
    last: Ended,
}

impl Running {
    /// Whether something more is to be started for it, and soon.
    pub fn waits(&self) -> bool {
        self.waits
    }

    /// How it ended, if it has: with the last of its windows, or with its servers.
    pub fn ended(&mut self) -> Option<Ended> {
        if let Some(ended) = self.servers.as_mut().and_then(Player::ended) {
            self.servers = None;
            self.stop();
            return Some(match ended {
                Ended::Closed => Ended::Failed("as its servers did".to_owned()),
                ended => ended,
            });
        }
        let several = self.servers.is_some();
        let mut refused = false;
        let last = &mut self.last;
        self.windows.retain_mut(|(number, window)| {
            let Some(ended) = window.ended() else {
                return true;
            };
            refused |= ended == Ended::Refused;
            if several {
                super::say(&match &ended {
                    Ended::Failed(how) => format!("player {number} ended {how}"),
                    _ => format!("player {number} left"),
                });
            }
            *last = ended;
            false
        });
        if refused {
            self.stop();
            return Some(Ended::Refused);
        }
        (self.windows.is_empty() && !self.waits).then(|| {
            self.stop();
            std::mem::replace(&mut self.last, Ended::Closed)
        })
    }

    /// Closes it, and waits until it is: the windows together, and then the servers, so that
    /// each player is seen to leave.
    pub fn stop(&mut self) {
        // A script that is stopped at a line would not see it close.
        if let Some(debug) = self.link.debug() {
            debug.let_go();
        }
        for (_, window) in &mut self.windows {
            window.ask_to_close();
        }
        self.windows.clear();
        self.servers = None;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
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

/// A program that runs. Dropping it closes it.
struct Player {
    child: Child,
    input: Option<ChildStdin>,
    readers: Vec<JoinHandle<()>>,
    /// When it was asked to close.
    asked: Option<Instant>,
}

impl Player {
    /// How it ended, if it has.
    fn ended(&mut self) -> Option<Ended> {
        let status = self.child.try_wait().ok()??;
        self.hear_out();
        Some(how(status))
    }

    fn ask_to_close(&mut self) {
        if let Some(mut input) = self.input.take() {
            // It is told that what it still says is read. Then its input ends.
            let _ = input.write_all(b"close\n");
        }
        self.asked.get_or_insert_with(Instant::now);
    }

    /// Closes it, and waits until it is.
    fn close(&mut self) {
        self.ask_to_close();
        let asked = self.asked.unwrap_or_else(Instant::now);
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
