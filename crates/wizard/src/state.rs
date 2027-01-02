//! The wizard's state and what it does, with no window: the project in memory, the
//! step shown, and what stops a step from going on. The screens draw this and call
//! its functions; the tests call them directly.
//!
//! Every answer is a field of the project file, kept in a packager [`Project`], and
//! the file is written by [`Project::to_toml`], so a field the wizard does not know
//! is kept when it saves.

mod android;
mod looked;
mod place_ids;
mod play;
mod providers;
mod purchases;
mod setup;
mod store_page;
mod upload;

use std::path::{Path, PathBuf};

use placewright_pack::image::Effort;
use placewright_packager::assets::{id_of_file, Status};
use placewright_packager::outputs::Runtimes;
use placewright_packager::project::{
    self, Compress, GameOptions, Hosting, Logins, PlaceEntry, Project, Saves,
    AGENTS_NEED_COORDINATOR, CLIENT_NEEDS_COORDINATOR, FILE_NAME, MOST_PLAYERS,
};
use placewright_packager::{icon, ids, PlaceReport, Resolution};
use placewright_payments::{providers, Provider};

use crate::assets::{Assets, Services, Typed};
use crate::build::{self, Ended, Report, Running, Said, Track};
use crate::scan::{Looking, Progress, Read, Scanning, ToRead};

use android::Phone;
pub use looked::icon_words;
pub use place_ids::PlaceId;
use place_ids::PlaceIds;
pub use play::{AndroidClient, App, Tick};
pub use providers::sells_on;
use purchases::Shop;
pub use purchases::{LookUp, Sold};
use setup::Setup;
pub use setup::{Stage, Stands};
pub use store_page::Looked;
use store_page::Shelf;
use upload::Uploads;
pub use upload::FIRST as FIRST_PART;

/// How the single-player game is made, if it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standalone {
    /// Not made.
    Off,
    /// The exe with its pack beside it, in a folder and a zip.
    Beside,
    /// One exe with the pack attached.
    Attached,
}

/// Whether an output is made for Windows, and for Linux, from the project's three fields.
fn made_for(made: bool, windows: bool, linux: bool) -> (bool, bool) {
    (made && windows, made && linux)
}

/// The project's three fields for an output made for these platforms, and for `android` if
/// it was. With none, the file says the output is not made and no more.
fn make_for(windows: bool, linux: bool, android: bool) -> (bool, bool, bool) {
    if android {
        return (true, windows, linux);
    }
    (windows || linux, windows || !linux, linux || !windows)
}

/// The wizard's steps, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A new project, or one opened from a file.
    Start,
    /// The place files and the start place.
    Places,
    /// The assets the places name, and the files for them.
    Assets,
    /// What to build, and how the game is hosted.
    Outputs,
    /// The game's name, icon and version, its window and core menu, and where saves go.
    Game,
    /// What the game sells and how its players pay, for a game that sells something.
    Purchases,
    /// What Android and Google need of the developer, for a game made for Android.
    Android,
    /// The build, its log and the packager's report.
    Build,
}

impl Step {
    /// Every step. [`Wizard::steps`] has those of one game.
    pub const ALL: [Step; 8] = [
        Step::Start,
        Step::Places,
        Step::Assets,
        Step::Outputs,
        Step::Game,
        Step::Purchases,
        Step::Android,
        Step::Build,
    ];

    /// The step's title, as its tab and page show it.
    pub fn title(self) -> &'static str {
        match self {
            Step::Start => "Project",
            Step::Places => "Places",
            Step::Assets => "Assets",
            Step::Outputs => "Outputs",
            Step::Game => "Game",
            Step::Purchases => "Purchases",
            Step::Android => "Android",
            Step::Build => "Build",
        }
    }
}

/// What the packager found in one place, in short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceSummary {
    pub instances: usize,
    pub scripts: usize,
    /// Asset references mapped to the engine's own assets.
    pub mapped: usize,
    /// References nothing is needed for, as Studio's fonts.
    pub set_aside: usize,
    /// References nothing stands for.
    pub unresolved: usize,
}

impl PlaceSummary {
    pub fn of(report: &PlaceReport) -> PlaceSummary {
        let count = |want: fn(&Resolution) -> bool| {
            report
                .references
                .iter()
                .filter(|reference| want(&reference.resolution))
                .count()
        };
        PlaceSummary {
            instances: report.instances,
            scripts: report.scripts.len(),
            mapped: count(|r| matches!(r, Resolution::Replaced(_))),
            set_aside: count(|r| matches!(r, Resolution::NotNeeded(_))),
            unresolved: count(|r| matches!(r, Resolution::Unresolved)),
        }
    }
}

/// The last thing the wizard has to say: what it did, or why it could not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Done(String),
    Refused(String),
}

/// Places being read, and what is done with them once they are.
struct Reading {
    /// Reads the places of the project being opened, then those being added.
    scanning: Scanning,
    /// The project file being opened and what it says, if one is.
    opening: Option<(PathBuf, Project)>,
    /// The place files being added.
    adding: Vec<PathBuf>,
    /// The place, by its number, that is read again over another world, or over none.
    over: Option<(usize, Option<PathBuf>)>,
}

/// The wizard: a project in memory and the step shown.
pub struct Wizard {
    project: Project,
    /// Where the project file is, once it is opened or saved.
    saved: Option<PathBuf>,
    /// What the packager found in each place, in the project's order.
    summaries: Vec<PlaceSummary>,
    /// The packager's report of each place, in the project's order.
    reports: Vec<PlaceReport>,
    ids: PlaceIds,
    /// What the places sell.
    shop: Shop,
    setup: Setup,
    /// The payment providers there are to choose from.
    providers: Vec<&'static dyn Provider>,
    /// What the outputs for Android are made with.
    phone: Phone,
    /// What came of sending the game to Google Play.
    uploads: Uploads,
    /// What came of making and sending its page there.
    shelf: Shelf,
    /// The places being read now, if any are.
    reading: Option<Reading>,
    /// Whether long work is done on threads of its own.
    off_thread: bool,
    /// The assets folder being read for the first time, if one is.
    looking: Option<(PathBuf, Looking)>,
    /// Whether the start place is the developer's choice, or a project file's: it is
    /// guessed until then.
    start_chosen: bool,
    /// Why the start place was guessed to be the one it is, if it was.
    start_why: Option<String>,
    assets: Assets,
    step: Step,
    changed: bool,
    pub notice: Option<Notice>,
    /// Why the game's icon cannot be used, if it cannot.
    icon_problem: Option<String>,
    /// The prebuilt runtimes the outputs are made from.
    runtimes: PathBuf,
    /// Where the outputs go, if not `build` beside the project file.
    out: Option<PathBuf>,
    /// How hard a build compresses its packs.
    effort: Effort,
    /// The build running now, if one is.
    running: Option<Running>,
    /// What the last build said, step by step.
    log: Vec<String>,
    /// How the last build ended.
    ended: Option<Ended>,
}

impl Default for Wizard {
    fn default() -> Self {
        Wizard::new()
    }
}

impl Wizard {
    /// A new project with no places and no file yet.
    pub fn new() -> Wizard {
        Wizard {
            project: Project::new(PathBuf::from(FILE_NAME), String::new()),
            saved: None,
            summaries: Vec::new(),
            reports: Vec::new(),
            ids: PlaceIds::default(),
            shop: Shop::default(),
            setup: Setup::default(),
            providers: providers().to_vec(),
            phone: Phone::default(),
            uploads: Uploads::default(),
            shelf: Shelf::default(),
            reading: None,
            off_thread: false,
            looking: None,
            start_chosen: false,
            start_why: None,
            assets: Assets::default(),
            step: Step::Start,
            changed: false,
            notice: None,
            icon_problem: None,
            runtimes: Runtimes::beside_this_program().folder,
            out: None,
            effort: Effort::Small,
            running: None,
            log: Vec::new(),
            ended: None,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn step(&self) -> Step {
        self.step
    }

    /// The game's steps, in order: a game that sells nothing is not asked about purchases, and
    /// one made for no phone not about Android.
    pub fn steps(&self) -> Vec<Step> {
        let mut steps = Step::ALL.to_vec();
        steps.retain(|&step| match step {
            Step::Purchases => self.sells(),
            Step::Android => self.is_on_android(),
            _ => true,
        });
        steps
    }

    /// The step so many after the one shown, or before it.
    fn beside(&self, by: isize) -> Option<Step> {
        let steps = self.steps();
        let at = steps.iter().position(|&step| step == self.step)?;
        steps.get(at.checked_add_signed(by)?).copied()
    }

    /// Where the project file is, once it is opened or saved.
    pub fn saved_path(&self) -> Option<&Path> {
        self.saved.as_deref()
    }

    /// Whether the project has changed since it was opened or saved.
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// What the packager found in each place, in the project's order.
    pub fn summaries(&self) -> &[PlaceSummary] {
        &self.summaries
    }

    /// The project file the wizard would save now.
    pub fn to_toml(&self) -> String {
        self.project.to_toml()
    }

    fn refuse<T>(&mut self, message: String) -> Result<T, String> {
        self.notice = Some(Notice::Refused(message.clone()));
        Err(message)
    }

    fn done(&mut self, message: String) {
        self.notice = Some(Notice::Done(message));
    }

    /// Starts again with a new project.
    pub fn start_new(&mut self) {
        let runtimes = std::mem::take(&mut self.runtimes);
        let mut assets = std::mem::take(&mut self.assets);
        assets.start_again();
        let effort = self.effort;
        let off_thread = self.off_thread;
        let providers = std::mem::take(&mut self.providers);
        *self = Wizard::new();
        self.providers = providers;
        self.off_thread = off_thread;
        self.runtimes = runtimes;
        self.effort = effort;
        self.assets = assets;
        self.recall_token();
        self.step = Step::Places;
    }

    /// Opens a project file, made by hand or by the wizard, with the packager's own
    /// reading and checks, and what it finds in each place. It waits for the places to
    /// be read: a window calls [`Wizard::start_open`] instead.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        self.start_open(path)?;
        self.wait_for_places()
    }

    /// Starts opening a project file: its places are read on a thread of their own, and
    /// [`Wizard::poll_places`] opens it once they are.
    pub fn start_open(&mut self, path: &Path) -> Result<(), String> {
        self.start_reading(Some(path), Vec::new())
    }

    /// Adds a place file to the game, if the packager reads it as a place. The
    /// first place is the start place, and names the game if it has no name yet. It
    /// waits for the place to be read: a window calls [`Wizard::start_adding`] instead.
    pub fn add_place(&mut self, path: &Path) -> Result<(), String> {
        self.start_adding(&[path.to_owned()])?;
        self.wait_for_places()
    }

    /// Starts adding place files: they are read on a thread of their own, and
    /// [`Wizard::poll_places`] adds them once they are.
    pub fn start_adding(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        self.start_reading(None, paths.to_vec())
    }

    fn is_place_already(&self, path: &Path) -> bool {
        let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        };
        let places = self.project.places.iter();
        places
            .map(|place| placewright_project::project_file(&self.project.place_path(place)))
            .any(|place| same(&place, path))
    }

    /// Starts reading the places of a project file to open, if one is given, and then
    /// those to add.
    fn start_reading(&mut self, open: Option<&Path>, adding: Vec<PathBuf>) -> Result<(), String> {
        if self.reading.is_some() {
            return self.refuse("wait for the places being read".to_owned());
        }
        // A folder is its project's file, so that one place is known by one path.
        let file_of = |path: &PathBuf| placewright_project::project_file(path);
        let adding: Vec<PathBuf> = adding.iter().map(file_of).collect();
        let mut files = Vec::new();
        let opening = match open {
            Some(path) => {
                let path = absolute(path);
                let project = match project::read_unfinished_among(&path, &self.providers) {
                    Ok(project) => project,
                    Err(error) => return self.refuse(error.to_string()),
                };
                files.extend(ToRead::of(&project));
                Some((path, project))
            }
            None => {
                if let Some(path) = adding.iter().find(|path| self.is_place_already(path)) {
                    return self.refuse(format!(
                        "{} is already one of the game's places",
                        path.display()
                    ));
                }
                None
            }
        };
        files.extend(adding.iter().map(|file| ToRead {
            file: file.clone(),
            world: None,
        }));
        self.notice = None;
        self.reading = Some(Reading {
            scanning: Scanning::start(files),
            opening,
            adding,
            over: None,
        });
        Ok(())
    }

    /// Lays a place that is a project folder over the world of a place file, or over none.
    /// It waits for the place to be read: a window calls [`Wizard::start_world`] instead.
    pub fn set_world(&mut self, index: usize, world: Option<&Path>) -> Result<(), String> {
        self.start_world(index, world)?;
        self.wait_for_places()
    }

    /// Starts reading a place again over another world, or over none. It is the place's
    /// once it is read, by [`Wizard::poll_places`]; one that cannot be is refused, and the
    /// place stays as it was.
    pub fn start_world(&mut self, index: usize, world: Option<&Path>) -> Result<(), String> {
        if self.reading.is_some() {
            return self.refuse("wait for the places being read".to_owned());
        }
        let Some(place) = self.project.places.get(index) else {
            return Ok(());
        };
        let place = ToRead {
            file: self.project.place_path(place),
            world: world.map(absolute),
        };
        self.notice = None;
        self.reading = Some(Reading {
            over: Some((index, place.world.clone())),
            scanning: Scanning::start(vec![place]),
            opening: None,
            adding: Vec::new(),
        });
        Ok(())
    }

    /// Takes a place that was read over another world.
    fn world_read(&mut self, index: usize, world: Option<&Path>, read: Read) -> Result<(), String> {
        let report = match read {
            Ok(report) => report,
            Err(message) => return self.refuse(message),
        };
        let given = world.map(|world| self.relative(world));
        let Some(place) = self.project.places.get_mut(index) else {
            return Ok(());
        };
        place.world = given;
        self.summaries[index] = PlaceSummary::of(&report);
        self.reports[index] = report;
        self.take_sold();
        self.guess_start();
        self.changed = true;
        self.done(match world {
            Some(world) => format!("The world is from {}.", world.display()),
            None => "The place has only what its project holds.".to_owned(),
        });
        self.place_ids_changed();
        Ok(())
    }

    /// How far the places being read are, if any are.
    pub fn reading_places(&self) -> Option<Progress> {
        self.reading
            .as_ref()
            .map(|reading| reading.scanning.progress())
    }

    /// Takes what the thread reading places has said, and opens the project or adds the
    /// places once they are read; called each frame. Whether places are still being
    /// read.
    pub fn poll_places(&mut self) -> bool {
        let Some(reading) = &mut self.reading else {
            return false;
        };
        let Some(reads) = reading.scanning.poll() else {
            return true;
        };
        // What is refused is shown by the notice it sets.
        let _ = self.places_read(reads);
        false
    }

    /// Waits for the places being read, and does what [`Wizard::poll_places`] does at
    /// the end.
    fn wait_for_places(&mut self) -> Result<(), String> {
        let Some(reading) = &mut self.reading else {
            return Ok(());
        };
        let reads = loop {
            if let Some(reads) = reading.scanning.poll() {
                break reads;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        self.places_read(reads)
    }

    fn places_read(&mut self, reads: Vec<Read>) -> Result<(), String> {
        let Some(Reading {
            opening,
            adding,
            over,
            ..
        }) = self.reading.take()
        else {
            return Ok(());
        };
        let mut reads = reads.into_iter();
        let mut result = Ok(());
        if let Some((path, project)) = opening {
            let places = project.places.len();
            match reads.by_ref().take(places).collect() {
                Ok(reports) => result = self.opened(&path, project, reports),
                Err(message) => return self.refuse(message),
            }
        }
        if let Some((index, world)) = over {
            let Some(read) = reads.next() else {
                return Ok(());
            };
            return self.world_read(index, world.as_deref(), read);
        }
        for (path, read) in adding.iter().zip(reads) {
            result = self.added(path, read);
        }
        result
    }

    /// Takes a project file and the reports of its places as the project.
    fn opened(
        &mut self,
        path: &Path,
        project: Project,
        reports: Vec<PlaceReport>,
    ) -> Result<(), String> {
        let notes: Vec<String> = project
            .notes
            .iter()
            .map(|note| note.field.clone())
            .collect();
        self.icon_problem = project
            .icon_path()
            .and_then(|path| icon::read(&path).err())
            .map(|why| capitalise(&why));
        self.project = project;
        self.saved = Some(path.to_owned());
        self.start_chosen = true;
        self.start_why = None;
        self.summaries = reports.iter().map(PlaceSummary::of).collect();
        self.reports = reports;
        // An id the file lacks and the scripts tell is a change to save.
        self.changed = self.take_ids_given();
        self.close_shop();
        self.changed |= self.take_sold();
        self.recall_secrets();
        self.trust_providers();
        self.phone = Phone::default();
        self.uploads = Uploads::default();
        self.shelf = Shelf::default();
        self.follow_app_ids();
        self.recall_notes();
        self.look_at_key();
        self.recall_token();
        self.assets.start_again();
        self.step = Step::Places;
        self.out = None;
        self.look_at_bundles();
        self.log.clear();
        self.ended = None;
        let mut message = format!("Opened {}.", path.display());
        if !notes.is_empty() {
            message.push_str(&format!(
                " Kept as written, and not changed here: {}.",
                notes.join(", ")
            ));
        }
        self.done(message);
        self.look_at_assets()
    }

    /// Takes a place file that was read as one of the game's places.
    fn added(&mut self, path: &Path, read: Read) -> Result<(), String> {
        if self.is_place_already(path) {
            return self.refuse(format!(
                "{} is already one of the game's places",
                path.display()
            ));
        }
        let report = match read {
            Ok(report) => report,
            Err(message) => return self.refuse(message),
        };
        let first = self.project.places.is_empty();
        let file = self.relative(path);
        self.project.places.push(PlaceEntry {
            id: project::NO_ID,
            file,
            world: None,
            start: first,
            max_players: project::DEFAULT_MAX_PLAYERS,
        });
        self.summaries.push(PlaceSummary::of(&report));
        self.reports.push(report);
        self.take_sold();
        self.guess_start();
        self.place_id_added();
        if self.project.name.trim().is_empty() {
            let name = placewright_project::name_of(path);
            if project::check_name(&name).is_ok() {
                self.project.name = name;
            }
        }
        self.changed = true;
        self.done(format!("Added {}.", path.display()));
        self.look_at_assets()
    }

    /// What a place is shown as.
    pub fn place_title(&self, index: usize) -> String {
        let place = &self.project.places[index];
        crate::scan::title_of(&self.project.place_path(place))
    }

    /// Whether a place is a project folder, which may have its world from a place file.
    pub fn is_folder(&self, index: usize) -> bool {
        let report = self.reports.get(index);
        report.is_some_and(|report| report.form == placewright_project::Form::Project)
    }

    /// What may be wrong in the files of a place that is a folder, each with what to do.
    pub fn place_warnings(&self, index: usize) -> Vec<String> {
        let (Some(place), Some(report)) = (self.project.places.get(index), self.reports.get(index))
        else {
            return Vec::new();
        };
        let stated =
            placewright_packager::place_ids::stated_otherwise(&self.project, place, report);
        report.warnings.iter().cloned().chain(stated).collect()
    }

    /// Takes a place out of the game. If it was the start place, the first place
    /// left is.
    pub fn remove_place(&mut self, index: usize) {
        if index >= self.project.places.len() {
            return;
        }
        let removed = self.project.places.remove(index);
        self.summaries.remove(index);
        self.reports.remove(index);
        self.take_sold();
        if removed.start {
            if let Some(first) = self.project.places.first_mut() {
                first.start = true;
            }
        }
        self.guess_start();
        self.place_id_removed(index);
        self.changed = true;
        // A folder that cannot be read is told of by the notice it sets.
        let _ = self.look_at_assets();
    }

    /// Makes a place the one players start in.
    pub fn set_start(&mut self, index: usize) {
        if index >= self.project.places.len() || self.project.places[index].start {
            return;
        }
        for (i, place) in self.project.places.iter_mut().enumerate() {
            place.start = i == index;
        }
        self.start_chosen = true;
        self.start_why = None;
        self.changed = true;
        self.place_ids_changed();
    }

    /// Why the start place was guessed to be the one it is, until the developer chooses
    /// one; none where it is only the first place added.
    pub fn start_why(&self) -> Option<&str> {
        self.start_why.as_deref()
    }

    /// Makes the place players most likely start in the start place, by its file's name
    /// and its size, unless the developer or a project file has said which it is.
    fn guess_start(&mut self) {
        if self.start_chosen {
            return;
        }
        self.start_why = None;
        let guess = placewright_packager::place_ids::likely_start(&self.project, &self.reports);
        if let Some((index, why)) = guess {
            for (i, place) in self.project.places.iter_mut().enumerate() {
                place.start = i == index;
            }
            self.start_why = Some(why);
        }
    }

    /// How many players one server of a place takes, from 1 to the most allowed.
    pub fn set_max_players(&mut self, index: usize, players: u32) {
        let players = players.clamp(1, MOST_PLAYERS);
        if let Some(place) = self.project.places.get_mut(index) {
            if place.max_players != players {
                place.max_players = players;
                self.changed = true;
            }
        }
    }

    pub fn set_name(&mut self, name: &str) {
        if self.project.name != name {
            self.project.name = name.to_owned();
            self.changed = true;
        }
    }

    /// How the single-player game is made, if it is.
    pub fn standalone(&self) -> Standalone {
        match (self.project.outputs.standalone, self.project.outputs.attach) {
            (false, _) => Standalone::Off,
            (true, false) => Standalone::Beside,
            (true, true) => Standalone::Attached,
        }
    }

    fn set_outputs(&mut self, change: impl FnOnce(&mut project::Outputs)) {
        let mut outputs = self.project.outputs;
        change(&mut outputs);
        if outputs != self.project.outputs {
            self.project.outputs = outputs;
            self.changed = true;
            self.follow_app_ids();
        }
    }

    pub fn set_standalone(&mut self, how: Standalone) {
        self.set_outputs(|outputs| {
            outputs.standalone = how != Standalone::Off;
            outputs.attach = how == Standalone::Attached;
        });
    }

    /// Whether the single-player game is made for Windows, and for Linux.
    pub fn standalone_platforms(&self) -> (bool, bool) {
        let o = self.project.outputs;
        made_for(o.standalone, o.standalone_windows, o.standalone_linux)
    }

    /// Has the single-player game made for these platforms; for neither, it is not
    /// made, and no pack is attached to it.
    pub fn set_standalone_platforms(&mut self, windows: bool, linux: bool) {
        self.set_outputs(|o| {
            let android = o.for_android().0;
            (o.standalone, o.standalone_windows, o.standalone_linux) =
                make_for(windows, linux, android);
            // Said of an output that was not made, it is not of this one.
            o.standalone_android = android;
            o.attach &= o.standalone;
        });
    }

    /// Whether the client of a hosted game is made for Windows, and for Linux.
    pub fn client_platforms(&self) -> (bool, bool) {
        let o = self.project.outputs;
        made_for(o.client, o.client_windows, o.client_linux)
    }

    /// Has the client made for these platforms; for neither, it is not made.
    pub fn set_client_platforms(&mut self, windows: bool, linux: bool) {
        self.set_outputs(|o| {
            let android = o.for_android().1;
            (o.client, o.client_windows, o.client_linux) = make_for(windows, linux, android);
            o.client_android = android;
        });
    }

    /// Whether the server of a hosted game is made for Windows, and for Linux.
    pub fn server_platforms(&self) -> (bool, bool) {
        let o = self.project.outputs;
        made_for(o.server, o.server_windows, o.server_linux)
    }

    /// Has the server made for these platforms; for neither, it is not made, and nor
    /// is the browser client, which it serves.
    pub fn set_server_platforms(&mut self, windows: bool, linux: bool) {
        self.set_outputs(|o| {
            (o.server, o.server_windows, o.server_linux) = make_for(windows, linux, false);
            o.browser &= o.server;
        });
        self.drop_hidden_admin_port();
    }

    /// Whether the Windows exe of the single-player game has its pack attached.
    pub fn set_attach(&mut self, on: bool) {
        self.set_outputs(|outputs| outputs.attach = on && outputs.standalone);
    }

    /// The client for players of a hosted game.
    pub fn set_client(&mut self, on: bool) {
        self.set_outputs(|outputs| outputs.client = on);
    }

    /// The server for a hosted game. Without it there is no browser client, which
    /// it serves.
    pub fn set_server(&mut self, on: bool) {
        self.set_outputs(|outputs| {
            outputs.server = on;
            outputs.browser &= on;
        });
        self.drop_hidden_admin_port();
    }

    /// The browser client, served by the server.
    pub fn set_browser(&mut self, on: bool) {
        self.set_outputs(|outputs| outputs.browser = on && outputs.server);
    }

    /// The address players join the hosted game at; empty for none.
    pub fn set_coordinator(&mut self, address: &str) {
        let address = address.trim();
        let address = (!address.is_empty()).then(|| address.to_owned());
        if self.project.coordinator != address {
            self.project.coordinator = address;
            self.changed = true;
        }
    }

    /// Whether the hosted game's server runs on one machine or on many: a coordinator
    /// and host machines.
    pub fn set_hosting(&mut self, hosting: Hosting) {
        if self.project.hosting != hosting {
            self.project.hosting = hosting;
            self.changed = true;
        }
    }

    /// Whether the client joins only a server that holds the game key.
    pub fn set_locked_down(&mut self, on: bool) {
        if self.project.locked_down != on {
            self.project.locked_down = on;
            self.changed = true;
        }
    }

    /// Whether the hosted game's server has its admin panel.
    pub fn set_admin_panel(&mut self, on: bool) {
        if self.project.admin_panel != on {
            self.project.admin_panel = on;
            self.changed = true;
            self.drop_hidden_admin_port();
        }
    }

    /// The port of the admin panel, as typed: what is no digit is left out, and with none
    /// it is the default. One that cannot be is kept, and stops the step with the
    /// packager's words.
    pub fn set_admin_port(&mut self, text: &str) {
        let digits: String = text.chars().filter(char::is_ascii_digit).collect();
        let port = (!digits.is_empty()).then(|| digits.parse().unwrap_or(u32::MAX));
        if self.project.admin_port != port {
            self.project.admin_port = port;
            self.changed = true;
        }
    }

    /// Takes away a port that cannot be one once its field is not shown, where it could
    /// not be put right.
    fn drop_hidden_admin_port(&mut self) {
        let shown = self.project.outputs.server && self.project.admin_panel;
        if !shown && self.project.check_admin_port().is_err() {
            self.project.admin_port = None;
        }
    }

    /// How much smaller the build makes each kind of the game's content, at what loss.
    pub fn set_compression(&mut self, compression: Compress) {
        if self.project.compression != compression {
            self.project.compression = compression;
            self.changed = true;
        }
    }

    /// The address host machines join the coordinator at, if not where players
    /// join; empty for where players join.
    pub fn set_coordinator_for_hosts(&mut self, address: &str) {
        let address = address.trim();
        let address = (!address.is_empty()).then(|| address.to_owned());
        if self.project.coordinator_for_hosts != address {
            self.project.coordinator_for_hosts = address;
            self.changed = true;
        }
    }

    /// Gives the game an icon, a square PNG, if the packager can use it; `None` takes
    /// the icon away.
    pub fn set_icon(&mut self, path: Option<&Path>) -> Result<(), String> {
        let icon = match path {
            None => None,
            Some(path) => {
                if let Err(why) = icon::read(path) {
                    return self.refuse(capitalise(&why));
                }
                Some(self.relative(path))
            }
        };
        if self.project.icon != icon {
            self.project.icon = icon;
            self.icon_problem = None;
            self.changed = true;
        }
        Ok(())
    }

    /// Where the hosted game's server keeps its saved data; empty for the default.
    pub fn set_saves(&mut self, folder: &str) {
        let folder = (!folder.trim().is_empty()).then(|| folder.to_owned());
        if self.project.saves != folder {
            self.project.saves = folder;
            self.changed = true;
        }
    }

    /// Where the single-player game and the client keep a player's saves: `None` for
    /// the folder named for the game in the player's application data. A folder that
    /// cannot be one is kept, and stops the step with the packager's words.
    pub fn set_player_saves(&mut self, saves: Option<Saves>) {
        if self.project.player_saves != saves {
            self.project.player_saves = saves;
            self.changed = true;
        }
    }

    /// How the window of the single-player game and the client is.
    pub fn set_options(&mut self, options: GameOptions) {
        if self.project.options != options {
            self.project.options = options;
            self.changed = true;
        }
    }

    /// The ways the game's players may log in. The last of them stays.
    pub fn set_logins(&mut self, logins: Logins) {
        if !logins.words().is_empty() && self.project.logins != logins {
            self.project.logins = logins;
            self.changed = true;
        }
    }

    /// Whether the game's players choose how they look.
    pub fn set_choose_look(&mut self, choose: bool) {
        if self.project.avatar.choose != choose {
            self.project.avatar.choose = choose;
            self.changed = true;
        }
    }

    /// The game's version, as its exes carry it; empty for the default. One that
    /// cannot be is kept, and stops the step with the packager's words.
    pub fn set_version(&mut self, version: &str) {
        let version = version.trim();
        let version = (!version.is_empty()).then(|| version.to_owned());
        if self.project.version != version {
            self.project.version = version;
            self.changed = true;
        }
    }

    /// Gives the wizard what fetching assets needs of the machine, and takes the keys it
    /// remembers. Without it, as in most tests, nothing can be downloaded.
    pub fn set_services(&mut self, services: Services) {
        if let Err(why) = self.assets.set_services(services) {
            self.notice = Some(Notice::Refused(capitalise(&why)));
        }
    }

    /// The Assets step.
    pub fn assets(&self) -> &Assets {
        &self.assets
    }

    /// The API key being typed, and its name.
    pub fn typed_key(&mut self) -> &mut Typed {
        &mut self.assets.typed
    }

    /// The asset ids being typed or pasted.
    pub fn typed_ids(&mut self) -> &mut String {
        &mut self.assets.typed_ids
    }

    /// Adds the ids typed to the project's own list of assets. What is not an id is told
    /// of, with why, and the rest is added all the same.
    pub fn add_ids(&mut self) -> Result<(), String> {
        let (ids, refused) = ids::read_list(&self.assets.typed_ids);
        if ids.is_empty() && refused.is_empty() {
            return self.refuse("Type or paste the ids to add first.".to_owned());
        }
        let before = self.project.extra_ids.len();
        for id in ids {
            if !self.project.extra_ids.contains(&id) {
                self.project.extra_ids.push(id);
            }
        }
        let added = self.project.extra_ids.len() - before;
        self.changed |= added > 0;
        self.look_at_assets()?;
        let mut message = format!("Added {added} asset {}.", plural(added, "id", "ids"));
        if refused.is_empty() {
            self.assets.typed_ids.clear();
            self.done(message);
            return Ok(());
        }
        let more = refused.len().saturating_sub(SAID);
        message.push_str(" Not added: ");
        message.push_str(&refused[..refused.len() - more].join("; "));
        if more > 0 {
            message.push_str(&format!("; and {more} more"));
        }
        message.push('.');
        self.refuse(message)
    }

    /// Takes an id added by hand out of the project's list. Its file, if it has one, stays.
    pub fn remove_id(&mut self, id: u64) -> Result<(), String> {
        self.project.extra_ids.retain(|&extra| extra != id);
        self.changed = true;
        self.look_at_assets()
    }

    /// Whether a number that is only possibly an asset's id is taken for one: if not, it
    /// is not downloaded, and the project remembers it.
    pub fn take_possible(&mut self, id: u64, is_asset: bool) -> Result<(), String> {
        self.project.skipped_ids.retain(|&skipped| skipped != id);
        if !is_asset {
            self.project.skipped_ids.push(id);
        }
        self.changed = true;
        self.look_at_assets()
    }

    /// Has the long work done on threads of its own, as a window needs: the first look
    /// at an assets folder, which reads every file in it. Without this it is done where
    /// it is asked for, and is done when the call returns.
    pub fn work_off_this_thread(&mut self) {
        self.off_thread = true;
    }

    /// How far the first look at the assets folder is, if it is being read: the files
    /// read, and how many there are.
    pub fn reading_assets(&self) -> Option<(usize, usize)> {
        let (_, looking) = self.looking.as_ref()?;
        Some(looking.progress())
    }

    /// Takes what the thread reading the assets folder has said, and lists the assets
    /// once it is read; called each frame. Whether it is still being read.
    pub fn poll_assets_folder(&mut self) -> bool {
        let Some((_, looking)) = &mut self.looking else {
            return false;
        };
        let Some(seen) = looking.poll() else {
            return true;
        };
        if let Some((folder, _)) = self.looking.take() {
            self.assets.take_read(folder, seen);
        }
        // A folder that cannot be read is told of by the notice it sets.
        let _ = self.look_at_assets();
        false
    }

    /// Looks again at the assets the places name and the files the folder holds.
    pub fn look_at_assets(&mut self) -> Result<(), String> {
        let saved = self.saved.is_some();
        let folder = self.project.assets_folder();
        if self.off_thread && saved && self.assets.is_unread(&folder) {
            // It is looked at once its files are read.
            if self.looking.as_ref().is_none_or(|(at, _)| *at != folder) {
                self.looking = Some((folder.clone(), Looking::start(folder)));
            }
            return Ok(());
        }
        let looked = self.assets.look(&self.project, saved, &self.reports);
        looked.or_else(|why| self.refuse(capitalise(&why)))
    }

    /// The assets folder, once the project has a file for it to be beside.
    pub fn assets_folder(&self) -> Option<PathBuf> {
        self.saved.as_ref().map(|_| self.project.assets_folder())
    }

    fn needs_assets_folder(&mut self) -> Result<PathBuf, String> {
        match self.assets_folder() {
            Some(folder) => Ok(folder),
            None => self.refuse(
                "Save the project first: the files for its assets are kept beside it.".to_owned(),
            ),
        }
    }

    /// Has a file the developer chose stand for an asset: it is copied into the assets
    /// folder.
    pub fn attach_asset(&mut self, id: u64, file: &Path) -> Result<(), String> {
        let folder = self.needs_assets_folder()?;
        if let Err(why) = self.assets.attach(&folder, id, file) {
            return self.refuse(capitalise(&why));
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.done(format!("Attached {name} to asset {id}."));
        self.look_at_assets()
    }

    /// Has a file the developer chose stand for a reference that names no asset id.
    pub fn attach_named(&mut self, reference: &str, file: &Path) -> Result<(), String> {
        let folder = self.needs_assets_folder()?;
        if let Err(why) = self.assets.attach_named(&folder, reference, file) {
            return self.refuse(capitalise(&why));
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.done(format!("Attached {name} to {reference}."));
        self.look_at_assets()
    }

    /// Fetches every asset that has no file; `retry` asks again for those refused too.
    pub fn download_assets(&mut self, retry: bool) -> Result<(), String> {
        let ids = self.assets.wanted(retry);
        self.fetch_assets(ids, false)
    }

    /// Fetches one asset anew, in place of the copies the project and the cache have.
    pub fn download_again(&mut self, id: u64) -> Result<(), String> {
        self.fetch_assets(vec![id], true)
    }

    fn fetch_assets(&mut self, ids: Vec<u64>, again: bool) -> Result<(), String> {
        let folder = self.needs_assets_folder()?;
        // A key typed and not yet added is meant to be used: it is kept first.
        if self.assets.key_is_typed() {
            self.keep_key()?;
        }
        self.notice = None;
        self.assets
            .start(ids, folder, again, false)
            .or_else(|why| self.refuse(capitalise(&why)))
    }

    pub fn stop_downloading(&mut self) {
        self.assets.stop();
    }

    /// Takes what fetching has done; called each frame. Whether it is still running.
    pub fn poll_assets(&mut self) -> bool {
        let (came, over) = self.assets.poll();
        if came || over {
            // A folder that cannot be read is told of by the notice it sets.
            let _ = self.look_at_assets();
        }
        if over {
            // What came may be made of other assets, which are fetched without asking.
            let next = self.assets.needed_next();
            if let (false, Some(folder)) = (next.is_empty(), self.assets_folder()) {
                if self.assets.start(next, folder, false, true).is_ok() {
                    return true;
                }
            }
            if self.icons_over() {
                return false;
            }
            match self.assets.failed() {
                0 => self.done("Every asset asked for has its file.".to_owned()),
                failed => {
                    self.notice = Some(Notice::Refused(format!(
                        "{failed} assets could not be downloaded: each says why below. Retry \
                         asks for those alone, or give their files yourself."
                    )));
                }
            }
        }
        self.assets.is_fetching()
    }

    /// Remembers the API key typed, for this and every later project.
    pub fn keep_key(&mut self) -> Result<(), String> {
        let name = match self.assets.keep_key() {
            Ok(name) => name,
            Err(why) => return self.refuse(capitalise(&why)),
        };
        let place = self.assets.key_place().unwrap_or_default();
        self.done(format!(
            "The key {name} is kept {place}, for every project."
        ));
        Ok(())
    }

    pub fn remove_key(&mut self, name: &str) -> Result<(), String> {
        if let Err(why) = self.assets.remove_key(name) {
            return self.refuse(capitalise(&why));
        }
        self.done(format!("The key {name} is forgotten."));
        Ok(())
    }

    /// Drops every asset the user's cache keeps. The projects' own files stay.
    pub fn clear_cache(&mut self) -> Result<(), String> {
        let Some(cache) = self.assets.cache().cloned() else {
            return Ok(());
        };
        if let Err(why) = cache.clear() {
            return self.refuse(capitalise(&why));
        }
        self.done(
            "The cache is cleared. The files projects already have are still theirs.".to_owned(),
        );
        Ok(())
    }

    /// The runtimes folder the outputs are made from.
    pub fn runtimes(&self) -> &Path {
        &self.runtimes
    }

    pub fn set_runtimes(&mut self, folder: &Path) {
        self.runtimes = folder.to_owned();
    }

    /// Where the outputs go: the folder chosen, or `build` beside the project file
    /// as the command has it.
    pub fn out_folder(&self) -> PathBuf {
        self.out
            .clone()
            .unwrap_or_else(|| self.project.out_folder())
    }

    pub fn set_out_folder(&mut self, folder: &Path) {
        self.out = Some(folder.to_owned());
        self.look_at_bundles();
    }

    /// What stops a step from going on, in the packager's words where it has them.
    pub fn problem(&self, step: Step) -> Option<String> {
        match step {
            Step::Places if self.project.places.is_empty() => {
                Some("Add the places that make up the game.".to_owned())
            }
            Step::Places => (0..self.project.places.len()).find_map(|index| {
                let problem = self.place_id(index)?.problem?;
                Some(format!("{}: {problem}", self.place_title(index)))
            }),
            Step::Assets => self.assets.list().iter().find_map(|asset| {
                let Status::Clash(names) = &asset.status else {
                    return None;
                };
                Some(format!(
                    "The assets folder has several files for {}: {}. Keep one.",
                    asset.key,
                    names.join(", ")
                ))
            }),
            Step::Outputs => {
                let outputs = &self.project.outputs;
                if let Err((_, why)) = project::check_outputs(outputs) {
                    return Some(capitalise(why));
                }
                let many = outputs.server && self.project.hosting == Hosting::Agents;
                let players = match &self.project.coordinator {
                    None if outputs.client => Some(capitalise(CLIENT_NEEDS_COORDINATOR)),
                    None if many => Some(capitalise(AGENTS_NEED_COORDINATOR)),
                    Some(address) => project::check_coordinator(address).err().map(capitalise),
                    None => None,
                };
                players
                    .or_else(|| {
                        let hosts = self.project.coordinator_for_hosts.as_deref()?;
                        project::check_coordinator_for_hosts(hosts)
                            .err()
                            .map(capitalise)
                    })
                    .or_else(|| self.project.check_admin_port().err().map(capitalise))
            }
            Step::Game => project::check_name(&self.project.name)
                .err()
                .map(capitalise)
                .or_else(|| self.icon_problem.clone())
                .or_else(|| {
                    let saves = self.project.player_saves.as_ref()?;
                    project::check_player_saves(&project::player_saves_text(saves))
                        .err()
                        .map(capitalise)
                })
                .or_else(|| {
                    let version = self.project.version.as_deref()?;
                    project::check_version(version).err().map(capitalise)
                })
                .or_else(|| {
                    let is_here = !self.is_google_login_on_android();
                    self.login_problem().filter(|_| is_here)
                }),
            Step::Purchases | Step::Android => self.fault_of(step).map(|(_, problem)| problem),
            _ => None,
        }
    }

    /// What stops a step that is a list of stages, and the one it is of.
    fn fault_of(&self, step: Step) -> Option<(Option<Stage>, String)> {
        match step {
            Step::Purchases => self.purchases_fault(),
            Step::Android => self.android_fault(),
            _ => None,
        }
    }

    /// What stops players from logging in by the ways chosen.
    fn login_problem(&self) -> Option<String> {
        let logins = &self.project.logins;
        if logins.google {
            if let Some(why) = self.google_id_problem() {
                return Some(why);
            }
        }
        project::check_logins(logins, &self.project.outputs).err()?;
        Some(
            match logins.google_client {
                None => "Google Login needs the game's OAuth client id from Google Cloud.",
                Some(_) => {
                    "Players in a browser or on Android need a way to log in: give the web \
                     client id, or choose another way too."
                }
            }
            .to_owned(),
        )
    }

    /// Whether a step can be shown: every step before it has nothing stopping it.
    pub fn can_reach(&self, step: Step) -> bool {
        let steps = self.steps();
        let Some(at) = steps.iter().position(|&one| one == step) else {
            return false;
        };
        let mut before = steps[..at].iter();
        before.all(|&before| self.problem(before).is_none())
    }

    /// Has builds compress with this effort: a test builds quickly. The packs are made
    /// as small as they go unless this says otherwise.
    pub fn set_effort(&mut self, effort: Effort) {
        self.effort = effort;
    }

    /// Starts the build of the project as it is saved, on a thread of its own, so
    /// that it builds what `placewright-cli build` would from the same file.
    pub fn start_build(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return self.refuse("a build is running already".to_owned());
        }
        if self.assets.is_fetching() {
            return self.refuse("wait for the assets being downloaded, or stop them".to_owned());
        }
        let steps = self.steps().into_iter();
        let problem = steps.filter_map(|step| Some((step, self.problem(step)?)));
        if let Some((step, problem)) = problem.into_iter().next() {
            return self.refuse(format!("{}: {problem}", step.title()));
        }
        if self.saved.is_none() || self.changed {
            return self.refuse("save the project before building it".to_owned());
        }
        if matches!(self.setting_up(), Some((Stage::PlayTest, ..))) {
            return self.refuse("wait until the game is uploaded, or stop that".to_owned());
        }
        let mut project = self.project.clone();
        let numbers = self.numbers();
        self.forget_uploads();
        let folder = self.runtimes.clone();
        let runtimes = placewright_packager::outputs::Runtimes { folder };
        let (out, effort) = (self.out_folder(), self.effort);
        self.run_as_build(move |say| {
            build::refresh_runtimes(&runtimes, say)?;
            if let Some(numbers) = &numbers {
                project.android.build = numbers.free(project.android.build, say);
            }
            build::run(&project, &runtimes, &out, effort, say)
        });
        Ok(())
    }

    /// Runs `work` as the build, into the output folder, on a thread of its own: a test's
    /// way to stand at any point of one.
    pub fn run_as_build(
        &mut self,
        work: impl FnOnce(&mut dyn FnMut(Said)) -> Result<Report, String> + Send + 'static,
    ) {
        self.log.clear();
        self.ended = None;
        self.notice = None;
        let name = self.project.name.clone();
        self.running = Some(Running::start(name, self.out_folder(), work));
    }

    /// Takes what the running build has said; called each frame. Whether a build is
    /// still running.
    pub fn poll_build(&mut self) -> bool {
        let Some(running) = &mut self.running else {
            return false;
        };
        let ended = running.poll(&mut self.log);
        if let Some(number) = running.take_number() {
            self.keep_build_number(number);
        }
        match ended {
            None => true,
            Some(ended) => {
                self.running = None;
                self.take_built_key();
                self.look_at_bundles();
                if ended.result.is_ok() {
                    self.number_next_build();
                }
                match &ended.result {
                    // The step's own page says how it ended.
                    _ if self.step == Step::Build => {}
                    Ok(report) if report.made.is_empty() => {
                        self.notice = Some(Notice::Refused(format!(
                            "Nothing was built: the runtimes it needs are not in {}. Choose \
                             the runtimes folder that came with PlaceWright, and build again.",
                            self.runtimes.display()
                        )));
                    }
                    Ok(report) if !report.skipped.is_empty() => self.done(format!(
                        "Built into {}, but not all of it: the report says what was skipped.",
                        report.out.display()
                    )),
                    Ok(report) => self.done(format!("Built into {}.", report.out.display())),
                    Err(why) => self.notice = Some(Notice::Refused(capitalise(why))),
                }
                self.ended = Some(ended);
                false
            }
        }
    }

    pub fn is_building(&self) -> bool {
        self.running.is_some()
    }

    /// What the last or the running build has said, step by step.
    pub fn build_log(&self) -> &[String] {
        &self.log
    }

    /// How the last build ended, if one has.
    pub fn build_report(&self) -> Option<&Result<Report, String>> {
        self.ended.as_ref().map(|ended| &ended.result)
    }

    /// The same, with the report's file and how long the build took.
    pub fn build_ended(&self) -> Option<&Ended> {
        self.ended.as_ref()
    }

    /// How far the running build is, if one is running.
    pub fn build_track(&self) -> Option<&Track> {
        self.running.as_ref().map(Running::track)
    }

    pub fn can_next(&self) -> bool {
        self.step != Step::Build && self.problem(self.step).is_none()
    }

    pub fn can_back(&self) -> bool {
        self.step != Step::Start
    }

    /// Shows the next step. Where one that is a list of stages is stopped, it says by what,
    /// and what it is of is shown.
    pub fn next(&mut self) {
        if let Some((stage, problem)) = self.fault_of(self.step) {
            self.show_stage(stage);
            self.notice = Some(Notice::Refused(problem));
            return;
        }
        if let Some(step) = self.beside(1).filter(|_| self.can_next()) {
            self.show(step);
        }
    }

    pub fn back(&mut self) {
        if let Some(step) = self.beside(-1) {
            self.show(step);
        }
    }

    /// Shows a step, if it can be reached.
    pub fn go(&mut self, step: Step) {
        if self.can_reach(step) && step != self.step {
            self.show(step);
        }
    }

    /// Shows a step; what was said on the last one is not said again.
    fn show(&mut self, step: Step) {
        self.step = step;
        self.notice = None;
        if step == Step::Assets {
            // A folder that cannot be read is told of by the notice it sets.
            let _ = self.look_at_assets();
        }
        if matches!(step, Step::Android | Step::Build) {
            self.look_at_key();
            self.look_at_bundles();
        }
        if step == Step::Android {
            self.suggest_app_ids();
        }
    }

    /// Whether the project can be saved: the packager's own check of the file the
    /// wizard would write. What Google gives may be missing: it is often got over days.
    pub fn check(&self) -> Result<(), String> {
        project::parse_unfinished_among(
            &self.project.path,
            &self.project.to_toml(),
            &self.providers,
        )
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    /// Saves the project where it was opened or last saved.
    pub fn save(&mut self) -> Result<(), String> {
        match self.saved.clone() {
            Some(path) => self.save_as(&path),
            None => self.refuse("choose where to save the project file".to_owned()),
        }
    }

    /// Saves the project file at `path`. Each place's file and world is written from the
    /// project file's folder when it is inside it, and in full otherwise. The text
    /// is checked by the packager before it is written.
    pub fn save_as(&mut self, path: &Path) -> Result<(), String> {
        let files = ToRead::of(&self.project);
        let icon = self.project.icon_path();
        self.look_at_key();
        let mut project = self.project.clone();
        project.path = path.to_owned();
        let folder = project.folder().to_owned();
        for (place, file) in project.places.iter_mut().zip(files) {
            place.file = relative_to(&folder, &file.file);
            place.world = file.world.map(|world| relative_to(&folder, &world));
        }
        // Saved in another folder, the project still reads the assets folder it had.
        if self.saved.is_some() && absolute(&folder) != absolute(self.project.folder()) {
            project.assets = relative_to(&folder, &self.project.assets_folder());
        }
        project.icon = icon.map(|icon| relative_to(&folder, &icon));
        project.android.key = self.key_folder_from(&folder);
        let text = project.to_toml();
        let checked = match project::parse_unfinished_among(path, &text, &self.providers) {
            Ok(checked) => checked,
            Err(error) => return self.refuse(error.to_string()),
        };
        if let Err(error) = std::fs::write(path, &text) {
            return self.refuse(format!("cannot write {}: {error}", path.display()));
        }
        // The file has no secrets: the project goes on with those it was given.
        let mut old = std::mem::replace(&mut self.project, checked);
        self.project.purchases.take_told(&mut old.purchases);
        let before = self.saved.replace(path.to_owned());
        self.changed = false;
        self.keep_notes();
        self.look_at_bundles();
        // A folder saved in for the first time may have a key already.
        if self.look_at_key() {
            self.save()?;
            let folder = self.project.android_key_folder();
            self.done(format!(
                "Saved {}. The game is signed for Android with the key that is in {} already.",
                path.display(),
                folder.display()
            ));
            return Ok(());
        }
        let key = self.key_stays(before.as_deref());
        let key = key.map(|key| format!(" {key}")).unwrap_or_default();
        self.done(format!("Saved {}.{key}", path.display()));
        self.remember_secrets();
        self.remember_token();
        self.look_at_assets()
    }

    /// Files dropped on the window: a project file is opened, and anything else is
    /// added as a place, both once the places are read; on the Assets step, a file
    /// named for an asset's id is attached to it.
    pub fn dropped(&mut self, paths: &[PathBuf]) {
        let mut project = None;
        let mut places = Vec::new();
        for path in paths {
            let is_project = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
            let id = id_of_file(path).filter(|_| self.step == Step::Assets);
            if is_project {
                project = Some(path);
            } else if let Some(id) = id {
                // It sets the notice, which is how a refusal is shown.
                let _ = self.attach_asset(id, path);
            } else {
                places.push(path.clone());
            }
        }
        if project.is_none() && places.is_empty() {
            return;
        }
        // It sets the notice too.
        if self
            .start_reading(project.map(PathBuf::as_path), places)
            .is_ok()
            && project.is_none()
            && self.step == Step::Start
        {
            self.step = Step::Places;
        }
    }

    /// A place file's path as the project would write it now.
    fn relative(&self, path: &Path) -> PathBuf {
        match &self.saved {
            Some(_) => relative_to(self.project.folder(), path),
            None => absolute(path),
        }
    }
}

/// `path` from `folder` when it is inside it; otherwise in full.
fn relative_to(folder: &Path, path: &Path) -> PathBuf {
    let path = absolute(path);
    let folder = absolute(folder);
    path.strip_prefix(&folder)
        .map(Path::to_owned)
        .unwrap_or(path)
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_owned())
}

/// How many ids that were not added a notice names.
const SAID: usize = 4;

pub(crate) fn plural(count: usize, one: &'static str, more: &'static str) -> &'static str {
    if count == 1 {
        one
    } else {
        more
    }
}

pub(crate) fn capitalise(message: &str) -> String {
    let mut chars = message.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect::<String>() + ".",
        None => String::new(),
    }
}
