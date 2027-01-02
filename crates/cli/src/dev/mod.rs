//! `placewright-cli dev [<placewright.toml | place>] [--place <id>] [--trust | --no-compile]
//! [--clients <n>] [--lag <ms>] [--player <file>] [--wait-for-debugger] [--tree <file>]
//! [--until-input-ends] [-- <player options>]`:
//! runs a game from its source, and starts it again when what it is made of is saved.
//!
//! The game is run by `placewright-dev-player`, in a process of its own, or with `--clients`
//! in one for the servers and one for each player. This one opens the game's places
//! first each time, which tells what to watch, where each script came from, and what is wrong
//! with it, while the game that runs is left alone. Everything that happens comes to one
//! channel, and [`Dev::run`] takes it from there; time is looked at only to tell when a burst
//! of changes is over.

mod compiler;
mod debug;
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
use placewright_project::{Alone, Opened, Problem};

use self::compiler::{Compiler, Heard};
use self::link::{By, Severity};
use self::names::Names;
use self::player::{Ended, Launch, Plays, Running};
use self::watch::{Change, Known, Settle, Watcher};
use crate::{flags, CliError};

/// How often the programs that run are looked at, when nothing else happens.
const TURN: Duration = Duration::from_millis(100);

/// The same while something is waited for.
const SHORT_TURN: Duration = Duration::from_millis(5);

/// The most players a game is run with: as many as one server of a friends' game takes.
const MOST_CLIENTS: u32 = 8;

/// The longest lag there is use for, in milliseconds.
const MOST_LAG: u64 = 10_000;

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
    /// The copy of the place, as an editor has it, that is run in its stead.
    tree: Option<PathBuf>,
    /// Whether the game ends when this command's input does.
    until_input_ends: bool,
    /// Whether the folder's own programs may be run without asking.
    trust: bool,
    /// Whether a roblox-ts project is left for somebody else to compile.
    no_compile: bool,
    player: Option<PathBuf>,
    /// How many players, if not one.
    clients: Option<u32>,
    /// What is added to the way to the server and back, in milliseconds.
    lag: u64,
    /// Whether the game starts once a code editor has said where scripts are to stop.
    waits: bool,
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
            "--clients" => {
                let needs = format!("dev: --clients needs a number from 1 to {MOST_CLIENTS}");
                let clients = flags::value(&mut rest, &needs)?.parse();
                let clients = clients.ok().filter(|n| (1..=MOST_CLIENTS).contains(n));
                asked.clients = Some(clients.ok_or_else(|| CliError::usage(&needs))?);
            }
            "--lag" => {
                let needs = format!("dev: --lag needs milliseconds, up to {MOST_LAG}");
                let lag = flags::value(&mut rest, &needs)?.parse();
                let lag = lag.ok().filter(|lag| *lag <= MOST_LAG);
                asked.lag = lag.ok_or_else(|| CliError::usage(&needs))?;
            }
            "--tree" => {
                let tree = flags::value(&mut rest, "dev: --tree needs a file")?;
                asked.tree = Some(tree.into());
            }
            "--until-input-ends" => asked.until_input_ends = true,
            "--wait-for-debugger" => asked.waits = true,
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
    let clients = asked.clients.unwrap_or(1);
    if !program.has_tools && (clients > 1 || asked.lag > 0) {
        return Err(CliError::failed(format!(
            "`{}` plays a game with one window and no lag. --clients and --lag need \
             placewright-dev-player",
            program.path.display()
        )));
    }
    let (places, this) = places_of(&asked)?;
    let alone = &places[this];
    let (events, happens) = mpsc::channel();
    // Of a whole game alone: a place file by itself gets no folder of ours beside it.
    let (link, listed) = match is_game(&asked.from) {
        true => link::open(&asked.from, &events),
        false => Default::default(),
    };
    let compiler = match asked.no_compile {
        true => None,
        false => compiler::of(alone, asked.trust, &events, &link)?,
    };
    if let Some(debug) = link.debug().filter(|_| asked.waits && program.has_tools) {
        debug.wait();
    }
    hear_stop(events.clone());
    if asked.until_input_ends {
        hear_end(events.clone());
    }
    say(match program.has_tools {
        true => "F8 in the game's window opens the inspector",
        false => "note: this player has no inspector, which placewright-dev-player has",
    });
    let plays = Plays {
        from: asked.from.clone(),
        place: asked.place,
        tree: asked.tree.clone(),
        clients,
        lag: asked.lag,
    };
    let launch = Launch::new(program, plays, asked.options.clone()).map_err(CliError::failed)?;
    let launch = launch.telling(link, listed.as_ref().map(link::Listed::file));
    Dev::new(asked, &places, launch, compiler, events)?.run(&happens)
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

/// Closes the game once this command's input ends, as it does with the program that runs it,
/// however that ends.
fn hear_end(events: mpsc::Sender<Event>) {
    std::thread::spawn(move || {
        let _ = io::copy(&mut io::stdin(), &mut io::sink());
        let _ = events.send(Event::Stop);
    });
}

/// What the command says for itself, on standard error. Nobody there to read it is no error.
fn say(words: &str) {
    let _ = writeln!(io::stderr(), "placewright: {words}");
}

/// The places of the game, with what it has for each, as the files say now, and which of them
/// is run.
fn places_of(asked: &Asked) -> Result<(Vec<Alone>, usize), CliError> {
    let copied = asked.tree.as_deref().map(placewright_project::place_copied);
    let copied = copied.transpose();
    let copied = copied.map_err(|why| CliError::failed(why.to_string()))?;
    let (mut places, this) = match (is_game(&asked.from), &copied) {
        (true, Some(place)) => crate::folder::places_with(&asked.from, place)?,
        (true, None) => crate::folder::places_of(&asked.from, asked.place)?,
        (false, _) => (vec![placewright_project::alone(&asked.from)], 0),
    };
    places[this].copy.clone_from(&asked.tree);
    Ok((places, this))
}

/// One place of the game, as it was last opened.
struct Opening {
    place: PathBuf,
    world: Option<PathBuf>,
    known: Known,
    /// What its scripts are called, and their files.
    names: Names,
    /// What is to be said of it.
    words: String,
    /// The same for a code editor, each with how bad it is.
    problems: Vec<(Severity, Problem)>,
}

impl Opening {
    fn of(alone: &Alone, opened: &Opened, from: &Path) -> Opening {
        let mut names = Names::default();
        names.add_place(opened, placewright_project::typescript_of(alone).as_deref());
        Opening {
            place: alone.place.clone(),
            world: alone.world.clone(),
            known: Known::of(alone, opened, from),
            names,
            words: words_of(opened),
            problems: opened
                .warnings
                .iter()
                .map(|warning| (Severity::Warning, warning.clone()))
                .collect(),
        }
    }

    /// Of one that cannot be opened, which any change may put right.
    fn failed(alone: &Alone, why: Problem) -> Opening {
        let mut known = Known::default();
        known.nothing_is_known();
        Opening {
            place: alone.place.clone(),
            world: alone.world.clone(),
            known,
            names: Names::default(),
            words: format!(
                "warning: {why}\nplacewright: a player who is sent to `{}` cannot go there",
                alone.place.display()
            ),
            problems: vec![(Severity::Error, why)],
        }
    }

    /// Whether it is still what it was, after `changed`.
    fn stands(&self, alone: &Alone, changed: &[Change]) -> bool {
        self.place == alone.place
            && self.world == alone.world
            && !changed.iter().any(|change| self.known.may_be(change))
    }
}

struct Dev {
    asked: Asked,
    classes: Rc<ClassDb>,
    watcher: Watcher,
    /// The places, as they were last opened.
    places: Vec<Opening>,
    names: Arc<Names>,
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
    game: Option<Running>,
    launch: Launch,
    /// What was last said to be wrong, which is not said again while it is the same.
    told: String,
}

impl Dev {
    fn new(
        asked: Asked,
        places: &[Alone],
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
            places: Vec::new(),
            names: Arc::default(),
            known: Known::default(),
            settle: Settle::default(),
            changed: Vec::new(),
            compiler,
            compiling,
            compiled: !compiling,
            launch,
            game: None,
            told: String::new(),
        };
        // The first time is as if all had just been saved.
        dev.known.nothing_is_known();
        dev.watch_around(&places[0]);
        dev.settle.at_once();
        Ok(dev)
    }

    fn run(&mut self, happens: &mpsc::Receiver<Event>) -> Result<(), CliError> {
        loop {
            let turn = match self.game.as_ref().is_some_and(Running::waits) {
                true => SHORT_TURN,
                false => TURN,
            };
            let wait = self.settle.left(Instant::now()).unwrap_or(turn).min(turn);
            match happens.recv_timeout(wait) {
                Ok(Event::Stop) => return Ok(()),
                Ok(Event::Changed(change)) => self.take_change(change),
                Ok(Event::Compiler(heard)) => self.take_compiler(heard),
                Ok(Event::Restart) => {
                    // As if anything may have changed.
                    self.changed.push(Change {
                        path: None,
                        shape: true,
                    });
                    self.settle.at_once();
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // The watcher holds the other end.
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
            if let Some(game) = &mut self.game {
                if let Err(why) = self.launch.go_on(game, &self.names) {
                    say(&why);
                    self.game = None;
                    self.launch.link.waiting();
                }
            }
            if let Some(ended) = self.game.as_mut().and_then(Running::ended) {
                self.game = None;
                self.launch.link.waiting();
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
            let waits = self.compiling || !self.compiled || self.launch.waits();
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
                } else if self.game.is_some() {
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

    /// Opens the places as they are now and, unless nothing of them changed or the one that is
    /// run cannot be opened, starts the game in the place of the one that runs.
    fn open_again(&mut self) {
        let changed = std::mem::take(&mut self.changed);
        let folder = match self.open_places(&changed) {
            Ok(folder) => folder,
            Err(why) => {
                // What is missing may be put right in a file that nothing named so far, and
                // what was saved is still to be started.
                self.changed = changed;
                self.known.nothing_is_known();
                self.places.clear();
                self.settle.done();
                let now = match self.game {
                    Some(_) => "The game runs on as it was",
                    None => "The game starts once that is put right",
                };
                return self.tell(format!("{why}\nplacewright: {now}"));
            }
        };
        let now = Known::of_all(self.places.iter().map(|place| &place.known));
        let same = self.game.is_some() && !self.known.differs(&now, &changed);
        self.known = now;
        self.watcher.follow(self.known.to_watch(&folder));
        self.settle.done();
        let words = self.places.iter().map(|place| place.words.as_str());
        let words: Vec<&str> = words.filter(|words| !words.is_empty()).collect();
        let words = words.join("\nplacewright: ");
        if same {
            return;
        }
        self.tell(words);
        let link = &self.launch.link;
        link.project(self.places.iter().flat_map(|place| &place.problems));
        self.names = Arc::new(Names::of_all(self.places.iter().map(|place| &place.names)));
        // The old one first: the two would have the same saved data.
        if let Some(mut game) = self.game.take() {
            match self.known.first_of(&changed) {
                Some(path) => say(&format!("{} changed: starting again", names::short(path))),
                None => say("starting again"),
            }
            game.stop();
        }
        // Once for them all: what any program of this run finds stays until the next.
        self.launch.link.clear(By::Script);
        match self.launch.start(&self.names) {
            Ok(game) => {
                self.game = Some(game);
                self.launch.link.playing();
            }
            Err(why) => say(&why),
        }
    }

    /// Opens each place that `changed` may have changed. Gives the game's folder.
    fn open_places(&mut self, changed: &[Change]) -> Result<PathBuf, CliError> {
        let all = places_of(&self.asked);
        let (all, this) = all.map_err(|why| self.launch.link.not_read(&self.asked.from, why))?;
        self.watch_around(&all[this]);
        let mut before: Vec<Opening> = std::mem::take(&mut self.places);
        let mut places = Vec::new();
        for (n, alone) in all.iter().enumerate() {
            let same = before.iter().position(|it| it.stands(alone, changed));
            if let Some(same) = same {
                places.push(before.swap_remove(same));
                continue;
            }
            places.push(match alone.open(&self.classes) {
                Ok(opened) => Opening::of(alone, &opened, &self.asked.from),
                Err(why) if n == this => return Err(self.launch.link.not_opened(why)),
                Err(why) => Opening::failed(alone, why),
            });
        }
        self.places = places;
        Ok(all[this].folder.clone())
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
        assert_eq!((asked.clients, asked.lag), (None, 0));
        assert_eq!(asked.options, ["--hidden", "--place"]);
    }

    #[test]
    fn the_project_file_here_is_run_when_none_is_named() {
        assert_eq!(asked(&[]).unwrap().from, Path::new(GAME_FILE));
        let several = asked(&words("--clients 2 --lag 80")).unwrap();
        assert_eq!((several.clients, several.lag), (Some(2), 80));
        let of_an_editor = asked(&words("--tree copy --until-input-ends")).unwrap();
        assert_eq!(of_an_editor.tree, Some("copy".into()));
        assert!(of_an_editor.until_input_ends && !several.until_input_ends);
        for wrong in [
            "--clients 0",
            "--clients 9",
            "--lag x",
            "--place x",
            "--player",
            "--tree",
            "--wat",
            "a b",
            "a.rbxl --place 1",
        ] {
            assert!(asked(&words(wrong)).is_err(), "{wrong}");
        }
    }

    /// Names the file that [`stand_in`] writes what happened to it to.
    const LOG: &str = "PLACEWRIGHT_TEST_DEV_LOG";

    /// What is started for a player: this test program, asked for this one test. It says what
    /// the place's script holds, and that its input has ended, or that it was told to leave. As
    /// the servers of several players it says where they are. Each has one error that they all
    /// have and, of several, one of its own.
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
        let args: Vec<String> = std::env::args().collect();
        let after = |name: &str| {
            let at = args.iter().position(|arg| arg == name)?;
            args.get(at + 1)
        };
        let project = args.iter().find(|arg| arg.ends_with(".project.json"));
        let script = Path::new(project.unwrap()).with_file_name("src/Main.server.luau");
        let script = std::fs::read_to_string(script).unwrap();
        let fails = |line: &str| eprintln!("error: ServerScriptService.Main:{line}: {script}");
        fails("9");
        if let Some(file) = after("--serve") {
            note(&format!("serves {script}\n"));
            fails("5");
            std::fs::write(file, "here").unwrap();
            io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
            return note("ended\n");
        }
        let Some(player) = after("--player") else {
            note(&format!("plays {script}\n"));
            io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
            return note("closed\n");
        };
        fails(player);
        assert_eq!(std::fs::read(after("--with").unwrap()).unwrap(), b"here");
        let (closes, closed) = mpsc::channel();
        std::thread::spawn(move || {
            io::copy(&mut io::stdin(), &mut io::sink()).unwrap();
            closes.send(()).unwrap();
        });
        let own = |ending: &str| Path::new(&log).with_extension(format!("{player}.{ending}"));
        std::fs::write(own("here"), "").unwrap();
        while closed.recv_timeout(Duration::from_millis(5)).is_err() {
            if std::fs::remove_file(own("leave")).is_ok() {
                break;
            }
        }
        std::fs::remove_file(own("here")).unwrap();
    }

    /// A project with one script, and `dev` playing it in a thread of its own.
    struct Runs {
        home: PathBuf,
        log: PathBuf,
        project: PathBuf,
        script: PathBuf,
        stop: mpsc::Sender<Event>,
        link: link::Link,
        _listed: Option<link::Listed>,
        thread: std::thread::JoinHandle<()>,
    }

    const TREE: &str = r#"{ "tree": { "$className": "DataModel",
        "ServerScriptService": { "$path": "src" } } }"#;

    impl Runs {
        fn new(name: &str, clients: u32) -> Runs {
            let home = format!("placewright-dev-{name}-{}", std::process::id());
            let home = std::env::temp_dir().join(home);
            let game = home.join("game");
            std::fs::create_dir_all(game.join("src")).unwrap();
            let project = game.join("default.project.json");
            let script = game.join("src/Main.server.luau");
            save(&project, TREE);
            save(&script, "one");
            let log = home.join("log");
            let (events, happens) = mpsc::channel();
            let stop = events.clone();
            let (link, _listed) = link::open(&game.join(GAME_FILE), &events);
            let asked = Asked {
                from: project.clone(),
                clients: Some(clients),
                ..Asked::default()
            };
            let thread = std::thread::spawn({
                let log = log.clone();
                let link = link.clone();
                move || {
                    let program = player::Program {
                        path: std::env::current_exe().unwrap(),
                        has_tools: true,
                    };
                    let plays = Plays {
                        from: asked.from.clone(),
                        place: None,
                        tree: None,
                        clients,
                        lag: 0,
                    };
                    let test = ["--exact", "dev::tests::stand_in", "--nocapture", "--"];
                    let launch = Launch::new(program, plays, Vec::new()).unwrap();
                    let launch = launch.standing_in(&test, LOG, &log).telling(link, None);
                    let (places, _) = places_of(&asked).unwrap();
                    let dev = Dev::new(asked, &places, launch, None, events);
                    dev.unwrap().run(&happens).unwrap();
                }
            });
            Runs {
                home,
                log,
                project,
                script,
                stop,
                link,
                _listed,
                thread,
            }
        }

        fn logged(&self) -> String {
            std::fs::read_to_string(&self.log).unwrap_or_default()
        }

        fn waits_for(&self, words: &str) {
            until(|| self.logged() == words, || self.logged());
        }

        fn of(&self, player: u32, ending: &str) -> PathBuf {
            self.log.with_extension(format!("{player}.{ending}"))
        }

        /// Waits until these players are in the game and no others.
        fn waits_for_players(&self, players: &[u32]) {
            let here = || (1..=4).filter(|player| self.of(*player, "here").exists());
            until(|| here().eq(players.iter().copied()), || self.logged());
        }

        /// Waits until the link tells of a game that runs, with an error of these words in
        /// each of these lines and no others.
        fn waits_for_errors(&self, words: &str, lines: &[u64]) {
            let is = || {
                let (game, problems) = self.link.told();
                let mut found: Vec<u64> = problems
                    .iter()
                    .filter(|it| it["message"] == words)
                    .filter_map(|it| it["line"].as_u64())
                    .collect();
                found.sort();
                game == "playing" && problems.len() == lines.len() && found == lines
            };
            until(is, || format!("{:?}", self.link.told()));
        }
    }

    fn until(mut is: impl FnMut() -> bool, said: impl Fn() -> String) {
        let began = Instant::now();
        while !is() {
            assert!(began.elapsed() < Duration::from_secs(60), "{}", said());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// As many editors save.
    fn save(path: &Path, text: &str) {
        let beside = path.with_extension("tmp");
        std::fs::write(&beside, text).unwrap();
        std::fs::rename(&beside, path).unwrap();
    }

    #[test]
    fn what_is_saved_is_played_in_the_place_of_what_was() {
        let runs = Runs::new("one", 1);
        runs.waits_for("plays one\n");
        save(&runs.script, "two");
        runs.waits_for("plays one\nclosed\nplays two\n");
        // One that cannot be opened leaves the game as it is, until it is put right.
        save(&runs.project, "{ \"tree\": ");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(runs.logged(), "plays one\nclosed\nplays two\n");
        save(&runs.project, TREE);
        runs.waits_for("plays one\nclosed\nplays two\nclosed\nplays two\n");
        runs.stop.send(Event::Stop).unwrap();
        runs.thread.join().unwrap();
        let logged = std::fs::read_to_string(&runs.log).unwrap();
        assert!(logged.ends_with("plays two\nclosed\n"));
        std::fs::remove_dir_all(runs.home).unwrap();
    }

    #[test]
    fn several_players_start_again_together_and_the_last_to_leave_ends_it() {
        let runs = Runs::new("several", 3);
        runs.waits_for_players(&[1, 2, 3]);
        assert_eq!(runs.logged(), "serves one\n");
        // One who closes their window has left, and the others play on.
        std::fs::write(runs.of(2, "leave"), "").unwrap();
        runs.waits_for_players(&[1, 3]);
        save(&runs.script, "two");
        runs.waits_for("serves one\nended\nserves two\n");
        runs.waits_for_players(&[1, 2, 3]);
        for (player, left) in [(1, &[2, 3][..]), (3, &[2]), (2, &[])] {
            assert!(!runs.thread.is_finished());
            std::fs::write(runs.of(player, "leave"), "").unwrap();
            runs.waits_for_players(left);
        }
        runs.thread.join().unwrap();
        let logged = std::fs::read_to_string(&runs.log).unwrap();
        assert_eq!(logged, "serves one\nended\nserves two\nended\n");
        std::fs::remove_dir_all(runs.home).unwrap();
    }

    #[test]
    fn the_link_tells_what_any_of_several_players_finds_until_all_start_again() {
        let runs = Runs::new("linked", 2);
        // The servers' stay when the players come, and what all find is there once.
        runs.waits_for_errors("one", &[1, 2, 5, 9]);
        save(&runs.script, "two");
        runs.waits_for_errors("two", &[1, 2, 5, 9]);
        runs.stop.send(Event::Restart).unwrap();
        runs.waits_for("serves one\nended\nserves two\nended\nserves two\n");
        runs.waits_for_errors("two", &[1, 2, 5, 9]);
        runs.stop.send(Event::Stop).unwrap();
        runs.thread.join().unwrap();
        std::fs::remove_dir_all(runs.home).unwrap();
    }
}
