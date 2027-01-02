//! `placewright-cli dev [<placewright.toml | place>] [--place <id>] [--trust | --no-compile]
//! [--player <file>] [-- <player options>]`: runs a game from its source, and starts it again
//! when what it is made of is saved.
//!
//! The game is run by `placewright-player` in a process of its own. This one opens the place
//! first each time, which tells what to watch, where each script came from, and what is wrong
//! with it, while the game that runs is left alone. Everything that happens comes to one
//! channel, and [`Dev::run`] takes it from there; time is looked at only to tell when a burst
//! of changes is over.

mod compiler;
mod link;
mod names;
mod player;
mod typescript;
mod watch;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use placewright_core::ClassDb;
use placewright_project::{Alone, Opened};

use self::compiler::{Compiler, Heard};
use self::link::{By, Link};
use self::names::Names;
use self::player::{Ended, Launch, Player};
use self::watch::{Change, Known, Settle, Watcher};
use crate::{flags, CliError};

/// How often the programs that run are looked at, when nothing else happens.
const TURN: Duration = Duration::from_millis(100);

/// The project file that is run when none is named.
const GAME_FILE: &str = placewright_packager::project::FILE_NAME;

/// What can happen while a game is run.
enum Event {
    Changed(Change),
    Compiler(Heard),
    /// Asked for over the link.
    Restart,
    /// Ctrl-C, or asked for over the link.
    Stop,
}

/// What the command line asks for.
#[derive(Debug, Default, PartialEq)]
struct Asked {
    from: PathBuf,
    place: Option<u64>,
    /// Whether the folder's own programs may be run without asking.
    trust: bool,
    /// Whether a roblox-ts project is left for somebody else to compile.
    no_compile: bool,
    player: Option<PathBuf>,
    /// What is handed on to the player.
    options: Vec<String>,
}

fn asked(args: &[String]) -> Result<Asked, CliError> {
    let mut from = None;
    let mut asked = Asked::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--place" => {
                let needs = "dev: --place needs the id of a place";
                let id = flags::value(&mut rest, needs)?.parse();
                asked.place = Some(id.map_err(|_| CliError::usage(needs))?);
            }
            "--player" => {
                let player = flags::value(&mut rest, "dev: --player needs a program")?;
                asked.player = Some(player.into());
            }
            "--trust" => asked.trust = true,
            "--no-compile" => asked.no_compile = true,
            "--" => asked.options = rest.by_ref().cloned().collect(),
            other => flags::path("dev: ", &mut from, other)?,
        }
    }
    asked.from = from.unwrap_or(GAME_FILE).into();
    if asked.place.is_some() && !is_game(&asked.from) {
        return Err(CliError::usage(
            "dev: --place is for a placewright.toml, which has several places",
        ));
    }
    Ok(asked)
}

/// Whether a path is a game's project file, or a folder with one, and not a place.
fn is_game(path: &Path) -> bool {
    let toml = |path: &Path| path.extension().is_some_and(|it| it == "toml");
    toml(path) || path.join(GAME_FILE).is_file()
}

/// Runs `dev` with the arguments after it.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let mut asked = asked(args)?;
    if asked.from.is_dir() && is_game(&asked.from) {
        asked.from.push(GAME_FILE);
    }
    if !asked.from.exists() {
        let from = asked.from.display();
        return Err(CliError::failed(format!(
            "there is no `{from}`. Give a {GAME_FILE}, a .project.json or a place file"
        )));
    }
    let program = player::find(asked.player.as_deref())?;
    let alone = place_of(&asked)?;
    let (events, happens) = mpsc::channel();
    // Of a whole game alone: a place file by itself gets no folder of ours beside it.
    let (link, _listed) = match is_game(&asked.from) {
        true => link::open(&asked.from, &events),
        false => Default::default(),
    };
    let compiler = match asked.no_compile {
        true => None,
        false => compiler::of(&alone, asked.trust, &events, &link)?,
    };
    hear_stop(events.clone());
    let launch = Launch::new(program, asked.options.clone());
    let mut dev = Dev::new(asked, &alone, launch, compiler, events)?;
    dev.link = link;
    dev.run(&happens)
}

/// Ctrl-C closes the game as the window's own button does, and a second one waits for
/// nothing.
fn hear_stop(events: mpsc::Sender<Event>) {
    let asked = AtomicBool::new(false);
    let heard = ctrlc::set_handler(move || {
        if asked.swap(true, Ordering::Relaxed) || events.send(Event::Stop).is_err() {
            std::process::exit(130);
        }
    });
    if let Err(why) = heard {
        say(&format!(
            "note: Ctrl-C will not close the game first: {why}"
        ));
    }
}

/// What the command says for itself, on standard error. Nobody there to read it is no error.
fn say(words: &str) {
    let _ = writeln!(io::stderr(), "placewright: {words}");
}

/// The place to run, with what its game has for it, as the files say now.
fn place_of(asked: &Asked) -> Result<Alone, CliError> {
    if !is_game(&asked.from) {
        return Ok(placewright_project::alone(&asked.from));
    }
    let alone = crate::folder::place_of(&asked.from, asked.place)?;
    // The player is told the folder alone, and finds the first place that is made of it.
    if placewright_project::alone(&alone.place).world != alone.world {
        return Err(CliError::failed(format!(
            "`{}` is the folder of two places with different worlds, and dev cannot tell the \
             game which to play. Give the other place a project file of its own",
            alone.place.display()
        )));
    }
    Ok(alone)
}

struct Dev {
    asked: Asked,
    classes: Rc<ClassDb>,
    watcher: Watcher,
    /// What the running game is made of.
    known: Known,
    settle: Settle,
    /// What changed since the game was last opened.
    changed: Vec<Change>,
    compiler: Option<Compiler>,
    /// Whether the compiler is at work, and whether it has ever done all of it.
    compiling: bool,
    compiled: bool,
    /// Before `launch`, whose end removes the file that a player writes as it closes.
    player: Option<Player>,
    launch: Launch,
    link: Link,
    /// What was last said to be wrong, which is not said again while it is the same.
    told: String,
}

impl Dev {
    fn new(
        asked: Asked,
        alone: &Alone,
        launch: Launch,
        compiler: Option<Compiler>,
        events: mpsc::Sender<Event>,
    ) -> Result<Dev, CliError> {
        let compiling = compiler.is_some();
        let watcher = Watcher::new(move |change| {
            // Once the command ends nobody hears it.
            let _ = events.send(Event::Changed(change));
        });
        let mut dev = Dev {
            asked,
            classes: Rc::new(placewright_classdata::class_db()),
            watcher: watcher.map_err(CliError::failed)?,
            known: Known::default(),
            settle: Settle::default(),
            changed: Vec::new(),
            compiler,
            compiling,
            compiled: !compiling,
            launch,
            link: Link::default(),
            player: None,
            told: String::new(),
        };
        // The first time is as if all had just been saved.
        dev.known.nothing_is_known();
        dev.watch_around(alone);
        dev.settle.at_once();
        Ok(dev)
    }

    fn run(&mut self, happens: &mpsc::Receiver<Event>) -> Result<(), CliError> {
        loop {
            let wait = self.settle.left(Instant::now()).unwrap_or(TURN).min(TURN);
            match happens.recv_timeout(wait) {
                Ok(Event::Stop) => return Ok(()),
                Ok(Event::Changed(change)) => self.take_change(change),
                Ok(Event::Compiler(heard)) => self.take_compiler(heard),
                Ok(Event::Restart) => {
                    self.known.nothing_is_known();
                    self.settle.at_once();
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // The watcher holds the other end.
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if let Some(ended) = self.player.as_mut().and_then(Player::ended) {
                self.player = None;
                self.link.waiting();
                match ended {
                    Ended::Closed => return Ok(()),
                    Ended::Refused => {
                        return Err(CliError::failed("the player did not take its options"))
                    }
                    Ended::Failed(how) => say(&format!(
                        "the game ended {how}. It starts again when something is saved; \
                         Ctrl-C stops this"
                    )),
                }
            }
            self.look_at_compiler()?;
            let waits = self.compiling || !self.compiled;
            if !waits && self.settle.is_over(Instant::now()) {
                self.open_again();
            }
        }
    }

    fn take_change(&mut self, change: Change) {
        if self.known.may_be(&change) {
            self.settle.changed(Instant::now());
            self.changed.push(change);
        }
    }

    fn take_compiler(&mut self, heard: Heard) {
        match heard {
            Heard::Working => self.compiling = true,
            Heard::Done { errors } => {
                self.compiling = false;
                if errors == 0 {
                    self.compiled = true;
                } else if !self.compiled {
                    say("the game starts once the compiler finds no errors");
                } else if self.player.is_some() {
                    say("the game runs on as it was, until the compiler finds no errors");
                }
            }
        }
    }

    fn look_at_compiler(&mut self) -> Result<(), CliError> {
        let ended = self.compiler.as_mut().is_some_and(Compiler::has_ended);
        if !ended {
            return Ok(());
        }
        self.compiler = None;
        self.compiling = false;
        if !self.compiled {
            return Err(CliError::failed(
                "the roblox-ts compiler ended before it had compiled the game",
            ));
        }
        say("the roblox-ts compiler has ended. Run `dev` again to have .ts files compiled");
        Ok(())
    }

    /// Opens the place as it is now and, unless nothing of it changed or it cannot be opened,
    /// starts it in the place of the game that runs.
    fn open_again(&mut self) {
        let changed = std::mem::take(&mut self.changed);
        let alone = place_of(&self.asked);
        let alone = alone.map_err(|why| self.link.not_read(&self.asked.from, why));
        let opened = alone.and_then(|alone| {
            self.watch_around(&alone);
            let opened = alone.open(&self.classes);
            Ok((alone, opened.map_err(|why| self.link.not_opened(&why))?))
        });
        let (alone, opened) = match opened {
            Ok(opened) => opened,
            Err(why) => {
                // What is missing may be put right in a file that nothing named so far, and
                // what was saved is still to be started.
                self.changed = changed;
                self.known.nothing_is_known();
                self.settle.done();
                let now = match self.player {
                    Some(_) => "The game runs on as it was",
                    None => "The game starts once that is put right",
                };
                return self.tell(format!("{why}\nplacewright: {now}"));
            }
        };
        let now = Known::of(&alone, &opened, &self.asked.from);
        let same = self.player.is_some() && !self.known.differs(&now, &changed);
        self.known = now;
        self.watcher.follow(self.known.to_watch(&alone.folder));
        self.settle.done();
        if same {
            return;
        }
        self.tell(words_of(&opened));
        self.link.project(opened.warnings.iter());
        let names = Names::of(&opened, compiler::project_of(&alone).as_deref());
        // The old one first: the two would have the same saved data.
        if let Some(player) = self.player.take() {
            match self.known.first_of(&changed) {
                Some(path) => say(&format!("{} changed: starting again", names::short(path))),
                None => say("starting again"),
            }
            player.stop();
        }
        self.link.clear(By::Script);
        match self.launch.start(&alone.place, Arc::new(names), &self.link) {
            Ok(player) => {
                self.player = Some(player);
                self.link.playing();
            }
            Err(why) => say(&why),
        }
    }

    /// Watches the game's folder, before what is in it is read, so that nothing saved
    /// meanwhile is missed.
    fn watch_around(&mut self, alone: &Alone) {
        let files = self.known.to_watch(&alone.folder);
        self.watcher.follow(files);
    }

    /// Says what is wrong, once.
    fn tell(&mut self, words: String) {
        if words != self.told && !words.is_empty() {
            say(&words);
        }
        self.told = words;
    }
}

/// What is to be warned of in an opened place.
fn words_of(opened: &Opened) -> String {
    let warnings: Vec<String> = opened
        .warnings
        .iter()
        .map(|warning| format!("warning: {warning}"))
        .collect();
    warnings.join("\nplacewright: ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn what_is_after_two_dashes_is_the_players() {
        let asked = asked(&words("game.toml --place 7 --trust -- --hidden --place")).unwrap();
        assert_eq!(asked.from, Path::new("game.toml"));
        assert_eq!(asked.place, Some(7));
        assert!(asked.trust);
        assert_eq!(asked.options, ["--hidden", "--place"]);
    }

    #[test]
    fn the_project_file_here_is_run_when_none_is_named() {
        assert_eq!(asked(&[]).unwrap().from, Path::new(GAME_FILE));
        for wrong in ["--place x", "--player", "--wat", "a b", "a.rbxl --place 1"] {
            assert!(asked(&words(wrong)).is_err(), "{wrong}");
        }
    }

    /// Names the file that [`stand_in`] writes what happened to it to.
    const LOG: &str = "PLACEWRIGHT_TEST_DEV_LOG";

    /// What is started for a player: this test program, asked for this one test. It says what
    /// the place's script holds, and that its input has ended.
    #[test]
    fn stand_in() {
        let Some(log) = std::env::var_os(LOG) else {
            return;
        };
        let note = |words: &str| {
            let file = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&log);
            file.unwrap().write_all(words.as_bytes()).unwrap();
        };
        let project = std::env::args().find(|arg| arg.ends_with(".project.json"));
        let script = Path::new(&project.unwrap()).with_file_name("src/Main.server.luau");
        note(&format!(
            "plays {}\n",
            std::fs::read_to_string(script).unwrap()
        ));
        io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
        note("closed\n");
    }

    #[test]
    fn what_is_saved_is_played_in_the_place_of_what_was() {
        let home = std::env::temp_dir().join(format!("placewright-dev-{}", std::process::id()));
        let game = home.join("game");
        std::fs::create_dir_all(game.join("src")).unwrap();
        let project = game.join("default.project.json");
        let tree = r#"{ "tree": { "$className": "DataModel",
            "ServerScriptService": { "$path": "src" } } }"#;
        let save = |path: &Path, text: &str| {
            let beside = game.join("src/saving.tmp");
            std::fs::write(&beside, text).unwrap();
            std::fs::rename(&beside, path).unwrap();
        };
        let script = game.join("src/Main.server.luau");
        save(&project, tree);
        save(&script, "one");

        let log = home.join("log");
        let (events, happens) = mpsc::channel();
        let stop = events.clone();
        let asked = Asked {
            from: project.clone(),
            ..Asked::default()
        };
        let runs = std::thread::spawn({
            let log = log.clone();
            move || {
                let this = std::env::current_exe().unwrap();
                let test = ["--exact", "dev::tests::stand_in", "--nocapture", "--"];
                let launch = Launch::new(this, Vec::new()).standing_in(&test, LOG, &log);
                let alone = place_of(&asked).unwrap();
                let dev = Dev::new(asked, &alone, launch, None, events);
                dev.unwrap().run(&happens).unwrap();
            }
        });
        let logged = || std::fs::read_to_string(&log).unwrap_or_default();
        let waits_for = |words: &str| {
            let began = Instant::now();
            while logged() != words {
                assert!(began.elapsed() < Duration::from_secs(60), "{}", logged());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        waits_for("plays one\n");
        save(&script, "two");
        waits_for("plays one\nclosed\nplays two\n");
        // One that cannot be opened leaves the game as it is, until it is put right.
        save(&project, "{ \"tree\": ");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(logged(), "plays one\nclosed\nplays two\n");
        save(&project, tree);
        waits_for("plays one\nclosed\nplays two\nclosed\nplays two\n");
        stop.send(Event::Stop).unwrap();
        runs.join().unwrap();
        assert!(logged().ends_with("plays two\nclosed\n"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
