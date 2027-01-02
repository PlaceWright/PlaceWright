//! The link: how another program of the same person's, our VS Code extension, hears how a
//! game that `dev` plays is getting on, and has it started again or stopped.
//!
//! It is a connection on this computer alone. `.placewright/link.json` in the game's folder
//! says its port and a secret made for this run, and whoever connects says the secret first.
//! Then each side writes a line of JSON at a time: this one all that there is to know, again
//! at each change, and the other what it wants done. A code editor that stops scripts at a
//! line, and the programs that play the game, speak through [`super::debug`] besides.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use placewright_native::files;
use placewright_project::Problem;
use serde_json::{json, Value};

use super::debug::Relay;
use super::names::Names;
use super::{say, Event};
use crate::CliError;

const FILE: &str = "link.json";

/// Grows when what is said over the link is no longer what it was.
const VERSION: u32 = 2;

/// How long somebody who connects may take to say the secret, and how much they may say.
const SECRET_WITHIN: Duration = Duration::from_secs(5);
const LONGEST_SECRET: u64 = 1024;

/// How long a line may be of somebody who is let in: what a stopped script holds is long.
const LONGEST_LINE: u64 = 16 << 20;

/// How long changes are gathered for, so that a game with an error a frame sends no line for
/// each.
const GATHERED: Duration = Duration::from_millis(50);

/// How many problems are kept. A game with more is not helped by the rest.
const MOST: usize = 200;

/// Who found a problem. Each one's go together, when it looks again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    /// The reading of the project's files.
    Project,
    Compiler,
    /// A script that ran.
    Script,
}

/// How bad a problem in the project's files is.
#[derive(Clone, Copy)]
pub(super) enum Severity {
    Error,
    Warning,
}

impl Severity {
    fn word(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }
}

struct Now {
    game: &'static str,
    problems: Vec<(By, Value)>,
    /// Goes up at each change.
    count: u64,
}

struct Shared {
    now: Mutex<Now>,
    changed: Condvar,
    secret: String,
    hello: Value,
    debug: Relay,
}

/// What is told over the link. Where there is none, telling it does nothing.
#[derive(Clone, Default)]
pub(super) struct Link(Option<Arc<Shared>>);

/// The file that says where the link is, which goes when this does.
pub(super) struct Listed(PathBuf);

impl Listed {
    pub fn file(&self) -> &Path {
        &self.0
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Opens the link of the game whose project file is `game`. Without one the game is played
/// all the same, so what goes wrong is said and no more.
pub(super) fn open(game: &Path, events: &Sender<Event>) -> (Link, Option<Listed>) {
    match listen(game, events.clone()) {
        Ok((link, listed)) => (link, Some(listed)),
        Err(why) => {
            say(&format!(
                "note: a code editor cannot follow this game: {why}"
            ));
            (Link::default(), None)
        }
    }
}

fn listen(game: &Path, events: Sender<Event>) -> Result<(Link, Listed), String> {
    let game = placewright_project::whole(game);
    let folder = files::own_folder(game.parent().unwrap_or(Path::new("")))?;
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(|why| format!("there is no randomness: {why}"))?;
    let secret: String = secret.iter().map(|byte| format!("{byte:02x}")).collect();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|why| why.to_string())?;
    let port = listener.local_addr().map_err(|why| why.to_string())?.port();

    // Written beside and given its name whole, in the place of one that an earlier run left.
    let file = folder.join(FILE);
    let beside = folder.join(format!("link-{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&beside);
    let text = json!({ "version": VERSION, "port": port, "secret": secret }).to_string();
    files::write_secret(&beside, text.as_bytes())
        .and_then(|()| std::fs::rename(&beside, &file))
        .map_err(|why| files::cannot_write(&file, &why))?;

    let shared = Arc::new(Shared {
        now: Mutex::new(Now {
            game: "waiting",
            problems: Vec::new(),
            count: 0,
        }),
        changed: Condvar::new(),
        secret,
        hello: json!({ "event": "hello", "version": VERSION, "project": game }),
        debug: Relay::default(),
    });
    let link = Link(Some(shared.clone()));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (shared, events) = (shared.clone(), events.clone());
            std::thread::spawn(move || {
                // One that goes away, or is not let in, is no matter of the game's.
                let _ = serve(&shared, stream, &events);
            });
        }
    });
    Ok((link, Listed(file)))
}

/// Whether two texts are the same, in a time that does not tell how much of them is.
fn is_same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

/// The reading end of a connection that says the secret within its time, or nothing. The time
/// is set on that end and taken off it: on Windows each end has one of its own.
fn let_in(stream: &TcpStream, secret: &str) -> std::io::Result<Option<BufReader<TcpStream>>> {
    let mut reads = BufReader::new(stream.try_clone()?);
    reads.get_ref().set_read_timeout(Some(SECRET_WITHIN))?;
    let mut line = String::new();
    reads.by_ref().take(LONGEST_SECRET).read_line(&mut line)?;
    // A page in a browser can connect too, and is stopped here: it cannot read the file.
    if !is_same(line.trim_end().as_bytes(), secret.as_bytes()) {
        return Ok(None);
    }
    reads.get_ref().set_read_timeout(None)?;
    Ok(Some(reads))
}

fn serve(shared: &Arc<Shared>, stream: TcpStream, events: &Sender<Event>) -> std::io::Result<()> {
    let Some(mut reads) = let_in(&stream, &shared.secret)? else {
        return Ok(());
    };
    let stream = Arc::new(Mutex::new(stream));
    let (tells, to) = (shared.clone(), stream.clone());
    std::thread::spawn(move || tell(&tells, &to));
    // What is for this one alone, which nobody who sends it waits for.
    let (sends, sent) = mpsc::channel::<Value>();
    std::thread::spawn(move || {
        for what in sent {
            if write(&stream, &format!("{what}\n")).is_err() {
                return;
            }
        }
    });
    let member = shared.debug.member(sends);
    let mut line = String::new();
    loop {
        line.clear();
        if reads.by_ref().take(LONGEST_LINE).read_line(&mut line)? == 0 {
            return Ok(());
        }
        let wants: Value = serde_json::from_str(&line).unwrap_or_default();
        let event = match wants["do"].as_str() {
            Some("restart") => Event::Restart,
            Some("stop") => Event::Stop,
            _ => {
                member.says(&wants);
                continue;
            }
        };
        if events.send(event).is_err() {
            return Ok(());
        }
    }
}

/// Writes a line whole, as others write to the same one.
fn write(stream: &Mutex<TcpStream>, line: &str) -> std::io::Result<()> {
    let mut stream = stream.lock().unwrap_or_else(PoisonError::into_inner);
    stream.write_all(line.as_bytes())
}

/// Writes how things are, and again whenever that changes, until nobody reads it.
fn tell(shared: &Shared, stream: &Mutex<TcpStream>) {
    let mut line = format!("{}\n", shared.hello);
    let mut told = None;
    while write(stream, &line).is_ok() {
        if told.is_some() {
            std::thread::sleep(GATHERED);
        }
        let mut now = shared.now();
        while told == Some(now.count) {
            let woken = shared.changed.wait(now);
            now = woken.unwrap_or_else(PoisonError::into_inner);
        }
        told = Some(now.count);
        let problems: Vec<&Value> = now.problems.iter().map(|(_, problem)| problem).collect();
        line = format!(
            "{}\n",
            json!({ "event": "state", "game": now.game, "problems": problems })
        );
    }
}

impl Shared {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Link {
    fn change(&self, change: impl FnOnce(&mut Now)) {
        if let Some(shared) = &self.0 {
            let mut now = shared.now();
            change(&mut now);
            now.count += 1;
            shared.changed.notify_all();
        }
    }

    /// What stops scripts at a line for a code editor.
    pub fn debug(&self) -> Option<&Relay> {
        self.0.as_ref().map(|shared| &shared.debug)
    }

    /// How the game is getting on, and its problems.
    #[cfg(test)]
    pub fn told(&self) -> (&'static str, Vec<Value>) {
        let now = self.0.as_ref().unwrap().now();
        let problems = now.problems.iter().map(|(_, it)| it.clone());
        (now.game, problems.collect())
    }

    /// The game runs from now on, and nothing is wrong with this run of it yet.
    pub fn playing(&self) {
        self.change(|now| now.game = "playing");
    }

    /// No game runs until something is saved.
    pub fn waiting(&self) {
        self.change(|now| now.game = "waiting");
    }

    /// Forgets what this one found before.
    pub fn clear(&self, by: By) {
        self.change(|now| now.problems.retain(|(its, _)| *its != by));
    }

    fn add(&self, by: By, problem: Value) {
        self.change(|now| {
            let problem = (by, problem);
            if now.problems.len() < MOST && !now.problems.contains(&problem) {
                now.problems.push(problem);
            }
        });
    }

    /// What is wrong in the project's files, in the place of what was.
    pub fn project<'p>(&self, problems: impl Iterator<Item = &'p (Severity, Problem)>) {
        self.clear(By::Project);
        for (severity, problem) in problems {
            self.project_problem(*severity, problem);
        }
    }

    fn project_problem(&self, severity: Severity, problem: &Problem) {
        let message = format!("{}. {}.", problem.what, problem.fix);
        self.add(
            By::Project,
            json!({
                "severity": severity.word(),
                "file": problem.file,
                "line": problem.line,
                "message": message,
            }),
        );
    }

    /// Why the place cannot be opened.
    pub fn not_opened(&self, problem: Problem) -> CliError {
        self.clear(By::Project);
        self.project_problem(Severity::Error, &problem);
        CliError::failed(problem.to_string())
    }

    /// Why the game's own file is not understood. Its words name the line, where there is one.
    pub fn not_read(&self, file: &Path, why: CliError) -> CliError {
        self.clear(By::Project);
        self.add(
            By::Project,
            json!({
                "severity": "error",
                "file": placewright_project::whole(file),
                "message": why.to_string(),
            }),
        );
        why
    }

    /// A line of the compiler's, as `src/a.ts:16:7 - error TS2322: words`, with the folder it
    /// runs in.
    pub fn compiler(&self, folder: &Path, line: &str) {
        let Some((file, line, column, severity, message)) = compilers(line) else {
            return;
        };
        self.add(
            By::Compiler,
            json!({
                "severity": severity,
                "file": folder.join(file),
                "line": line,
                "column": column,
                "message": message,
            }),
        );
    }
}

fn compilers(line: &str) -> Option<(&str, usize, usize, &'static str, &str)> {
    let (place, words) = line.trim_end().split_once(" - ")?;
    let (severity, message) = match words.split_once(' ')? {
        ("error", message) => ("error", message),
        ("warning", message) => ("warning", message),
        _ => return None,
    };
    let (place, column) = place.rsplit_once(':')?;
    let (file, line) = place.rsplit_once(':')?;
    Some((
        file,
        line.parse().ok()?,
        column.parse().ok()?,
        severity,
        message,
    ))
}

/// Finds the errors of scripts in what a player writes to standard error.
pub(super) struct Errors {
    link: Link,
    /// An error whose own words say no place, until the line of its traceback that does.
    placeless: Option<String>,
}

impl Errors {
    pub fn to(link: Link) -> Errors {
        Errors {
            link,
            placeless: None,
        }
    }

    /// Takes a line, as the player wrote it.
    pub fn hear(&mut self, names: &Names, line: &str) {
        let line = line.trim_end();
        let (message, trace) = match line.strip_prefix("error: ") {
            Some(message) => (message, None),
            None if line.starts_with('\t') => match self.placeless.take() {
                Some(message) => (line, Some(message)),
                None => return,
            },
            None => {
                if line.starts_with("warning: ") {
                    self.placeless = None;
                }
                return;
            }
        };
        let Some(found) = names.first(message) else {
            self.placeless = trace.or_else(|| Some(message.to_owned()));
            return;
        };
        self.placeless = None;
        let message = trace.unwrap_or_else(|| {
            // What its place is, its reader is shown by where it is.
            let at_start = found.at.start == 0;
            let rest = message[found.at.end..].strip_prefix(": ");
            rest.filter(|_| at_start).unwrap_or(message).to_owned()
        });
        self.link.add(
            By::Script,
            json!({
                "severity": "error",
                "file": found.file,
                "line": found.line,
                "message": message,
                "compiled": found.compiled.map(|(file, line)| json!({ "file": file, "line": line })),
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use super::*;

    struct Game {
        folder: PathBuf,
        link: Link,
        listed: Option<Listed>,
        happens: Receiver<Event>,
    }

    fn game(name: &str) -> Game {
        let name = format!("placewright-link-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let (events, happens) = mpsc::channel();
        let (link, listed) = open(&folder.join("placewright.toml"), &events);
        Game {
            folder,
            link,
            listed,
            happens,
        }
    }

    impl Game {
        fn file(&self) -> PathBuf {
            self.folder.join(files::OWN_FOLDER).join(FILE)
        }

        /// Connects, and says this or the secret first.
        fn connect(&self, says: Option<&str>) -> BufReader<TcpStream> {
            let file: Value = serde_json::from_slice(&std::fs::read(self.file()).unwrap()).unwrap();
            let port = file["port"].as_u64().unwrap() as u16;
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            let first = says.unwrap_or(file["secret"].as_str().unwrap());
            stream.write_all(format!("{first}\n").as_bytes()).unwrap();
            BufReader::new(stream)
        }
    }

    fn next(from: &mut BufReader<TcpStream>) -> Value {
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_default()
    }

    #[test]
    fn who_has_the_secret_hears_all_and_is_heard() {
        let mut game = game("heard");
        game.link.playing();
        let mut client = game.connect(None);
        assert_eq!(next(&mut client)["event"], "hello");
        assert_eq!(next(&mut client)["game"], "playing");
        game.link
            .compiler(Path::new("/g"), "src/a b.ts:16:7 - error TS2322: No.\r\n");
        let problem = &next(&mut client)["problems"][0];
        assert_eq!(problem["line"], 16);
        assert_eq!(problem["message"], "TS2322: No.");
        let stream = client.get_mut();
        stream
            .write_all(b"what\n{\"do\":\"wat\"}\n{\"do\":\"restart\"}\n{\"do\":\"stop\"}\n")
            .unwrap();
        assert!(matches!(game.happens.recv().unwrap(), Event::Restart));
        assert!(matches!(game.happens.recv().unwrap(), Event::Stop));
        // Git keeps nothing of it, and the file goes with the game.
        let ignore = game.folder.join(files::OWN_FOLDER).join(".gitignore");
        assert_eq!(std::fs::read(ignore).unwrap(), b"*\n");
        game.listed = None;
        assert!(!game.file().exists());
        std::fs::remove_dir_all(&game.folder).unwrap();
    }

    #[test]
    fn an_editor_and_a_player_speak_to_each_other_of_breakpoints() {
        let game = game("breaks");
        let names = Arc::new(Names::for_tests());
        game.link.debug().unwrap().plays(&names);
        let says = |who: &mut BufReader<TcpStream>, what: Value| {
            let line = format!("{what}\n");
            who.get_mut().write_all(line.as_bytes()).unwrap();
        };
        // How the game is comes between, in no order.
        let hears = |who: &mut BufReader<TcpStream>, is: &dyn Fn(&Value) -> bool| loop {
            let said = next(who);
            assert!(!said.is_null(), "the link has ended");
            if is(&said) {
                return said;
            }
        };
        let mut editor = game.connect(None);
        says(&mut editor, json!({ "do": "debug" }));
        hears(&mut editor, &|it| it["event"] == "debugging");
        // Longer than who has no secret may say.
        let condition = "x".repeat(5000);
        let set =
            json!({ "id": 1, "file": "/g/Main.server.luau", "line": 2, "condition": condition });
        says(
            &mut editor,
            json!({ "do": "breakpoints", "breakpoints": [set] }),
        );
        let mut player = game.connect(None);
        says(&mut player, json!({ "do": "plays" }));
        let told = hears(&mut player, &|it| {
            it["do"] == "breakpoints" && it["breakpoints"][0]["id"] == 1
        });
        assert_eq!(told["breakpoints"][0]["condition"], condition);
        says(
            &mut player,
            json!({ "event": "side", "side": 1, "name": "Server" }),
        );
        let side = hears(&mut editor, &|it| it["event"] == "side");
        says(&mut editor, json!({ "do": "pause", "side": side["side"] }));
        assert_eq!(hears(&mut player, &|it| it["do"] == "pause")["side"], 1);
        drop(editor);
        hears(&mut player, &|it| it["do"] == "go");
        std::fs::remove_dir_all(&game.folder).unwrap();
    }

    #[test]
    fn who_has_not_is_told_nothing() {
        let game = game("refused");
        for says in ["", "POST / HTTP/1.1", &"0".repeat(64)] {
            let mut client = game.connect(Some(says));
            let _ = client.get_mut().write_all(b"{\"do\":\"stop\"}\n");
            let mut all = Vec::new();
            // It may end by being reset, as what it said was not read.
            let _ = client.read_to_end(&mut all);
            assert!(all.is_empty(), "{says}");
        }
        assert!(game.happens.try_recv().is_err());
        std::fs::remove_dir_all(&game.folder).unwrap();
    }

    #[test]
    fn who_is_let_in_may_be_silent_for_as_long_as_they_like() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.write_all(b"secret\n").unwrap();
        let (stream, _) = listener.accept().unwrap();
        let reads = let_in(&stream, "secret").unwrap().unwrap();
        assert_eq!(reads.get_ref().read_timeout().unwrap(), None);
    }

    fn problems(link: &Link) -> Vec<Value> {
        link.told().1
    }

    #[test]
    fn an_error_is_kept_once_with_its_place_from_its_words_or_its_traceback() {
        let game = game("errors");
        let names = Names::for_tests();
        let mut errors = Errors::to(game.link.clone());
        for line in [
            "warning: ServerScriptService.Main:1: no error\n",
            "error: ServerScriptService.Main:3: attempt to index nil\n",
            "stack traceback:\n",
            "\tServerScriptService.Main:3\n",
            "error: ServerScriptService.Main:3: attempt to index nil\r\n",
            "error: a table\n",
            "stack traceback:\n",
            "\tServerScriptService.Main:9 function go\n",
            "\tServerScriptService.Main:10\n",
            "error: with no place\n",
            "warning: more\n",
            "\tServerScriptService.Main:12\n",
        ] {
            errors.hear(&names, line);
        }
        let found: Vec<(Value, Value)> = problems(&game.link)
            .into_iter()
            .map(|it| (it["line"].clone(), it["message"].clone()))
            .collect();
        let wanted = [
            (json!(3), json!("attempt to index nil")),
            (json!(9), json!("a table")),
        ];
        assert_eq!(found, wanted);
        game.link.clear(By::Script);
        assert!(problems(&game.link).is_empty());
        std::fs::remove_dir_all(&game.folder).unwrap();
    }

    #[test]
    fn a_line_of_the_compilers_that_is_no_error_is_passed_over() {
        for line in [
            "",
            "Found 1 error. Watching",
            "a - b",
            "a:1:x - error no",
            "a:1:2 - note no",
        ] {
            assert_eq!(compilers(line), None, "{line}");
        }
    }
}
