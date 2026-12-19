//! The wizard's state and what it does, with no window: the project in memory, the
//! step shown, and what stops a step from going on. The screens draw this and call
//! its functions; the tests call them directly.
//!
//! Every answer is a field of the project file, kept in a packager [`Project`], and
//! the file is written by [`Project::to_toml`], so a field the wizard does not know
//! is kept when it saves.

use std::path::{Path, PathBuf};

use placewright_packager::outputs::Runtimes;
use placewright_packager::project::{
    self, Hosting, PlaceEntry, Project, Saves, AGENTS_NEED_COORDINATOR, CLIENT_NEEDS_COORDINATOR,
    FILE_NAME, MOST_PLAYERS,
};
use placewright_packager::{icon, inspect, PlaceReport, Resolution};

use crate::build::{Report, Running};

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

/// The wizard's steps, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A new project, or one opened from a file.
    Start,
    /// The place files and the start place.
    Places,
    /// What to build, and how the game is hosted.
    Outputs,
    /// The game's name, icon and where saves go.
    Game,
    /// The build, its log and the packager's report.
    Build,
}

impl Step {
    pub const ALL: [Step; 5] = [
        Step::Start,
        Step::Places,
        Step::Outputs,
        Step::Game,
        Step::Build,
    ];

    /// The step's title, as its tab and page show it.
    pub fn title(self) -> &'static str {
        match self {
            Step::Start => "Project",
            Step::Places => "Places",
            Step::Outputs => "Outputs",
            Step::Game => "Game",
            Step::Build => "Build",
        }
    }

    pub fn index(self) -> usize {
        Step::ALL.iter().position(|&step| step == self).unwrap_or(0)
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

/// The wizard: a project in memory and the step shown.
pub struct Wizard {
    project: Project,
    /// Where the project file is, once it is opened or saved.
    saved: Option<PathBuf>,
    /// What the packager found in each place, in the project's order.
    summaries: Vec<PlaceSummary>,
    step: Step,
    changed: bool,
    pub notice: Option<Notice>,
    /// Why the game's icon cannot be used, if it cannot.
    icon_problem: Option<String>,
    /// The prebuilt runtimes the outputs are made from.
    runtimes: PathBuf,
    /// Where the outputs go, if not `build` beside the project file.
    out: Option<PathBuf>,
    /// The build running now, if one is.
    running: Option<Running>,
    /// What the last build said, step by step.
    log: Vec<String>,
    /// How the last build ended.
    report: Option<Result<Report, String>>,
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
            step: Step::Start,
            changed: false,
            notice: None,
            icon_problem: None,
            runtimes: Runtimes::beside_this_program().folder,
            out: None,
            running: None,
            log: Vec::new(),
            report: None,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn step(&self) -> Step {
        self.step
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
        *self = Wizard::new();
        self.runtimes = runtimes;
        self.step = Step::Places;
    }

    /// Opens a project file, made by hand or by the wizard, with the packager's own
    /// reading and checks, and what it finds in each place.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        let path = &absolute(path);
        let project = match project::read(path) {
            Ok(project) => project,
            Err(error) => return self.refuse(error.to_string()),
        };
        let mut summaries = Vec::new();
        for place in &project.places {
            match inspect(&project.place_path(place)) {
                Ok((_, report)) => summaries.push(PlaceSummary::of(&report)),
                Err(message) => return self.refuse(message),
            }
        }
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
        self.summaries = summaries;
        self.step = Step::Places;
        self.changed = false;
        self.out = None;
        self.log.clear();
        self.report = None;
        let mut message = format!("Opened {}.", path.display());
        if !notes.is_empty() {
            message.push_str(&format!(
                " Kept as written, and not changed here: {}.",
                notes.join(", ")
            ));
        }
        self.done(message);
        Ok(())
    }

    /// Adds a place file to the game, if the packager reads it as a place. The
    /// first place is the start place, and names the game if it has no name yet.
    pub fn add_place(&mut self, path: &Path) -> Result<(), String> {
        let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        };
        if self
            .project
            .places
            .iter()
            .any(|place| same(&self.project.place_path(place), path))
        {
            return self.refuse(format!(
                "{} is already one of the game's places",
                path.display()
            ));
        }
        let report = match inspect(path) {
            Ok((_, report)) => report,
            Err(message) => return self.refuse(message),
        };
        let id = self
            .project
            .places
            .iter()
            .map(|place| place.id + 1)
            .max()
            .unwrap_or(1);
        let first = self.project.places.is_empty();
        let file = self.relative(path);
        self.project.places.push(PlaceEntry {
            id,
            file,
            start: first,
            max_players: project::DEFAULT_MAX_PLAYERS,
        });
        self.summaries.push(PlaceSummary::of(&report));
        if self.project.name.trim().is_empty() {
            if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                if project::check_name(stem).is_ok() {
                    self.project.name = stem.to_owned();
                }
            }
        }
        self.changed = true;
        self.done(format!("Added {}.", path.display()));
        Ok(())
    }

    /// Takes a place out of the game. If it was the start place, the first place
    /// left is.
    pub fn remove_place(&mut self, index: usize) {
        if index >= self.project.places.len() {
            return;
        }
        let removed = self.project.places.remove(index);
        self.summaries.remove(index);
        if removed.start {
            if let Some(first) = self.project.places.first_mut() {
                first.start = true;
            }
        }
        self.changed = true;
    }

    /// Makes a place the one players start in.
    pub fn set_start(&mut self, index: usize) {
        if index >= self.project.places.len() || self.project.places[index].start {
            return;
        }
        for (i, place) in self.project.places.iter_mut().enumerate() {
            place.start = i == index;
        }
        self.changed = true;
    }

    /// Gives a place the id teleports name it by; each place has its own.
    pub fn set_place_id(&mut self, index: usize, id: u64) -> Result<(), String> {
        if index >= self.project.places.len() || self.project.places[index].id == id {
            return Ok(());
        }
        if id > u64::from(u32::MAX) {
            return self.refuse(format!("a place's id is from 0 to {}", u32::MAX));
        }
        if self.project.places.iter().any(|place| place.id == id) {
            return self.refuse(format!(
                "another place has the id {id}. Give each place its own id"
            ));
        }
        self.project.places[index].id = id;
        self.changed = true;
        Ok(())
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
        }
    }

    pub fn set_standalone(&mut self, how: Standalone) {
        self.set_outputs(|outputs| {
            outputs.standalone = how != Standalone::Off;
            outputs.attach = how == Standalone::Attached;
        });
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
    }

    /// What stops a step from going on, in the packager's words where it has them.
    pub fn problem(&self, step: Step) -> Option<String> {
        match step {
            Step::Places if self.project.places.is_empty() => {
                Some("Add the place files that make up the game.".to_owned())
            }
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
                players.or_else(|| {
                    let hosts = self.project.coordinator_for_hosts.as_deref()?;
                    project::check_coordinator_for_hosts(hosts)
                        .err()
                        .map(capitalise)
                })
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
                }),
            _ => None,
        }
    }

    /// Whether a step can be shown: every step before it has nothing stopping it.
    pub fn can_reach(&self, step: Step) -> bool {
        Step::ALL[..step.index()]
            .iter()
            .all(|&before| self.problem(before).is_none())
    }

    /// Starts the build of the project as it is saved, on a thread of its own, so
    /// that it builds what `placewright-cli build` would from the same file.
    pub fn start_build(&mut self) -> Result<(), String> {
        if self.running.is_some() {
            return self.refuse("a build is running already".to_owned());
        }
        if !self.can_reach(Step::Build) {
            return self.refuse("finish the steps before Build first".to_owned());
        }
        if self.saved.is_none() || self.changed {
            return self.refuse("save the project before building it".to_owned());
        }
        self.log.clear();
        self.report = None;
        self.notice = None;
        self.running = Some(Running::start(
            self.project.clone(),
            self.runtimes.clone(),
            self.out_folder(),
        ));
        Ok(())
    }

    /// Takes what the running build has said; called each frame. Whether a build is
    /// still running.
    pub fn poll_build(&mut self) -> bool {
        let Some(running) = &mut self.running else {
            return false;
        };
        let (lines, done) = running.poll();
        self.log.extend(lines);
        match done {
            None => true,
            Some(result) => {
                self.running = None;
                match &result {
                    Ok(report) => self.done(format!("Built into {}.", report.out.display())),
                    Err(why) => self.notice = Some(Notice::Refused(capitalise(why))),
                }
                self.report = Some(result);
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
        self.report.as_ref()
    }

    pub fn can_next(&self) -> bool {
        self.step != Step::Build && self.problem(self.step).is_none()
    }

    pub fn can_back(&self) -> bool {
        self.step != Step::Start
    }

    pub fn next(&mut self) {
        if self.can_next() {
            self.show(Step::ALL[self.step.index() + 1]);
        }
    }

    pub fn back(&mut self) {
        if self.can_back() {
            self.show(Step::ALL[self.step.index() - 1]);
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
    }

    /// Whether the project can be saved: the packager's own check of the file the
    /// wizard would write.
    pub fn check(&self) -> Result<(), String> {
        project::parse(&self.project.path, &self.project.to_toml())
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

    /// Saves the project file at `path`. Each place's file is written from the
    /// project file's folder when it is inside it, and in full otherwise. The text
    /// is checked by the packager before it is written.
    pub fn save_as(&mut self, path: &Path) -> Result<(), String> {
        let files: Vec<PathBuf> = self
            .project
            .places
            .iter()
            .map(|place| self.project.place_path(place))
            .collect();
        let icon = self.project.icon_path();
        let mut project = self.project.clone();
        project.path = path.to_owned();
        let folder = project.folder().to_owned();
        for (place, file) in project.places.iter_mut().zip(files) {
            place.file = relative_to(&folder, &file);
        }
        project.icon = icon.map(|icon| relative_to(&folder, &icon));
        let text = project.to_toml();
        let checked = match project::parse(path, &text) {
            Ok(checked) => checked,
            Err(error) => return self.refuse(error.to_string()),
        };
        if let Err(error) = std::fs::write(path, &text) {
            return self.refuse(format!("cannot write {}: {error}", path.display()));
        }
        self.project = checked;
        self.saved = Some(path.to_owned());
        self.changed = false;
        self.done(format!("Saved {}.", path.display()));
        Ok(())
    }

    /// Files dropped on the window: a project file is opened, anything else is
    /// added as a place.
    pub fn dropped(&mut self, paths: &[PathBuf]) {
        for path in paths {
            let is_project = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
            // Each one sets the notice, which is how a refusal is shown.
            let _ = if is_project {
                self.open(path)
            } else {
                if self.step == Step::Start {
                    self.step = Step::Places;
                }
                self.add_place(path)
            };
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

fn capitalise(message: &str) -> String {
    let mut chars = message.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect::<String>() + ".",
        None => String::new(),
    }
}
