//! The project's assets as the editor has them: what there is, what uses each, and what is
//! being done with them. Files are read and written on [a thread of their own](helper).

mod helper;
mod pictures;
mod renaming;
pub mod uploading;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use placewright_core::InstanceId;
use placewright_packager::naming::Unfinished;
use placewright_packager::{references, AssetKind};

pub use helper::Looked;
use helper::{Exported, Helper, News, Wish};
pub use pictures::{Pictures, SIDE};
use uploading::Uploading;

use crate::document::Document;
use crate::making::folder_name;
use crate::output::Level;
use crate::playing::Playing;
use crate::properties::{Kind, Property};
use crate::state::State;
use crate::values;

/// The panel's id.
pub const PANEL: &str = "assets";

/// What an asset is, as the panel sorts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sort {
    Image,
    Sound,
    Mesh,
    Animation,
    Video,
    Font,
    Model,
    Other,
}

impl Sort {
    pub const ALL: [Sort; 8] = [
        Sort::Image,
        Sort::Sound,
        Sort::Mesh,
        Sort::Animation,
        Sort::Video,
        Sort::Font,
        Sort::Model,
        Sort::Other,
    ];

    fn of(kind: AssetKind) -> Sort {
        match kind {
            AssetKind::Image | AssetKind::Clothing => Sort::Image,
            AssetKind::Sound => Sort::Sound,
            AssetKind::Mesh | AssetKind::Union => Sort::Mesh,
            AssetKind::Animation => Sort::Animation,
            AssetKind::Video => Sort::Video,
            AssetKind::Font => Sort::Font,
            AssetKind::Model | AssetKind::Module => Sort::Model,
        }
    }

    /// What several are called.
    pub fn name(self) -> &'static str {
        match self {
            Sort::Image => "Images",
            Sort::Sound => "Sounds",
            Sort::Mesh => "Meshes",
            Sort::Animation => "Animations",
            Sort::Video => "Videos",
            Sort::Font => "Fonts",
            Sort::Model => "Models",
            Sort::Other => "Other files",
        }
    }

    /// What one is called in a sentence.
    pub fn one(self) -> &'static str {
        match self {
            Sort::Image => "an image",
            Sort::Sound => "a sound",
            Sort::Mesh => "a mesh",
            Sort::Animation => "an animation",
            Sort::Video => "a video",
            Sort::Font => "a font",
            Sort::Model => "a model",
            Sort::Other => "a file",
        }
    }
}

/// Which assets the panel lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shows {
    #[default]
    All,
    Of(Sort),
    /// Those that nothing in the game names.
    Unused,
    /// What the game names and the project has no file for.
    Missing,
}

impl Shows {
    pub fn all() -> Vec<Shows> {
        let sorts = Sort::ALL.into_iter().map(Shows::Of);
        let mut all: Vec<Shows> = std::iter::once(Shows::All).chain(sorts).collect();
        all.extend([Shows::Unused, Shows::Missing]);
        all
    }

    pub fn name(self) -> &'static str {
        match self {
            Shows::All => "All assets",
            Shows::Of(sort) => sort.name(),
            Shows::Unused => "Used nowhere",
            Shows::Missing => "Missing",
        }
    }
}

/// An asset, or a file in the assets folder that can be none.
#[derive(Clone, Debug)]
pub struct Row {
    /// Its path in the assets folder, or what the game calls it where it has no file.
    pub name: String,
    /// What names it in a property or a script. Empty where nothing can.
    pub reference: String,
    /// Its file, with how long it was and when it was written.
    pub file: Option<(PathBuf, u64, Option<SystemTime>)>,
    /// Its path in the assets folder, if it is named by that and can have another.
    pub path: Option<String>,
    pub sort: Sort,
    /// Its type in words.
    pub about: String,
    /// Where it is named, each in words.
    pub uses: Vec<String>,
    /// Whether the project file lists it as one that is used all the same.
    pub added: bool,
    /// What is wrong with it.
    pub note: Option<String>,
}

impl Row {
    pub fn is_unused(&self) -> bool {
        self.file.is_some() && self.uses.is_empty() && !self.added
    }

    fn is_shown(&self, shows: Shows) -> bool {
        match shows {
            Shows::All => true,
            Shows::Of(sort) => self.sort == sort,
            Shows::Unused => self.is_unused(),
            Shows::Missing => self.file.is_none(),
        }
    }
}

/// The next asset that is clicked is given to a property.
#[derive(Clone)]
pub struct Giving {
    pub ids: Vec<InstanceId>,
    pub property: Property,
    pub sort: Sort,
}

/// Which assets a property can be given one of, if it is one that names an asset by its path.
pub fn wanted(property: &Property) -> Option<Sort> {
    if property.kind != Kind::Property {
        return None;
    }
    match references::kind_of(Some(&property.class), &property.name)? {
        kind @ (AssetKind::Image
        | AssetKind::Sound
        | AssetKind::Mesh
        | AssetKind::Animation
        | AssetKind::Video) => Some(Sort::of(kind)),
        _ => None,
    }
}

/// What was listed last: for which look, search and choice, and which rows that was.
type Found = ((u64, String, Shows), Rc<[usize]>);

#[derive(Default)]
pub struct Assets {
    helper: Option<Helper>,
    /// The project it is of, by its `placewright.toml`.
    game: Option<PathBuf>,
    pub looked: Looked,
    /// Another once a file of the assets folder is.
    pub(crate) content: u64,
    pub pictures: Pictures,
    pub search: String,
    pub shows: Shows,
    /// The one whose details are shown, by its name.
    pub chosen: Option<String>,
    /// Whether the list is to be moved to it.
    pub(crate) reveal: bool,
    pub giving: Option<Giving>,
    /// What is being done that everything else waits for.
    pub(crate) busy: Option<&'static str>,
    /// Whether anyone is looking at them, and whether the helper knows.
    pub(crate) in_sight: bool,
    looking: bool,
    /// A rename that was cut short, and the one that was asked about.
    unfinished: Option<Unfinished>,
    asked: Option<Unfinished>,
    found: Option<Found>,
    /// The path it gets, while one is being renamed.
    renamed: Option<String>,
    /// Counts what was heard from the helper and the upload.
    pub(crate) heard: u64,
    looks: u64,
    pub uploading: Uploading,
}

impl Assets {
    /// The project whose assets these are, if one is open.
    pub fn game(&self) -> Option<&Path> {
        self.game.as_deref()
    }

    /// Whether anything is still to come: from the files, a picture or an upload.
    pub fn waits(&self) -> bool {
        self.helper.as_ref().is_some_and(Helper::waits)
            || self.pictures.waits()
            || self.uploading.waits()
    }

    fn wish(&mut self, wish: Wish) {
        if let Some(helper) = &mut self.helper {
            helper.wish(wish);
        }
    }

    pub fn row(&self, name: &str) -> Option<&Row> {
        self.looked.rows.iter().find(|row| row.name == name)
    }

    /// The rows that are listed, by where each is among all.
    pub fn listed(&mut self) -> Rc<[usize]> {
        let key = (self.looks, self.search.clone(), self.shows);
        if let Some((was, found)) = &self.found {
            if *was == key {
                return Rc::clone(found);
            }
        }
        let wanted = self.search.trim().to_lowercase();
        let rows = self.looked.rows.iter().enumerate();
        let found: Rc<[usize]> = rows
            .filter(|(_, row)| row.is_shown(self.shows))
            .filter(|(_, row)| wanted.is_empty() || row.name.to_lowercase().contains(&wanted))
            .map(|(at, _)| at)
            .collect();
        self.found = Some((key, Rc::clone(&found)));
        found
    }

    /// Turns to the project that is open, and lets go of the last one's.
    fn turn_to(&mut self, game: Option<&Path>) -> Result<(), String> {
        if self.game.as_deref() == game {
            return Ok(());
        }
        // An upload that is under way goes on, and the pictures are of files anywhere.
        *self = Assets {
            game: game.map(Path::to_owned),
            pictures: std::mem::take(&mut self.pictures),
            heard: self.heard + 1,
            looks: self.looks + 1,
            uploading: std::mem::take(&mut self.uploading).of_another(),
            in_sight: self.in_sight,
            ..Assets::default()
        };
        if let Some(game) = game {
            self.helper = Some(Helper::start(game.to_owned())?);
        }
        Ok(())
    }
}

impl State {
    /// Hears what came of the assets since the last time.
    pub(crate) fn tick_assets(&mut self) {
        let edited = self.playing.as_ref().and_then(Playing::edited);
        let game = edited.or(self.document.as_ref()).and_then(Document::game);
        if let Err(why) = self.assets.turn_to(game) {
            self.output.say(Level::Error, why);
        }
        let looking = self.assets.in_sight || self.assets.uploading.open;
        if looking != self.assets.looking && self.assets.helper.is_some() {
            self.assets.looking = looking;
            self.assets.wish(Wish::Look(looking));
        }
        let news = self.assets.helper.as_mut().map(Helper::poll);
        for news in news.unwrap_or_default() {
            self.assets.heard += 1;
            self.hear(news);
        }
        self.ask_to_finish_rename();
        self.tick_upload();
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Watched(content, unfinished) => {
                self.assets.content = content;
                if unfinished.is_none() {
                    self.assets.asked = None;
                }
                self.assets.unfinished = unfinished;
            }
            News::Looked(looked) => {
                let failed = looked.failed.clone();
                if let Some(why) = failed.filter(|_| self.assets.looked.failed != looked.failed) {
                    self.output.say(Level::Error, why);
                }
                self.assets.looked = *looked;
                self.assets.looks += 1;
            }
            News::Added(all) => self.hear_added(all),
            News::Planned { from, to, plan } => self.ask_to_rename(&from, &to, plan),
            News::Renamed(done) => self.hear_renamed(done),
            News::Exported(done) => self.hear_exported(done),
            News::Done => {}
        }
    }

    /// Takes what was dropped on the window: a project or a place is opened, and anything
    /// else added to the assets of the project that is open.
    pub(crate) fn take_dropped(&mut self, files: Vec<PathBuf>) {
        let opens = |path: &PathBuf| self.assets.game.is_none() || is_opened(path);
        match files.iter().find(|path| opens(path)) {
            Some(path) => self.open(path.clone()),
            None if files.is_empty() => {}
            None => self.add_assets(files),
        }
    }

    /// Copies files into the project's assets folder, and shows them in the panel.
    pub fn add_assets(&mut self, files: Vec<PathBuf>) {
        if self.assets.helper.is_none() {
            let words = "Assets are added to a project, and none is open";
            self.output.say(Level::Warning, words);
            return;
        }
        self.show_panel(PANEL);
        self.assets.wish(Wish::Add(files));
    }

    fn hear_added(&mut self, all: Vec<Result<String, String>>) {
        let mut first = None;
        for added in all {
            match added {
                Ok(path) => {
                    self.output.say(Level::Plain, format!("added {path}"));
                    first = first.or(Some(path));
                }
                Err(why) => self.output.say(Level::Error, why),
            }
        }
        if let Some(path) = first {
            self.assets.search.clear();
            let sort = self.assets.row(&path).map(|row| row.sort);
            if self.assets.shows != Shows::All && Some(self.assets.shows) != sort.map(Shows::Of) {
                self.assets.shows = Shows::All;
            }
            self.assets.chosen = Some(path);
            self.assets.reveal = true;
        }
    }

    /// Gives a property the next asset that is clicked in the panel.
    pub fn give_asset(&mut self, ids: Vec<InstanceId>, property: Property, sort: Sort) {
        self.assets.shows = Shows::Of(sort);
        self.assets.search.clear();
        self.assets.giving = Some(Giving {
            ids,
            property,
            sort,
        });
        self.show_panel(PANEL);
    }

    /// Hears that an asset was clicked: it is given to the property that waits for one, or
    /// its details are shown.
    pub fn choose_asset(&mut self, name: &str) {
        let Some(giving) = self.assets.giving.take() else {
            self.assets.chosen = Some(name.to_owned());
            return;
        };
        let Some(row) = self.assets.row(name) else {
            return;
        };
        let of = &giving.property.name;
        if row.sort != giving.sort || row.reference.is_empty() {
            let words = format!("{of} is to be {}", giving.sort.one());
            self.output.say(Level::Error, words);
            return;
        }
        let reference = row.reference.clone();
        self.assets.chosen = Some(name.to_owned());
        self.set_asset(&giving.ids, &giving.property, &reference);
    }

    /// Gives a property an asset by what names it, or none by nothing.
    pub fn set_asset(&mut self, ids: &[InstanceId], property: &Property, reference: &str) {
        let (Some(of), Some(document)) = (&property.value_type, &self.document) else {
            return;
        };
        match values::read(document.model().class_db(), of, reference) {
            Ok(value) => self.set_property(ids, property, &value),
            Err(why) => {
                let words = format!("{}: {why}", property.name);
                self.output.say(Level::Error, words);
            }
        }
    }

    /// Writes the place that is open out as a place file, with the ids its assets have with
    /// the owner who is chosen in the upload window.
    pub fn export(&mut self, file: PathBuf) {
        if !self.save() {
            let words = "The place is not exported: not all that was changed is saved";
            self.output.say(Level::Error, words);
            return;
        }
        let Some(place) = self.path().map(Path::to_owned) else {
            return;
        };
        let file = match file.extension() {
            Some(_) => file,
            None => file.with_extension("rbxl"),
        };
        let to = self.assets.uploading.to();
        self.assets.uploading.exported = None;
        self.assets.wish(Wish::Export { place, to, file });
    }

    fn hear_exported(&mut self, done: Result<Exported, String>) {
        let (level, words) = match done {
            Ok(Exported { file, turned, left }) => {
                let ids = match turned {
                    1 => "1 path became an id".to_owned(),
                    turned => format!("{turned} paths became ids"),
                };
                for line in &left {
                    self.output.say(Level::Warning, format!("left {line}"));
                }
                let more = match left.len() {
                    0 => String::new(),
                    1 => ". 1 thing to look at is in the output".to_owned(),
                    more => format!(". {more} things to look at are in the output"),
                };
                let name = folder_name(&file);
                (Level::Plain, format!("wrote {name}: {ids}{more}"))
            }
            Err(why) => (Level::Error, format!("The place is not exported: {why}")),
        };
        self.output.say(level, words.clone());
        self.assets.uploading.exported = Some((level, words));
    }
}

/// Whether a file that is dropped is a place or a project, which are opened and not added.
fn is_opened(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default();
    let name = name.to_string_lossy().to_lowercase();
    let endings = [".rbxl", ".rbxlx", ".project.json", ".toml"];
    path.is_dir() || endings.iter().any(|ending| name.ends_with(ending))
}

/// A size as a person reads it.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        bytes => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}
