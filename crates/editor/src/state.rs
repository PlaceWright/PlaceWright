//! What the editor is doing, apart from how it is drawn. What the tools in the
//! [lists](crate::registry) are given, to read and to change.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use egui::{Color32, Pos2};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_render::Camera;
use placewright_view::FlyCamera;

use crate::assets::Assets;
use crate::building::Clipboard;
use crate::commands::{self, Edit};
use crate::document::{self, name_of, Document};
use crate::explorer::Explorer;
use crate::making::{self, Making};
use crate::output::{Level, Output};
use crate::pick::{self, Surfaces};
use crate::playing::{Endings, Playing, Plays};
use crate::properties::{Kind, Property};
use crate::registry::{Action, Panel};
use crate::saving::{Saved, Unsaved};
use crate::selection::{Pick, Selection};
use crate::settings::{PanelPrefers, Preferences};
use crate::steady::Steady;
use crate::theme::{Theme, Use};
use crate::themes::Themes;
use crate::view::Shown;

/// Where the camera starts in a place saved with none: above the ground near the middle,
/// looking at it.
const START: [f32; 3] = [0.0, 14.0, 28.0];

/// The nearest the camera comes to what it is brought to look at, in studs across.
const LEAST_BALL: f32 = 1.5;

/// Something only the window can do, which whoever draws the editor is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The system's dialog to choose a project's folder, to open it.
    ChooseProject,
    /// The one to choose a place file, to make a project of it.
    ChoosePlace,
    /// The one to choose files to add to the project's assets.
    ChooseAssets,
    /// The one to choose where the place is [exported](State::export) to, by its name.
    ChooseExport(String),
    /// The one to choose a folder for what is being [made](State::making).
    ChooseFolder,
    /// A folder shown in the system's file manager.
    ShowFolder(PathBuf),
    /// A file of code opened in VS Code, at a line if one is meant.
    ShowCode(PathBuf, Option<usize>),
    Quit,
}

/// Something the person is asked, over the window. It can always be cancelled.
pub struct Question {
    pub heading: String,
    pub words: String,
    /// What it is about, a line for each.
    pub list: Vec<String>,
    /// Why what was answered before could not be done.
    pub failed: Option<String>,
    /// The answers, the one most wanted first, with what each does.
    pub answers: Vec<(String, Answer)>,
}

pub type Answer = Rc<dyn Fn(&mut State)>;

/// What the place that is open is let go of for.
#[derive(Clone)]
enum Leave {
    Close,
    Quit,
    Open(Opening),
}

/// A place on its way to being open.
#[derive(Clone)]
struct Opening {
    name: String,
    does: Opens,
    /// Whether the window has said so: reading a place stops it from being drawn.
    told: bool,
}

/// The list of every class, and what one of them is put in.
#[derive(Clone, Debug, Default)]
pub struct Inserting {
    /// What a class is looked for by.
    pub typed: String,
    /// What it is put in, if not in what is selected or aimed at.
    pub into: Option<InstanceId>,
    /// The corner of the window's that the list hangs from. Without one it is in the middle.
    pub at: Option<Pos2>,
    /// Whether it was drawn, so that the click that opened it does not close it.
    pub(crate) drawn: bool,
}

/// What is read, and what is done first.
#[derive(Clone)]
enum Opens {
    /// A project, or what one is to be made of once that was asked.
    Given(PathBuf),
    /// A place as it is, to look at.
    Look(PathBuf),
    Made(Making),
    /// The place file of a project, which is first made a folder there.
    BroughtIn {
        game: PathBuf,
        place: PathBuf,
    },
    /// A place of a project, of which nothing more is asked.
    Place {
        game: PathBuf,
        place: PathBuf,
        /// What its files could not take the last time, to be put back.
        more: Option<Rc<Unsaved>>,
    },
    /// Another place of the project that is open.
    Other {
        game: PathBuf,
        place: PathBuf,
    },
    /// The place that is open, whose files were changed beneath it.
    Again {
        game: PathBuf,
        place: PathBuf,
    },
}

/// The part under the pointer, and for where the pointer and the camera were it is that.
struct Over {
    pointer: Pos2,
    camera: Camera,
    /// The place and how it was changed, and how many surfaces had come.
    place: (u64, u64, u64),
    part: Option<InstanceId>,
}

/// What is being typed in a box. It is taken once the person is done with the box, whatever
/// is then selected.
pub struct Typing {
    pub(crate) id: egui::Id,
    pub(crate) text: String,
    /// What was in the box before.
    pub(crate) was: String,
    pub(crate) then: Typed,
}

/// Does what was typed.
pub type Typed = Rc<dyn Fn(&mut State, &str)>;

/// What is picked next goes to a property and is not selected.
#[derive(Clone)]
pub struct Picking {
    pub ids: Vec<InstanceId>,
    pub property: String,
    /// The class it has to be of, if one is named.
    pub class: Option<String>,
}

pub struct State {
    pub document: Option<Document>,
    pub selection: Selection,
    pub explorer: Explorer,
    /// The free camera the world is seen from.
    pub camera: FlyCamera,
    /// Whether the camera was ever moved: until then the view says how.
    pub flown: bool,
    /// What the names of the properties listed are to hold.
    pub property_filter: String,
    /// The attribute being added, by its name and which of the types it is to be of.
    pub new_attribute: (String, usize),
    pub new_tag: String,
    pub output: Output,
    /// The project's assets, and what is being done with them.
    pub assets: Assets,
    pub themes: Themes,
    pub preferences: Preferences,
    /// The view's tool in use, by its id.
    pub tool: String,
    /// The tab shown on each side, by the panel's id, where there are several.
    pub tabs: Vec<String>,
    /// The panel that is to be shown in front of the others of its side, by its id.
    pub(crate) wanted_panel: Option<String>,
    /// Where the world is in the window, as it was last laid out.
    pub shown: Option<Shown>,
    /// What the view's picture says of where its surfaces are.
    pub surfaces: Surfaces,
    pub(crate) typing: Option<Typing>,
    pub picking: Option<Picking>,
    /// What was copied, to be pasted.
    pub clipboard: Option<Clipboard>,
    /// The words the computer's clipboard is given: the names of what was copied.
    pub(crate) copied: Option<String>,
    /// The list of classes to insert one of, while it is open.
    pub inserting: Option<Inserting>,
    /// The places of the project that is open, by name, and the file of each.
    pub places: Vec<(String, PathBuf)>,
    /// Where the camera was in each place that was open, for when it is again.
    cameras: HashMap<PathBuf, (Camera, bool)>,
    /// Whether the window of preferences is open.
    pub preferring: bool,
    /// Which group of them is in front, by its id.
    pub preferring_group: String,
    /// Where in the window something new is put down, if not in the middle of the view.
    pub aimed: Option<Pos2>,
    /// What a tool keeps while the pointer holds something. It is gone when the pointer lets
    /// go, or what was done is called off.
    pub held: Option<Box<dyn Any>>,
    /// Whether the camera is being turned or moved sideways by the mouse, for which the window
    /// holds the cursor where it is.
    pub(crate) looking: bool,
    /// Whether the window does hold it. Then the camera goes by the mouse's own movement.
    pub(crate) cursor_held: bool,
    pub(crate) steady: Steady,
    over: Option<Over>,
    opening: Option<Opening>,
    /// The project being made, while the person is asked how.
    pub making: Option<Making>,
    /// Why the last one was not made.
    pub(crate) making_failed: Option<String>,
    /// What the person is asked.
    pub question: Option<Question>,
    /// Whether a dialog of the system's was asked for and is not closed. It may be seconds
    /// before it is there, so the window says so.
    pub choosing: bool,
    /// The game that is played, which shows its tree in the place's stead.
    pub(crate) playing: Option<Playing>,
    /// Whether the properties of what is selected are changed here, as it was last found, and
    /// what it was found for.
    settable: (bool, Option<[u64; 4]>),
    /// How games are played.
    pub plays: Plays,
    pub(crate) endings: Endings,
    asks: VecDeque<Ask>,
    actions: VecDeque<String>,
    /// Whether the computer is set to dark.
    dark: bool,
}

/// The way down to an instance from the root: for each step its name and how many of the
/// same name come before it.
fn way_to(model: &DataModel, id: InstanceId) -> Option<Vec<(String, usize)>> {
    let (mut way, mut at) = (Vec::new(), id);
    while at != model.root() {
        let (parent, name) = (model.parent(at).ok()??, model.name(at).ok()?);
        let all = model.children(parent).ok()?;
        let before = all.iter().take_while(|other| **other != at);
        let is_same = |other: &&InstanceId| model.name(**other).is_ok_and(|it| it == name);
        let same = before.filter(is_same).count();
        way.push((name.to_string(), same));
        at = parent;
    }
    way.reverse();
    Some(way)
}

fn at_way(model: &DataModel, way: &[(String, usize)]) -> Option<InstanceId> {
    way.iter().try_fold(model.root(), |at, (name, nth)| {
        let children = model.children(at).ok()?.into_iter();
        let named = |id: &InstanceId| model.name(*id).is_ok_and(|it| *it == **name);
        children.filter(named).nth(*nth)
    })
}

impl State {
    pub fn new(preferences: Preferences, themes: Themes) -> State {
        let mut camera = FlyCamera::looking_at(START, [0.0; 3]);
        camera.set_speed(preferences.camera_speed);
        State {
            document: None,
            selection: Selection::default(),
            explorer: Explorer::default(),
            camera,
            flown: false,
            property_filter: String::new(),
            new_attribute: Default::default(),
            new_tag: String::new(),
            output: Output::default(),
            assets: Assets::default(),
            themes,
            preferences,
            tool: String::new(),
            tabs: Vec::new(),
            wanted_panel: None,
            shown: None,
            surfaces: Surfaces::default(),
            typing: None,
            picking: None,
            clipboard: None,
            copied: None,
            inserting: None,
            places: Vec::new(),
            cameras: HashMap::new(),
            preferring: false,
            preferring_group: String::new(),
            aimed: None,
            held: None,
            looking: false,
            cursor_held: false,
            steady: Steady::default(),
            over: None,
            opening: None,
            making: None,
            making_failed: None,
            question: None,
            choosing: false,
            playing: None,
            settable: (true, None),
            plays: Plays::default(),
            endings: Endings::default(),
            asks: VecDeque::new(),
            actions: VecDeque::new(),
            dark: false,
        }
    }

    /// The theme in use.
    pub fn theme(&self) -> &Theme {
        self.themes.chosen(&self.preferences, self.dark)
    }

    /// A colour of the theme in use.
    pub fn colour(&self, of: Use) -> Color32 {
        self.theme().get(of)
    }

    /// Hears whether the computer is set to dark.
    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    /// Wants something opened, in place of what is. A project is read once the window has said
    /// that it is being; of anything else a project can be made, which is asked about first.
    pub fn open(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.start_opening(name_of(&path), Opens::Given(path));
    }

    /// Wants a place opened as it is, with no question asked and no project round it: for a
    /// check that runs by itself. What is changed in it is not saved.
    pub fn look(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.start_opening(name_of(&path), Opens::Look(path));
    }

    /// Makes a project the way that was chosen, and opens it.
    pub fn make(&mut self, making: Making) {
        self.start_opening(making.name(), Opens::Made(making));
    }

    /// Asks where a new project is to be.
    pub fn start_new(&mut self) {
        self.making = Some(Making::New { to: None });
        self.making_failed = None;
    }

    /// Makes a folder in the project of the place file that is open, and opens that.
    pub fn bring_in(&mut self) {
        let Some(document) = self.document.as_ref().filter(|it| it.can_be_brought_in()) else {
            return;
        };
        if let Some(game) = document.game() {
            let does = Opens::BroughtIn {
                game: game.to_owned(),
                place: document.path().to_owned(),
            };
            self.start_opening(document.name(), does);
        }
    }

    fn start_opening(&mut self, name: String, does: Opens) {
        self.making = None;
        self.making_failed = None;
        let told = false;
        self.leave(Leave::Open(Opening { name, does, told }));
    }

    /// Lets go of the place that is open and goes on, once its changes are saved or the
    /// person does without them.
    fn leave(&mut self, then: Leave) {
        self.end_typing(false);
        self.finish();
        let is_saved = |state: &State| state.edited().is_none_or(Document::is_saved);
        if !is_saved(self) && self.preferences.auto_save {
            self.save();
        }
        if is_saved(self) {
            return self.go_on(then);
        }
        self.ask_to_save(then);
    }

    fn ask_to_save(&mut self, then: Leave) {
        let Some(document) = self.edited() else {
            return self.go_on(then);
        };
        let name = document.name();
        let refused = document.refused().to_vec();
        let (one, other) = (then.clone(), then);
        let save = move |state: &mut State| match state.save() {
            true => state.go_on(one.clone()),
            false => state.ask_to_save(one.clone()),
        };
        let leave = move |state: &mut State| {
            if let Some(document) = state.edited_mut() {
                document.forget_changes();
            }
            state.go_on(other.clone());
        };
        let (heading, words, save_words, leave_words) = match refused.is_empty() {
            true => (
                format!("Save the changes to {name}?"),
                "What was changed is not in the project's files yet.",
                "Save",
                "Do not save",
            ),
            false => (
                format!("Some changes to {name} cannot be saved"),
                "These would be lost:",
                "Try again",
                "Do without them",
            ),
        };
        self.question = Some(Question {
            heading,
            words: words.to_owned(),
            list: refused,
            failed: None,
            answers: vec![
                (save_words.to_owned(), Rc::new(save)),
                (leave_words.to_owned(), Rc::new(leave)),
            ],
        });
    }

    fn go_on(&mut self, then: Leave) {
        self.stop();
        match then {
            Leave::Close => self.let_go(),
            Leave::Quit => self.ask(Ask::Quit),
            Leave::Open(opening) => self.opening = Some(opening),
        }
    }

    /// Wants the editor closed.
    pub fn quit(&mut self) {
        if !self.waits_to_quit() {
            self.leave(Leave::Quit);
        }
    }

    /// Writes what was changed to the project's files. Returns whether all of it is there.
    pub fn save(&mut self) -> bool {
        self.finish();
        let Some(document) = self.edited_mut() else {
            return true;
        };
        let done = document.save();
        self.say_saved(done);
        self.edited().is_none_or(Document::is_saved)
    }

    /// Saves because the person wants it, and says what was written.
    pub fn save_now(&mut self) {
        self.finish();
        if let Some(document) = self.edited_mut() {
            let mut done = document.save();
            let count = match done.files.len() {
                1 => "saved 1 file".to_owned(),
                count => format!("saved {count} files"),
            };
            let words = match done.refused.is_empty() {
                true => count,
                false => format!("{count}, and not all that was changed"),
            };
            self.output.say(Level::Plain, words);
            // Who asks is told again.
            done.news = std::mem::take(&mut done.refused);
            self.say_saved(done);
        }
    }

    /// Saves what was changed if that is due.
    pub(crate) fn save_if_due(&mut self, now: f64) {
        let auto = self.preferences.auto_save;
        let document = self.edited_mut();
        if let Some(done) = document.and_then(|document| document.save_if_due(auto, now)) {
            self.say_saved(done);
        }
    }

    fn say_saved(&mut self, done: Saved) {
        for why in done.news {
            self.output.say(Level::Warning, format!("not saved: {why}"));
        }
    }

    /// What is being opened, for the window to say. It is read after this.
    pub(crate) fn tell_opening(&mut self) -> Option<String> {
        let opening = self.opening.as_mut()?;
        opening.told = true;
        Some(opening.name.clone())
    }

    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    /// Reads what is to be opened, once the window has said so.
    pub(crate) fn finish_opening(&mut self) {
        let Some(opening) = self.opening.take_if(|opening| opening.told) else {
            return;
        };
        let whole = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        match opening.does {
            Opens::Look(path) => drop(self.read(None, &whole(&path))),
            Opens::Given(path) => match making::opens(&whole(&path)) {
                Ok(making::Opens::Place { game, place }) => self.recover(game, place),
                Ok(making::Opens::Asks(making)) => self.making = Some(making),
                Err(why) => {
                    self.preferences.recent.retain(|other| *other != path);
                    self.output.say(Level::Error, why);
                }
            },
            Opens::Place { game, place, more } => {
                if self.read(Some(&game), &place) {
                    self.put_back(more);
                }
            }
            Opens::Other { game, place } => self.recover(game, place),
            Opens::Again { game, place } => self.finish_reading_again(&game, &place),
            Opens::Made(making) => match making.make() {
                Ok(made) => {
                    self.read(Some(&made.game), &made.place);
                    self.say_notes(made.notes);
                }
                Err(why) => {
                    self.output.say(Level::Error, &why);
                    self.making_failed = Some(why);
                    self.making = Some(making);
                }
            },
            Opens::BroughtIn { game, place } => {
                let classes = placewright_classdata::class_db();
                match placewright_project::game::bring_in(&game, &place, &classes) {
                    Ok((folder, notes)) => {
                        self.read(Some(&game), &folder);
                        self.say_notes(notes);
                    }
                    Err(why) => self.output.say(Level::Error, why.to_string()),
                }
            }
        }
    }

    /// Reads a place of a project, or asks first what to do with changes to it that were
    /// never saved.
    fn recover(&mut self, game: PathBuf, place: PathBuf) {
        match Unsaved::of(&game, &place) {
            Ok(None) => drop(self.read(Some(&game), &place)),
            Ok(Some(unsaved)) => self.ask_to_recover(game, place, Rc::new(unsaved), None),
            Err(why) => {
                self.read(Some(&game), &place);
                self.output.say(Level::Error, why);
            }
        }
    }

    fn ask_to_recover(
        &mut self,
        game: PathBuf,
        place: PathBuf,
        unsaved: Rc<Unsaved>,
        failed: Option<String>,
    ) {
        let name = name_of(&place);
        let root = game.parent().unwrap_or(Path::new(""));
        let list = unsaved.files().into_iter().map(|file| {
            let file = file.strip_prefix(root).unwrap_or(file);
            file.display().to_string()
        });
        let list: Vec<String> = list.collect();
        let does = |more| Opens::Place {
            game: game.clone(),
            place: place.clone(),
            more,
        };
        let (with, without) = (does(Some(unsaved.clone())), does(None));
        let has_more = unsaved.has_more();
        let (called, other) = (name.clone(), unsaved.clone());
        let save = move |state: &mut State| match unsaved.save() {
            Ok(()) => state.start_opening(called.clone(), with.clone()),
            Err(why) => {
                state.ask_to_recover(game.clone(), place.clone(), unsaved.clone(), Some(why));
            }
        };
        let called = name.clone();
        let leave = move |state: &mut State| {
            if let Err(why) = other.forget() {
                state.output.say(Level::Error, why);
            }
            state.start_opening(called.clone(), without.clone());
        };
        let words = match (has_more, list.is_empty()) {
            (false, _) => "They can be put into the project's files:",
            (true, true) => "The project's files cannot take them, but they can be made again.",
            (true, false) => {
                "They can be made again, in the project's files as far as those can take them:"
            }
        };
        self.question = Some(Question {
            heading: format!("Changes to {name} were not saved"),
            words: format!("The editor ended before they were. {words}"),
            list,
            failed,
            answers: vec![
                ("Put them back".to_owned(), Rc::new(save)),
                ("Do without them".to_owned(), Rc::new(leave)),
            ],
        });
    }

    /// Makes the changes again that the files of a place could not take.
    fn put_back(&mut self, more: Option<Rc<Unsaved>>) {
        let Some(unsaved) = more.filter(|unsaved| unsaved.has_more()) else {
            return;
        };
        // A script's text may be among them, whose file had another by then.
        let code = |state: &mut State, does| {
            if let Some(document) = &mut state.document {
                document.change_code(does);
            }
        };
        code(self, true);
        let done = self.edit("Put back changes", |edit| unsaved.put_into(edit));
        code(self, false);
        for why in done.into_iter().flatten() {
            let words = format!("not put back: {why}");
            self.output.say(Level::Warning, words);
        }
        let is_same = self.document.as_ref().is_none_or(Document::is_saved);
        if is_same {
            if let Err(why) = unsaved.forget() {
                self.output.say(Level::Error, why);
            }
        }
    }

    /// Reads the place that is open again, as its files were changed beneath it. The camera
    /// and what is selected stay, and what was done before cannot be undone any more.
    pub(crate) fn read_again(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        if let Some(game) = document.game() {
            let does = Opens::Again {
                game: game.to_owned(),
                place: document.path().to_owned(),
            };
            self.start_opening(document.name(), does);
        }
    }

    fn finish_reading_again(&mut self, game: &Path, place: &Path) {
        let selected: Vec<_> = match &self.document {
            Some(document) => {
                let ids = self.selection.ids().iter();
                ids.filter_map(|id| way_to(document.model(), *id)).collect()
            }
            None => Vec::new(),
        };
        let (camera, flown) = (self.camera.camera(), self.flown);
        match document::open(place, Some(game)) {
            Ok((document, _)) => {
                self.show(document);
                self.camera = FlyCamera::from_camera(&camera);
                self.camera.set_speed(self.preferences.camera_speed);
                self.flown = flown;
                if let Some(document) = &self.document {
                    let model = document.model();
                    let found = selected.iter().filter_map(|way| at_way(model, way));
                    self.selection.set(found);
                }
                self.reveal_selected();
            }
            Err(why) => self.output.say(Level::Error, why),
        }
    }

    fn say_notes(&mut self, notes: Vec<String>) {
        for note in notes {
            self.output.say(Level::Plain, note);
        }
    }

    /// Reads a place, of a project if it is of one, and shows it.
    fn read(&mut self, game: Option<&Path>, place: &Path) -> bool {
        let project = game.and_then(Path::parent);
        match document::open(place, game) {
            Ok((document, warnings)) => {
                if self.document.is_some() {
                    // What was said of the last place is not said of this one.
                    self.output.clear();
                }
                let name = place.display();
                self.output.say(Level::Plain, format!("opened {name}"));
                for warning in warnings {
                    self.output.say(Level::Warning, warning);
                }
                if let Some(project) = project {
                    self.preferences.opened(project);
                }
                if let Some(last) = &self.document {
                    let was = (self.camera.camera(), self.flown);
                    self.cameras.insert(last.path().to_owned(), was);
                }
                self.show(document);
                if let Some((camera, flown)) = self.cameras.get(place).copied() {
                    self.camera = FlyCamera::from_camera(&camera);
                    self.camera.set_speed(self.preferences.camera_speed);
                    self.flown = flown;
                }
                true
            }
            Err(error) => {
                // One that is open is still there, whatever one of its places is.
                let is_open = self.document.as_ref().is_some_and(|it| it.game() == game);
                if !is_open {
                    let recent = &mut self.preferences.recent;
                    recent.retain(|other| Some(other.as_path()) != project);
                }
                self.output.say(Level::Error, error);
                false
            }
        }
    }

    /// Shows a place that is open.
    pub fn show(&mut self, document: Document) {
        self.camera = match placewright_scene::camera(document.model()) {
            Some(saved) => FlyCamera::from_camera(&saved),
            None => FlyCamera::looking_at(START, [0.0; 3]),
        };
        self.camera.set_speed(self.preferences.camera_speed);
        self.forget_place();
        self.explorer.start(&document);
        self.document = Some(document);
        self.find_places();
    }

    /// Looks which places the project has, which its file may say anew at any time.
    pub fn find_places(&mut self) {
        let game = self.edited().and_then(Document::game);
        let Some(game) = game else {
            return self.places.clear();
        };
        // One that cannot be read now has the places it had.
        if let Ok(game) = placewright_project::game(game) {
            let places = game.places.into_iter();
            self.places = places.map(|it| (it.alone.name, it.alone.place)).collect();
        }
    }

    /// Opens another place of the project, once the changes to this one are saved.
    pub fn switch_place(&mut self, place: &Path) {
        let game = self.edited().and_then(Document::game);
        let Some(game) = game.filter(|_| !self.is_place(place)) else {
            return;
        };
        let does = Opens::Other {
            game: game.to_owned(),
            place: place.to_owned(),
        };
        self.start_opening(name_of(place), does);
    }

    /// Whether this is the place that is open.
    pub fn is_place(&self, place: &Path) -> bool {
        let whole = |path: &Path| {
            let file = placewright_project::project_file(path);
            std::path::absolute(&file).unwrap_or(file)
        };
        let open = self.edited();
        open.is_some_and(|open| whole(open.path()) == whole(place))
    }

    /// Wants the place that is open let go of.
    pub fn close(&mut self) {
        self.leave(Leave::Close);
    }

    fn let_go(&mut self) {
        self.document = None;
        self.places.clear();
        self.forget_place();
        self.explorer = Explorer::default();
        self.shown = None;
    }

    /// Lets go of what was of the place that was open.
    pub(crate) fn forget_place(&mut self) {
        self.selection.clear();
        self.surfaces = Surfaces::default();
        self.typing = None;
        self.picking = None;
        self.inserting = None;
        self.assets.giving = None;
        self.held = None;
        self.over = None;
    }

    /// Whether there is a place open that can be changed.
    pub fn can_change(&self) -> bool {
        let document = self.document.as_ref();
        let can = document.is_some_and(|document| document.only_looked_at().is_none());
        can && self.playing_lets_change()
    }

    /// Finds whether the properties of what is selected are changed here. Those of code are
    /// not, but in the running game.
    pub(crate) fn find_settable(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let selected = self.selection.revision();
        // One that was new has a file once it is saved.
        let saved = document.is_saved().into();
        let of = Some([document.serial(), document.model().moves(), selected, saved]);
        if self.settable.1 != of {
            let code = self.selection.ids().iter().any(|id| document.is_code(*id));
            self.settable = (!code, of);
        }
    }

    /// Whether the properties of what is selected can be changed.
    pub fn can_set(&self) -> bool {
        self.can_change() && self.settable.0
    }

    /// Changes the place. All that is done is one step to take back, called `name`, or part of
    /// the step that was [begun](Self::begin). If it fails nothing is changed, and the output
    /// says why.
    pub fn edit<R>(
        &mut self,
        name: &str,
        does: impl FnOnce(&mut Edit<'_>) -> Result<R, String>,
    ) -> Option<R> {
        let alone = self.document.as_ref()?.history().is_open();
        if !alone && !self.begin(name) {
            return None;
        }
        let document = self.document.as_mut()?;
        let done = document.edit(does);
        if !alone {
            match &done {
                Ok(_) => drop(document.finish()),
                Err(_) => drop(document.cancel()),
            }
        }
        self.keep_selection();
        match done {
            Ok(done) => Some(done),
            Err(why) => {
                self.output.say(Level::Error, format!("{name}: {why}"));
                None
            }
        }
    }

    /// Ends the typing in a box: what was typed there is done, or `called_off` is not.
    pub(crate) fn end_typing(&mut self, called_off: bool) {
        self.explorer.naming = None;
        if let Some(typing) = self.typing.take() {
            if !called_off && typing.text != typing.was {
                (typing.then)(self, &typing.text);
            }
        }
    }

    /// Whether something is being typed that is not taken yet.
    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }

    /// Calls off what is being done: the list of classes or the preferences, what the pointer holds, or the
    /// property that waits for an instance. Returns whether there was anything.
    pub fn call_off(&mut self) -> bool {
        if self.inserting.take().is_some() || std::mem::take(&mut self.preferring) {
            return true;
        }
        let carried = !std::mem::take(&mut self.explorer.carried).is_empty();
        let held = self.held.take().is_some();
        if self.is_changing() {
            self.cancel();
            return true;
        }
        let waited = self.picking.take().is_some() | self.assets.giving.take().is_some();
        waited || held || carried
    }

    /// Starts a step that all edits are part of until it is [finished](Self::finish) or
    /// [called off](Self::cancel), or the pointer lets go. Says why if the place cannot be
    /// changed.
    pub fn begin(&mut self, name: &str) -> bool {
        if !self.playing_lets_change() {
            let words = format!("{name}: wait for the game to start");
            self.output.say(Level::Warning, words);
            return false;
        }
        let Some(document) = &mut self.document else {
            return false;
        };
        if let Some(why) = document.only_looked_at() {
            self.output.say(Level::Warning, why);
            return false;
        }
        document.begin(name, self.selection.ids());
        true
    }

    /// Does the step that was begun anew: what was done in it so far is taken back first. A
    /// drag goes from where things were at its start each time, so that it ends just where
    /// it would have in one go.
    pub fn edit_anew<R>(
        &mut self,
        name: &str,
        does: impl FnOnce(&mut Edit<'_>) -> Result<R, String>,
    ) -> Option<R> {
        if let Some(document) = &mut self.document {
            document.start_over();
        }
        self.edit(name, does)
    }

    /// Ends the step that was begun.
    pub fn finish(&mut self) {
        if let Some(document) = &mut self.document {
            document.finish();
        }
    }

    /// Takes back all that was done in the step that was begun.
    pub fn cancel(&mut self) {
        self.held = None;
        if let Some(selected) = self.document.as_mut().and_then(Document::cancel) {
            self.selection.set(selected);
            self.keep_selection();
        }
    }

    /// What is selected, without what is in another that is too.
    pub fn outermost_selected(&self) -> Vec<InstanceId> {
        let model = self.document.as_ref().map(Document::model);
        model.map_or_else(Vec::new, |model| {
            commands::outermost(model, self.selection.ids())
        })
    }

    /// Whether a step was begun and is not finished.
    pub fn is_changing(&self) -> bool {
        let document = self.document.as_ref();
        document.is_some_and(|document| document.history().is_open())
    }

    pub fn undo(&mut self) {
        if !self.playing_lets_change() || self.step_kept(false) {
            return;
        }
        let selected = self.selection.ids().to_vec();
        let undone = self.document.as_mut().and_then(|d| d.undo(&selected));
        self.select_again(undone);
    }

    pub fn redo(&mut self) {
        if !self.playing_lets_change() || self.step_kept(true) {
            return;
        }
        let redone = self.document.as_mut().and_then(Document::redo);
        self.select_again(redone);
    }

    fn select_again(&mut self, done: Option<(String, Vec<InstanceId>)>) {
        if let Some((_, selected)) = done {
            self.selection.set(selected);
            self.keep_selection();
            self.reveal_selected();
        }
    }

    /// Selects nothing that is in the place no more.
    pub(crate) fn keep_selection(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let (model, root) = (document.model(), document.model().root());
        let there = |id: &InstanceId| model.is_descendant_of(*id, root) == Ok(true);
        if !self.selection.ids().iter().all(there) {
            let left: Vec<_> = self.selection.ids().iter().copied().filter(there).collect();
            self.selection.set(left);
        }
    }

    /// Gives a property of these instances a value.
    pub fn set_property(&mut self, ids: &[InstanceId], property: &Property, value: &Value) {
        let name = format!("Change {}", property.name);
        self.edit(&name, |edit| {
            for id in ids {
                // One deleted while its value was being typed has no use for it.
                if !edit.model().contains(*id) {
                    continue;
                }
                match property.kind {
                    Kind::Property => edit.set(*id, &property.name, value.clone())?,
                    Kind::Attribute => edit.set_attribute(*id, &property.name, Some(value))?,
                    Kind::Tags => edit.add_tag(*id, &property.name)?,
                }
            }
            Ok(())
        });
    }

    /// What was clicked is given to the property that waits for it, if one does.
    fn picked(&mut self, id: InstanceId) -> bool {
        let Some(picking) = self.picking.take() else {
            return false;
        };
        let model = self.document.as_ref().map(Document::model);
        let fits = |class: &String| model.is_some_and(|model| model.is_a(id, class) == Ok(true));
        if let Some(class) = picking.class.as_ref().filter(|class| !fits(class)) {
            let words = format!("{} is to be a {class}", picking.property);
            self.output.say(Level::Error, words);
            return true;
        }
        self.edit(&format!("Change {}", picking.property), |edit| {
            for of in &picking.ids {
                edit.set(*of, &picking.property, id.into())?;
            }
            Ok(())
        });
        true
    }

    /// Selects what was clicked, unless a property waits for it.
    pub fn select(&mut self, id: InstanceId, pick: Pick) {
        if !self.picked(id) {
            self.selection.pick(id, pick);
        }
    }

    /// Selects from the view: what is selected is then to be seen in the explorer.
    pub fn select_in_view(&mut self, id: InstanceId, pick: Pick) {
        self.select(id, pick);
        self.reveal_selected();
    }

    /// Has the explorer show what was selected last.
    pub fn reveal_selected(&mut self) {
        if let (Some(document), Some(id)) = (&self.document, self.selection.last()) {
            self.explorer.reveal(document.model(), id);
        }
    }

    /// Brings the camera to what is selected, looking the way it does.
    pub fn look_at_selected(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        let ids = self.selection.ids().iter();
        let boxes = ids.filter_map(|id| pick::bounds(document.model(), *id));
        let corners: Vec<[f32; 3]> = boxes.flat_map(|b| b.edges()).flatten().collect();
        if corners.is_empty() {
            return;
        }
        let side = |axis: usize| {
            let along = corners.iter().map(|corner| corner[axis]);
            let (least, most) = (
                along.clone().fold(f32::MAX, f32::min),
                along.fold(f32::MIN, f32::max),
            );
            ((least + most) / 2.0, (most - least) / 2.0)
        };
        let sides = [0, 1, 2].map(side);
        let radius = placewright_core::value::vector::length(sides.map(|(_, half)| half));
        self.camera
            .show_ball(sides.map(|(middle, _)| middle), radius.max(LEAST_BALL));
        self.flown = true;
    }

    /// The first part under a point of the window, looked for again only when the point or
    /// the camera is another.
    pub fn part_under(&mut self, shown: &Shown, pointer: Pos2) -> Option<InstanceId> {
        let document = self.document.as_ref()?;
        let place = (document.serial(), document.revision(), self.surfaces.came());
        if let Some(over) = &self.over {
            if (over.pointer, over.camera, over.place) == (pointer, shown.camera, place) {
                return over.part;
            }
        }
        let part = shown
            .ray(pointer)
            .and_then(|ray| pick::part_at(document.model(), &self.surfaces, ray))
            .map(|(part, _)| part);
        self.over = Some(Over {
            pointer,
            camera: shown.camera,
            place,
            part,
        });
        part
    }

    /// How a person has a panel, which is as it is registered until they change it.
    pub fn panel(&self, panel: &Panel) -> PanelPrefers {
        let theirs = self.preferences.panels.get(&panel.id).copied();
        theirs.unwrap_or(PanelPrefers {
            shown: true,
            size: panel.size,
        })
    }

    /// Has a panel shown in front of the others of its side, by its id.
    pub fn show_panel(&mut self, id: &str) {
        self.wanted_panel = Some(id.to_owned());
    }

    pub fn set_panel(&mut self, panel: &Panel, prefers: PanelPrefers) {
        if self.panel(panel) != prefers {
            self.preferences.panels.insert(panel.id.clone(), prefers);
        }
    }

    /// Asks for what only the window can do.
    pub fn ask(&mut self, ask: Ask) {
        self.asks.push_back(ask);
    }

    pub fn take_ask(&mut self) -> Option<Ask> {
        self.asks.pop_front()
    }

    /// Gives the computer's clipboard words.
    pub fn give_clipboard(&mut self, words: Option<String>) {
        self.copied = words.or(self.copied.take());
    }

    /// Whether the window is to hold the cursor where it is and hide it: while the mouse
    /// turns the camera, which would else stop where the screen ends.
    pub fn wants_cursor_held(&self) -> bool {
        self.looking
    }

    /// Hears whether the cursor is held. While it is, the mouse is to be told of by
    /// [`egui::Event::MouseMoved`].
    pub fn set_cursor_held(&mut self, held: bool) {
        self.cursor_held = held;
    }

    /// Has an action done once what is being drawn is, by its id.
    pub fn act(&mut self, id: impl Into<String>) {
        self.actions.push_back(id.into());
    }

    pub(crate) fn take_action(&mut self) -> Option<String> {
        self.actions.pop_front()
    }

    /// Whether an action can be done, and says so of none that is not.
    pub fn can(&self, action: &Action) -> bool {
        (action.can)(self)
    }

    /// What the window is called.
    pub fn title(&self) -> String {
        match &self.document {
            Some(document) => format!("{} - PlaceWright", document.title()),
            None => "PlaceWright".to_owned(),
        }
    }

    /// The path of the place that is open.
    pub fn path(&self) -> Option<&Path> {
        self.document.as_ref().map(Document::path)
    }
}
