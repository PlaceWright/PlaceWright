//! Playing the place that is open. The dev runner plays a copy of it, as it is here, in a
//! program of its own: see `placewright-cli dev`. While it does, the tree here is the running
//! game's, and the place is set aside as it was. Stop shows the place again, and what was done
//! to the game is gone with the game, but for what was kept in the project.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use placewright_core::{DataModel, InstanceId, Value};
use placewright_native::files::private_folder;
use placewright_native::trust::Trusted;
use placewright_place::Unions;
use placewright_project::{typescript_of, Copied, Copying};
use placewright_running::{Line, Listens, Origin, Watching};
use placewright_view::FlyCamera;

use crate::commands::{now, outermost};
use crate::document::Document;
use crate::explorer::Explorer;
use crate::output::Level;
use crate::selection::Selection;
use crate::state::{Question, State};

/// What the step is called that keeps something in the project.
const KEEP: &str = "Keep in project";

/// How long a turn reads or takes in changes at the most, as a picture waits for it.
const SLICE: Duration = Duration::from_millis(3);

/// How often a game that is being played is looked at, in seconds.
const LOOK_EVERY: f64 = 0.03;

/// How many lines the game may be ahead with what it prints, and how many a turn takes in.
/// Of a game that prints faster the rest is left out.
const AHEAD: usize = 2000;
const LINES: usize = 200;

/// How long a game has to end by itself.
const ENDS_IN: Duration = Duration::from_secs(10);

/// How a game is played from here.
#[derive(Clone, Debug, Default)]
pub struct Plays {
    /// `placewright-cli`, where it is not the one beside this program.
    pub program: Option<PathBuf>,
    /// What is handed on to the game's player.
    pub options: Vec<String>,
    /// Nobody is to see its window, nor hear it.
    pub hidden: bool,
}

/// A game on its way to being played, or played.
pub(crate) struct Playing {
    at: At,
    /// Its tree, once that has come, is the document. This keeps it as the game's is.
    watching: Option<Watching>,
    /// A tree that has not all come.
    coming: Option<(Watching, Document)>,
    /// The place as it is edited, while the game's tree is shown.
    aside: Option<Aside>,
    /// The states of the game's tree in which something was kept in the project, and those in
    /// which that was taken back.
    kept: Vec<u64>,
    unkept: Vec<u64>,
}

enum At {
    /// The place is being copied, and is to stay as it is. With what `dev` is told of trust.
    Copying(Copying, Option<&'static str>),
    Starting(Receiver<Result<Game, String>>),
    Running(Game),
}

/// The editor as it was before the game's tree was shown.
struct Aside {
    document: Document,
    selection: Selection,
    explorer: Explorer,
    camera: FlyCamera,
    flown: bool,
}

/// Where something in the running game came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    /// It is this one of the place.
    Place(InstanceId),
    /// This line of a script made it, or what it is in. The script is by its name in the tree,
    /// and by its file if that is found.
    Script {
        name: String,
        line: usize,
        file: Option<Rc<Path>>,
    },
    /// Somebody did, here, as the game ran.
    Hand,
    Engine,
}

/// The program that runs the game. Dropping it ends that, which is waited for.
struct Game {
    child: Child,
    /// It runs until this is closed, as it is too if the editor ends in any way.
    input: Option<ChildStdin>,
    said: Receiver<Said>,
    listens: Listens,
    /// After the others, as the program reads what is in it.
    _folder: Folder,
}

struct Said {
    words: String,
    is_error: bool,
}

/// A folder that this user alone may look into, for as long as it is needed.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Folder, String> {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("placewright-play-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        // One of an earlier process of this number.
        let _ = std::fs::remove_dir_all(&path);
        private_folder(&path)
            .map_err(|why| format!("`{}` cannot be made: {why}", path.display()))?;
        Ok(Folder(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        drop(self.input.take());
        let asked = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) {
            if asked.elapsed() > ENDS_IN {
                let _ = self.child.kill();
                let _ = self.child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The games that are ending, each on a thread of its own. Dropping it waits for them.
#[derive(Default)]
pub(crate) struct Endings(Vec<JoinHandle<()>>);

impl Endings {
    fn add(&mut self, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
        self.0.retain(|thread| !thread.is_finished());
        let thread = std::thread::Builder::new().name("game".to_owned());
        let thread = thread.spawn(work).map_err(|why| why.to_string())?;
        self.0.push(thread);
        Ok(())
    }
}

impl Drop for Endings {
    fn drop(&mut self) {
        for thread in self.0.drain(..) {
            let _ = thread.join();
        }
    }
}

/// What it takes to start a game, on a thread of its own.
struct Start {
    plays: Plays,
    /// The project's file, or the place where it is of none.
    from: PathBuf,
    trust: Option<&'static str>,
    copied: Copied,
    unions: Arc<Unions>,
}

/// What makes the programs that play, in our own source.
const MAKES: &str = "`cargo build -p placewright-cli -p placewright-inspect`";

impl Start {
    fn start(self) -> Result<Game, String> {
        let folder = Folder::new()?;
        let (tree, link) = (folder.0.join("tree"), folder.0.join("link"));
        placewright_native::files::write(&tree, &self.copied.bytes(&self.unions))?;
        let listens = Listens::open(&link)?;
        let program = match self.plays.program {
            Some(program) => program,
            None => {
                let this = std::env::current_exe().map_err(|why| why.to_string())?;
                let name = format!("placewright-cli{}", std::env::consts::EXE_SUFFIX);
                this.with_file_name(name)
            }
        };
        let mut command = Command::new(&program);
        command.arg("dev").arg(&self.from).arg("--tree").arg(&tree);
        command.arg("--until-input-ends").args(self.trust);
        command.arg("--").arg("--editor").arg(&link);
        if self.plays.hidden {
            command.arg("--hidden");
        }
        command.args(&self.plays.options);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // The editor has no console, and none is to be opened for it.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|why| {
            // As after `cargo run`, which makes the editor alone.
            let fix = match why.kind() == std::io::ErrorKind::NotFound {
                true => format!(". In PlaceWright's source, {MAKES} makes it"),
                false => String::new(),
            };
            format!("{} cannot be started: {why}{fix}", program.display())
        })?;
        let (says, said) = mpsc::sync_channel(AHEAD);
        let input = child.stdin.take();
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let game = Game {
            child,
            input,
            said,
            listens,
            _folder: folder,
        };
        let (out, err) = (out.ok_or("it has no output")?, err.ok_or("it has none")?);
        hear(out, false, says.clone())?;
        hear(err, true, says)?;
        Ok(game)
    }
}

/// Reads what a program prints, on a thread of its own, until it ends.
fn hear(
    from: impl Read + Send + 'static,
    is_error: bool,
    says: SyncSender<Said>,
) -> Result<(), String> {
    let read = move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while matches!(from.read_until(b'\n', &mut line), Ok(1..)) {
            let words = String::from_utf8_lossy(&line).trim_end().to_owned();
            line.clear();
            // What there is no room for is left out: the game does not wait for it to be read.
            if let Err(mpsc::TrySendError::Disconnected(_)) =
                says.try_send(Said { words, is_error })
            {
                break;
            }
        }
        // The rest is read all the same, as the game would else wait for that.
        let _ = std::io::copy(&mut from, &mut std::io::sink());
    };
    let thread = std::thread::Builder::new().name("game's output".to_owned());
    thread.spawn(read).map(drop).map_err(|why| why.to_string())
}

/// How bad a line is that the game or the dev runner printed.
fn level_of(said: &Said) -> Level {
    let before =
        |word: &str| said.words.starts_with(word) || said.words.contains(&format!(": {word}"));
    match said.is_error {
        true if before("error: ") => Level::Error,
        true if before("warning: ") => Level::Warning,
        _ => Level::Plain,
    }
}

impl Playing {
    /// The place that is set aside while the game's tree is shown.
    pub(crate) fn edited(&self) -> Option<&Document> {
        self.aside.as_ref().map(|aside| &aside.document)
    }

    /// Goes on with it. Gives whether it is still to go on.
    fn turn(&mut self, state: &mut State) -> Result<bool, String> {
        let began = Instant::now();
        let more = || began.elapsed() < SLICE;
        match &mut self.at {
            At::Copying(copying, trust) => {
                let Some(document) = &state.document else {
                    return Ok(false);
                };
                let source = |id| document.source(id);
                let Some(copied) = copying.go_on(document.model(), source, more)? else {
                    return Ok(true);
                };
                let start = Start {
                    plays: state.plays.clone(),
                    from: document.game().unwrap_or(document.path()).to_owned(),
                    trust: *trust,
                    copied,
                    unions: Arc::clone(document.unions()),
                };
                let (started, starting) = mpsc::channel();
                state.endings.add(move || {
                    // One that was stopped meanwhile ends here.
                    drop(started.send(start.start()));
                })?;
                self.at = At::Starting(starting);
            }
            At::Starting(starting) => match starting.try_recv() {
                Ok(game) => self.at = At::Running(game?),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Err("it was not started".to_owned()),
            },
            At::Running(game) => {
                for _ in 0..LINES {
                    match game.said.try_recv() {
                        Ok(said) => state.output.say(level_of(&said), said.words),
                        Err(TryRecvError::Empty) => break,
                        // All that it had to say was heard.
                        Err(TryRecvError::Disconnected) => {
                            let ended = game.child.try_wait().map_err(|why| why.to_string())?;
                            match ended {
                                Some(how) if how.success() => return Ok(false),
                                Some(_) => return Err("it ended, for what is said above".into()),
                                None => break,
                            }
                        }
                    }
                }
                if let Some(line) = game.listens.take() {
                    self.meet(state, line);
                }
                self.watch(state, more);
            }
        }
        Ok(true)
    }

    /// Takes up with a game that has started, the first time or again.
    fn meet(&mut self, state: &State, line: Line) {
        let edited = self.aside.as_ref().map(|aside| &aside.document);
        let Some(edited) = edited.or(state.document.as_ref()) else {
            return;
        };
        let model = DataModel::new(edited.model().class_db().clone());
        let watching = Watching::new(line, &model);
        self.coming = Some((watching, edited.played(model)));
    }

    /// Takes in what the running game tells.
    fn watch(&mut self, state: &mut State, more: impl Fn() -> bool) {
        if let Some((watching, document)) = &mut self.coming {
            let turned = watching.turn(document.drawn(), &more);
            for why in turned.refused {
                state.output.say(Level::Warning, why);
            }
            if watching.is_ready() {
                if let Some((watching, document)) = self.coming.take() {
                    self.show(state, watching, document);
                }
            } else if watching.is_gone() {
                self.coming = None;
            }
            return;
        }
        let Some((watching, document)) = self.watching.as_mut().zip(state.document.as_mut()) else {
            return;
        };
        let turned = watching.turn(document.drawn(), more);
        if turned.changed {
            document.changed_outside(turned.names);
        }
        for why in turned.refused {
            state.output.say(Level::Warning, why);
        }
        if turned.names {
            state.keep_selection();
        }
    }

    /// Shows a game's tree, with the same things selected and folded open.
    fn show(&mut self, state: &mut State, watching: Watching, document: Document) {
        let there = watching.of_place();
        let (before, is_first) = (self.watching.take(), self.aside.is_none());
        let same = |id: InstanceId| {
            let number = match &before {
                Some(before) => match before.origin(id)? {
                    Origin::Place(number) => *number,
                    _ => return None,
                },
                None if is_first => id.number() as u64,
                None => return None,
            };
            there.get(&number).copied()
        };
        state.end_typing(false);
        state.finish();
        let selected = state.selection.ids().iter().copied().filter_map(same);
        let selected: Vec<InstanceId> = selected.collect();
        let explorer = state.explorer.of_other(same);
        let selection = std::mem::take(&mut state.selection);
        state.forget_place();
        let edited = state.document.replace(document);
        let explorer = std::mem::replace(&mut state.explorer, explorer);
        if let Some(document) = edited.filter(|_| is_first) {
            self.aside = Some(Aside {
                document,
                selection,
                explorer,
                camera: state.camera.clone(),
                flown: state.flown,
            });
        }
        state.selection.set(selected);
        self.watching = Some(watching);
        (self.kept, self.unkept) = Default::default();
    }

    /// Where an instance of the game came from.
    fn made(&self, model: &DataModel, id: InstanceId) -> Made {
        let Some(watching) = &self.watching else {
            return Made::Engine;
        };
        match watching.origin(id) {
            Some(Origin::Place(number)) => match InstanceId::of_number(*number as f64) {
                Some(id) => Made::Place(id),
                None => Made::Engine,
            },
            Some(Origin::Script(name, line)) => {
                let script = named(model, model.root(), name);
                let origin = script.and_then(|script| watching.origin(script));
                let text = match (origin, &self.aside) {
                    (Some(Origin::Place(number)), Some(aside)) => {
                        let id = InstanceId::of_number(*number as f64);
                        let source = id.and_then(|id| aside.document.source(id));
                        source.and_then(|source| source.of("Source"))
                    }
                    _ => None,
                };
                Made::Script {
                    name: name.clone(),
                    line: *line,
                    file: text.map(|text| text.file),
                }
            }
            Some(Origin::Hand) => Made::Hand,
            None => Made::Engine,
        }
    }

    /// What would be kept of what is selected and all that is in it, or why nothing can be:
    /// each property of the place by the name it is stored under, with what it is to be.
    fn to_keep(
        &self,
        played: &Document,
        selected: &[InstanceId],
    ) -> Result<Vec<(InstanceId, Rc<str>, Value)>, String> {
        let (Some(watching), Some(aside)) = (&self.watching, &self.aside) else {
            return Err("The game has not started yet".to_owned());
        };
        let (edited, model) = (&aside.document, played.model());
        if let Some(why) = edited.only_looked_at() {
            return Err(why.to_owned());
        }
        let name = |id: InstanceId| model.name(id).unwrap_or_default();
        let selected = outermost(model, selected);
        for id in &selected {
            if !matches!(watching.origin(*id), Some(Origin::Place(_))) {
                let name = name(*id);
                return Err(format!(
                    "{name} was made as the game ran, and has no file to be kept in"
                ));
            }
        }
        let of_place = |id: InstanceId| match watching.origin(id) {
            Some(Origin::Place(number)) => InstanceId::of_number(*number as f64),
            _ => None,
        };
        let is_in = |id: &InstanceId| {
            let within = |of: &InstanceId| id == of || model.is_descendant_of(*id, *of) == Ok(true);
            selected.iter().any(within)
        };
        let mut all = Vec::new();
        for id in watching.changed_by_hand().filter(is_in) {
            let Some(own) = of_place(id) else { continue };
            for (stored, value) in watching.by_hand(id) {
                let first = played.history().first().property(id, stored);
                // It was taken back.
                if first == Some(Some(value)) {
                    continue;
                }
                let value = match value {
                    Value::Instance(Some(to)) => match of_place(*to) {
                        Some(to) => Value::Instance(Some(to)),
                        None => {
                            return Err(format!(
                                "{} of {} is {}, which is in the running game alone",
                                stored,
                                name(id),
                                name(*to)
                            ))
                        }
                    },
                    value => value.clone(),
                };
                if !edited.model().contains(own) {
                    return Err(format!("{} is not in the project any more", name(id)));
                }
                if now(edited.model(), own, stored).as_ref() == Some(&value) {
                    continue;
                }
                if edited.is_code(own) {
                    return Err(format!("{} is code, which is changed in VS Code", name(id)));
                }
                all.push((own, stored.clone(), value));
            }
        }
        // In the same order each time.
        all.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        match all.is_empty() {
            true => Err("Nothing in it was changed here as the game ran".to_owned()),
            false => Ok(all),
        }
    }
}

/// The instance that has this name in the tree, as an error has it: `Workspace.Door.Script`.
fn named(model: &DataModel, parent: InstanceId, name: &str) -> Option<InstanceId> {
    let children = model.children(parent).unwrap_or_default();
    children.into_iter().find_map(|child| {
        let own = model.name(child).ok()?;
        let rest = name.strip_prefix(&*own)?;
        match rest.strip_prefix('.') {
            Some(rest) => named(model, child, rest),
            None => rest.is_empty().then_some(child),
        }
    })
}

impl State {
    /// Whether a game is played, or on its way to be.
    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Whether the tree shown is that of the running game.
    pub fn shows_game(&self) -> bool {
        let playing = self.playing.as_ref();
        playing.is_some_and(|playing| playing.aside.is_some())
    }

    /// The place as it is edited and saved, whether or not the tree shown is that.
    pub fn edited(&self) -> Option<&Document> {
        let aside = self.playing.as_ref().and_then(Playing::edited);
        aside.or(self.document.as_ref())
    }

    pub(crate) fn edited_mut(&mut self) -> Option<&mut Document> {
        let aside = self.playing.as_mut().and_then(|it| it.aside.as_mut());
        let aside = aside.map(|aside| &mut aside.document);
        aside.or(self.document.as_mut())
    }

    /// Whether the place can be changed for what playing it does: not while it is copied, and
    /// a game that is gone hears of nothing.
    pub(crate) fn playing_lets_change(&self) -> bool {
        let Some(playing) = &self.playing else {
            return true;
        };
        let gone = playing.watching.as_ref().is_some_and(Watching::is_gone);
        !gone && !matches!(playing.at, At::Copying(..))
    }

    /// Whether the place that is open can be played now.
    pub fn can_play(&self) -> bool {
        let document = self.document.as_ref().filter(|_| !self.is_playing());
        document.is_some_and(|document| document.alone().is_some())
    }

    /// Plays the place as it is here, saved or not. Where that runs a program out of the
    /// project's folder, the person is asked first whether they trust it.
    pub fn play(&mut self) {
        if !self.can_play() {
            return;
        }
        self.end_typing(false);
        self.call_off();
        self.finish();
        let Some(alone) = self.document.as_ref().and_then(Document::alone) else {
            return;
        };
        let trusts = || Trusted::of_user().is_some_and(|known| known.has(&alone.folder));
        if typescript_of(alone).is_none() || trusts() {
            return self.start_playing(None);
        }
        self.question = Some(Question {
            heading: "Do you trust this folder?".to_owned(),
            words: "This game is made with roblox-ts. To compile it, a program out of its own \
                    folder is run, which can do anything on this computer."
                .to_owned(),
            list: vec![alone.folder.display().to_string()],
            failed: None,
            answers: vec![
                (
                    "Trust it and play".to_owned(),
                    Rc::new(|state| state.start_playing(Some("--trust"))),
                ),
                (
                    "Play as last compiled".to_owned(),
                    Rc::new(|state| state.start_playing(Some("--no-compile"))),
                ),
            ],
        });
    }

    fn start_playing(&mut self, trust: Option<&'static str>) {
        let Some(document) = self.document.as_ref().filter(|_| self.can_play()) else {
            return;
        };
        let copying = Copying::new(document.model(), document.path());
        let words = format!("playing {}", document.title());
        self.output.say(Level::Plain, words);
        self.playing = Some(Playing {
            at: At::Copying(copying, trust),
            watching: None,
            coming: None,
            aside: None,
            kept: Vec::new(),
            unkept: Vec::new(),
        });
    }

    /// Ends the game, and shows the place as it was before.
    pub fn stop(&mut self) {
        if let Some(playing) = self.playing.take() {
            self.end(playing);
            self.output.say(Level::Plain, "stopped");
        }
    }

    fn end(&mut self, playing: Playing) {
        let Playing { at, aside, .. } = playing;
        if let Some(aside) = aside {
            self.end_typing(true);
            self.forget_place();
            self.document = Some(aside.document);
            self.selection = aside.selection;
            self.explorer = aside.explorer;
            self.camera = aside.camera;
            self.flown = aside.flown;
            self.keep_selection();
        }
        if let At::Running(game) = at {
            // A game takes a moment to end. With no thread to be had it is waited for here.
            let _ = self.endings.add(move || drop(game));
        }
    }

    /// Goes on with the game that is played, if one is.
    pub(crate) fn play_turn(&mut self) {
        let Some(mut playing) = self.playing.take() else {
            return;
        };
        match playing.turn(self) {
            Ok(true) => self.playing = Some(playing),
            Ok(false) => {
                self.end(playing);
                self.output.say(Level::Plain, "the game has ended");
            }
            Err(why) => {
                self.end(playing);
                let words = format!("the game is not played: {why}");
                self.output.say(Level::Error, words);
            }
        }
    }

    /// How long the editor may rest before it looks at the game again, in seconds.
    pub(crate) fn play_rests(&self) -> Option<f64> {
        let playing = self.playing.as_ref()?;
        Some(match playing.at {
            At::Copying(..) => 0.0,
            _ => LOOK_EVERY,
        })
    }

    /// Where an instance of the running game came from. `None` while the tree shown is the
    /// place's own.
    pub fn made(&self, id: InstanceId) -> Option<Made> {
        let playing = self.playing.as_ref().filter(|it| it.aside.is_some())?;
        Some(playing.made(self.document.as_ref()?.model(), id))
    }

    /// Why nothing of what is selected can be kept in the project, if that is so.
    pub fn cannot_keep(&self) -> Option<String> {
        let (Some(playing), Some(document)) = (&self.playing, &self.document) else {
            return Some("No game is played".to_owned());
        };
        playing.to_keep(document, self.selection.ids()).err()
    }

    /// Gives the place what a person gave what is selected, and what is in it, in the running
    /// game. It is one step of the place's, and is saved as any other.
    pub fn keep_in_project(&mut self) {
        let (Some(playing), Some(played)) = (&mut self.playing, &self.document) else {
            return;
        };
        let all = match playing.to_keep(played, self.selection.ids()) {
            Ok(all) => all,
            Err(why) => return self.output.say(Level::Warning, format!("{KEEP}: {why}")),
        };
        let Some(aside) = &mut playing.aside else {
            return;
        };
        let edited = &mut aside.document;
        edited.begin(KEEP, aside.selection.ids());
        let done = edited.edit(|edit| {
            for (id, stored, value) in all {
                match &*stored {
                    "Name" => edit.set(id, "Name", value)?,
                    _ => edit.put_back(id, &stored, Some(value))?,
                }
            }
            Ok(())
        });
        match done {
            Ok(()) => {
                edited.finish();
                playing.kept.push(played.history().state());
                playing.unkept.clear();
            }
            Err(why) => {
                edited.cancel();
                self.output.say(Level::Error, format!("{KEEP}: {why}"));
            }
        }
    }

    /// Whether what would be taken back next is what was kept in the project, or with `redo`
    /// what would be done again.
    fn is_kept_next(&self, redo: bool) -> bool {
        let (Some(playing), Some(played)) = (&self.playing, &self.document) else {
            return false;
        };
        let states = if redo { &playing.unkept } else { &playing.kept };
        !played.history().is_open() && states.last() == Some(&played.history().state())
    }

    /// What would be taken back next, or with `redo` done again.
    pub fn next_step(&self, redo: bool) -> Option<&str> {
        let document = match self.is_kept_next(redo) {
            true => self.edited(),
            false => self.document.as_ref(),
        };
        let history = document?.history();
        match redo {
            true => history.redo_name(),
            false => history.undo_name(),
        }
    }

    /// Takes back what was kept in the project, or keeps it again, if that is next. Returns
    /// whether it was.
    pub(crate) fn step_kept(&mut self, redo: bool) -> bool {
        if !self.is_kept_next(redo) {
            return false;
        }
        if let Some(Playing {
            aside: Some(aside),
            kept,
            unkept,
            ..
        }) = &mut self.playing
        {
            let edited = &mut aside.document;
            match redo {
                true => {
                    edited.redo();
                    kept.extend(unkept.pop());
                }
                false => {
                    edited.undo(aside.selection.ids());
                    unkept.extend(kept.pop());
                }
            }
        }
        true
    }
}
