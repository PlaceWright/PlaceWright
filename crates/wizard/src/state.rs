//! The wizard's state and what it does, with no window: the project in memory, the
//! step shown, and what stops a step from going on. The screens draw this and call
//! its functions; the tests call them directly.
//!
//! Every answer is a field of the project file, kept in a packager [`Project`], and
//! the file is written by [`Project::to_toml`], so a field the wizard does not know
//! is kept when it saves.

mod place_ids;

use std::path::{Path, PathBuf};

use placewright_pack::image::Effort;
use placewright_packager::assets::{id_of_file, Status};
use placewright_packager::outputs::Runtimes;
use placewright_packager::project::{
    self, GameOptions, Hosting, PlaceEntry, Project, Saves, AGENTS_NEED_COORDINATOR,
    CLIENT_NEEDS_COORDINATOR, FILE_NAME, MOST_PLAYERS,
};
use placewright_packager::{icon, ids, inspect, PlaceReport, Resolution};

use crate::assets::{Assets, Services, Typed};
use crate::build::{Report, Running};

pub use place_ids::PlaceId;
use place_ids::PlaceIds;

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
    /// The assets the places name, and the files for them.
    Assets,
    /// What to build, and how the game is hosted.
    Outputs,
    /// The game's name, icon and version, its window and core menu, and where saves go.
    Game,
    /// The build, its log and the packager's report.
    Build,
}

impl Step {
    pub const ALL: [Step; 6] = [
        Step::Start,
        Step::Places,
        Step::Assets,
        Step::Outputs,
        Step::Game,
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
    /// The packager's report of each place, in the project's order.
    reports: Vec<PlaceReport>,
    ids: PlaceIds,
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
            reports: Vec::new(),
            ids: PlaceIds::default(),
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
        let mut assets = std::mem::take(&mut self.assets);
        assets.start_again();
        let effort = self.effort;
        *self = Wizard::new();
        self.runtimes = runtimes;
        self.effort = effort;
        self.assets = assets;
        self.step = Step::Places;
    }

    /// Opens a project file, made by hand or by the wizard, with the packager's own
    /// reading and checks, and what it finds in each place.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        let path = &absolute(path);
        let project = match project::read_unfinished(path) {
            Ok(project) => project,
            Err(error) => return self.refuse(error.to_string()),
        };
        let mut summaries = Vec::new();
        let mut reports = Vec::new();
        for place in &project.places {
            match inspect(&project.place_path(place)) {
                Ok((_, report)) => {
                    summaries.push(PlaceSummary::of(&report));
                    reports.push(report);
                }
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
        self.reports = reports;
        // An id the file lacks and the scripts tell is a change to save.
        self.changed = self.take_ids_given();
        self.assets.start_again();
        self.step = Step::Places;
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
        self.look_at_assets()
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
        let first = self.project.places.is_empty();
        let file = self.relative(path);
        self.project.places.push(PlaceEntry {
            id: project::NO_ID,
            file,
            start: first,
            max_players: project::DEFAULT_MAX_PLAYERS,
        });
        self.summaries.push(PlaceSummary::of(&report));
        self.reports.push(report);
        self.place_id_added();
        if self.project.name.trim().is_empty() {
            if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                if project::check_name(stem).is_ok() {
                    self.project.name = stem.to_owned();
                }
            }
        }
        self.changed = true;
        self.done(format!("Added {}.", path.display()));
        self.look_at_assets()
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
        if removed.start {
            if let Some(first) = self.project.places.first_mut() {
                first.start = true;
            }
        }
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
        self.changed = true;
        self.place_ids_changed();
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

    /// How the window of the single-player game and the client is.
    pub fn set_options(&mut self, options: GameOptions) {
        if self.project.options != options {
            self.project.options = options;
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

    /// Looks again at the assets the places name and the files the folder holds.
    pub fn look_at_assets(&mut self) -> Result<(), String> {
        let saved = self.saved.is_some();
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
    }

    /// What stops a step from going on, in the packager's words where it has them.
    pub fn problem(&self, step: Step) -> Option<String> {
        match step {
            Step::Places if self.project.places.is_empty() => {
                Some("Add the place files that make up the game.".to_owned())
            }
            Step::Places => (0..self.project.places.len()).find_map(|index| {
                let problem = self.place_id(index)?.problem?;
                let file = &self.project.places[index].file;
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                Some(format!("{name}: {problem}"))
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
            self.effort,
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
                    Ok(report) if report.made == 0 => {
                        self.notice = Some(Notice::Refused(format!(
                            "Nothing was built: the runtimes it needs are not in {}. Choose \
                             the runtimes folder that came with PlaceWright, and build again.",
                            self.runtimes.display()
                        )));
                    }
                    Ok(report) if report.skipped > 0 => self.done(format!(
                        "Built into {}, but not all of it: the report says what was skipped.",
                        report.out.display()
                    )),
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
        if step == Step::Assets {
            // A folder that cannot be read is told of by the notice it sets.
            let _ = self.look_at_assets();
        }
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
        // Saved in another folder, the project still reads the assets folder it had.
        if self.saved.is_some() && absolute(&folder) != absolute(self.project.folder()) {
            project.assets = relative_to(&folder, &self.project.assets_folder());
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
        self.look_at_assets()
    }

    /// Files dropped on the window: a project file is opened, and anything else is
    /// added as a place; on the Assets step, a file named for an asset's id is attached
    /// to it.
    pub fn dropped(&mut self, paths: &[PathBuf]) {
        for path in paths {
            let is_project = path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"));
            let id = id_of_file(path).filter(|_| self.step == Step::Assets);
            // Each one sets the notice, which is how a refusal is shown.
            let _ = if is_project {
                self.open(path)
            } else if let Some(id) = id {
                self.attach_asset(id, path)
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

/// How many ids that were not added a notice names.
const SAID: usize = 4;

pub(crate) fn plural(count: usize, one: &'static str, more: &'static str) -> &'static str {
    if count == 1 {
        one
    } else {
        more
    }
}

fn capitalise(message: &str) -> String {
    let mut chars = message.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect::<String>() + ".",
        None => String::new(),
    }
}
