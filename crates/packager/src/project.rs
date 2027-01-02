//! The project file, `placewright.toml`: what a game's place files do not say.
//!
//! It is read twice from the same text: once with the positions of every key and
//! value, to check it and to name the line of anything wrong, and once as a document
//! that can be changed and written back with everything it holds kept, comments and
//! fields this version does not know among them. The wizard changes a project that
//! way.

mod android;
mod player_data;
mod purchases;
mod relay;
mod store_page;

use std::collections::BTreeSet;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

pub use android::{check_android, fingerprints_in, Android, DEFAULT_ANDROID_KEY_FOLDER};
pub use placewright_apk::Fingerprints;
pub use placewright_pack::{GameOptions, Logins, Saves};
use placewright_payments::{Provider, Use};
use placewright_roles::Platform;
pub use purchases::{
    check_currency, check_worth, id_text, list_of, subscription_id, Paid, Purchases, Told,
    MOST_ROBUX, MOST_SALE_NAME,
};
pub use relay::{Deployed, Deployment, Relay, Standing};
pub use store_page::{shortened, StorePage};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike};

use crate::asset_refs::ids::{self, Sure};
use crate::shipping::outputs;

/// The project file's name.
pub const FILE_NAME: &str = "placewright.toml";

/// The largest id a place or a game may have, 2^53 - 1: the largest whole number a
/// script holds exactly.
pub const LARGEST_ID: u64 = (1 << 53) - 1;

/// The id of a place that has none yet.
pub const NO_ID: u64 = 0;

/// The id of a game's one place when the project does not say.
pub const ONLY_ID: u64 = 1;

/// The players a place's server takes when the project does not say.
pub const DEFAULT_MAX_PLAYERS: u32 = 50;

/// The most players a project may give a place's server.
pub const MOST_PLAYERS: u32 = 700;

/// Where the game key is kept when the project does not say, from the project
/// file's folder.
pub const DEFAULT_KEY_FOLDER: &str = "game-key";

/// Where the server output keeps the game's saved data when the project does not
/// say, from the server's folder.
pub const DEFAULT_SAVES: &str = "save";

/// The port of the server's admin panel when the project does not say.
pub const DEFAULT_ADMIN_PORT: u16 = 50443;

/// Where the files for the project's assets are kept when it does not say, from the
/// project file's folder.
pub const DEFAULT_ASSETS: &str = "assets";

/// What `game.player-saves` starts with for a folder beside the game's exe rather
/// than in the player's application data.
pub const BESIDE: &str = "./";

/// The game's version when the project does not say, as the exe's version
/// information shows it.
pub const DEFAULT_VERSION: &str = "1.0";

/// What an example project file holds, given in the error for a file with none of
/// it.
pub const EXAMPLE: &str = r#"[game]
name = "My Game"

[[places]]
id = 1
file = "My Game.rbxl"
start = true

[outputs]
standalone = true"#;

/// A project, read and checked.
#[derive(Clone, Debug)]
pub struct Project {
    /// The project file.
    pub path: PathBuf,
    /// The game's name, which its outputs carry.
    pub name: String,
    /// The game's id, which its saved data and tickets are kept under.
    pub game_id: u64,
    /// The folder the game key is kept in, from the project file's folder.
    pub key: PathBuf,
    /// The game's icon, a square PNG, from the project file's folder: on the
    /// executables built and on the game's window.
    pub icon: Option<PathBuf>,
    /// The game's translations, a CSV file as the site's localisation page exports,
    /// from the project file's folder: a table in every place.
    pub translations: Option<PathBuf>,
    /// Where the hosted game's server keeps its saved data, from the server's own
    /// folder; `save` when the project does not say.
    pub saves: Option<String>,
    /// Where the single-player game and the client keep a player's saves: a folder
    /// in the player's application data or beside the game's exe. Without one, the
    /// folder named for the game in the player's application data.
    pub player_saves: Option<Saves>,
    /// The game's version, one to four whole numbers separated by dots, which its
    /// exes' version information carries; [`DEFAULT_VERSION`] when not given.
    pub version: Option<String>,
    /// The places, in the order the file gives them.
    pub places: Vec<PlaceEntry>,
    /// Which outputs to build.
    pub outputs: Outputs,
    /// What the outputs for Android are made with.
    pub android: Android,
    /// What the game's page in a store says.
    pub store_page: StorePage,
    /// The keys of the data stores that are about one player, beside those found in the
    /// scripts.
    pub player_data: Vec<placewright_roles::PlayerKeys>,
    /// The address players' clients join the hosted game at, `https://host:port`:
    /// written into the client output's join file. The client output needs it.
    pub coordinator: Option<String>,
    /// Whether the hosted game's server runs on one machine or is spread over
    /// several: a coordinator and host machines.
    pub hosting: Hosting,
    /// How much smaller the images of the packs are made, at what loss.
    pub compression: Compress,
    /// The address the host machines join the coordinator at, if not
    /// [`Project::coordinator`], as on a network of the hosts' own.
    pub coordinator_for_hosts: Option<String>,
    /// Whether the client and the host machines join only a coordinator that holds the
    /// game key, and never one with a public certificate for its name instead.
    pub locked_down: bool,
    /// Whether the hosted game's server has its admin panel, which opens once the host sets
    /// a password.
    pub admin_panel: bool,
    /// The port the admin panel listens on; [`Project::admin_port`] when not given. One
    /// that cannot be is refused by [`Project::check_admin_port`].
    pub admin_port: Option<u32>,
    /// The developer's signing command, run on the exe with the pack attached: each
    /// word, `{file}` standing for the exe, which is added at the end if no word
    /// holds it.
    pub sign: Option<Vec<String>>,
    /// The folder of files for the project's assets, from the project file's folder;
    /// see [`crate::asset_refs::assets`].
    pub assets: PathBuf,
    /// The developer's `ffmpeg`, which converts videos, from the project file's folder;
    /// without one it is looked for on the PATH. See [`crate::asset_refs::videos`].
    pub ffmpeg: Option<PathBuf>,
    /// The assets the developer adds by hand, by id, in the order added: those the places
    /// do not name in a way that can be read.
    pub extra_ids: Vec<u64>,
    /// The ids of possible assets the developer says are none.
    pub skipped_ids: Vec<u64>,
    /// Font files for the characters a text's own font lacks, from the project file's
    /// folder, the first that has one before the others.
    pub fallback_fonts: Vec<PathBuf>,
    /// How the window of the single-player game and the client is: whether it has the
    /// core menu, and whether it starts filling the screen.
    pub options: GameOptions,
    /// How players may log in.
    pub logins: Logins,
    /// What players may choose of how they look, and what everyone wears.
    pub avatar: Avatar,
    /// How players pay for what the game sells, and what that is.
    pub purchases: Purchases,
    /// What the file says that is not acted on: fields kept for a later version,
    /// and fields this version does not know, each with its line.
    pub notes: Vec<Note>,
    document: DocumentMut,
}

/// One place of the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceEntry {
    /// The place's id, which teleports name it by. [`NO_ID`] is one not given yet, in a
    /// project of several places; [`read`] and [`parse`] refuse it.
    pub id: u64,
    /// The place file, or the `.project.json` of a place that is a folder, or that folder,
    /// from the project file's folder.
    pub file: PathBuf,
    /// The place file that the project folder is laid over, from the project file's folder.
    pub world: Option<PathBuf>,
    /// Whether players start in this place.
    pub start: bool,
    /// How many players one server of this place takes.
    pub max_players: u32,
}

/// The table `[avatar]`: how the game's players look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Avatar {
    /// Whether players choose how they look.
    pub choose: bool,
    /// The id of the outfit everyone wears, which a choice is worn over.
    pub everyone: Option<u64>,
    /// Whether the engine's own hair, faces and clothes are offered.
    pub originals: bool,
    /// Whether the colour of the skin is.
    pub colors: bool,
    /// Whether height and width are.
    pub size: bool,
    /// The game's own things to choose, by asset id, in the order of [`Avatar::LISTS`].
    pub offered: [Vec<u64>; 5],
}

impl Avatar {
    /// The lists of ids a game offers: each one's field, and what it is in the pack's
    /// offer, as `placewright_players::appearance::choice` reads it.
    pub const LISTS: [(&'static str, &'static str); 5] = [
        ("hair", "Hair"),
        ("faces", "Faces"),
        ("shirts", "Shirts"),
        ("pants", "Pants"),
        ("accessories", "Accessories"),
    ];

    /// The offer as a pack holds it, if players choose.
    pub(crate) fn offer(&self) -> Option<serde_json::Value> {
        let mut offer = serde_json::json!({
            "Originals": self.originals,
            "Colors": self.colors,
            "Size": self.size,
        });
        for ((_, key), ids) in Avatar::LISTS.iter().zip(&self.offered) {
            offer[*key] = ids.as_slice().into();
        }
        self.choose.then_some(offer)
    }
}

impl Default for Avatar {
    fn default() -> Self {
        Avatar {
            choose: true,
            everyone: None,
            originals: true,
            colors: true,
            size: true,
            offered: Default::default(),
        }
    }
}

/// Which outputs to build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outputs {
    /// The single-player game: one program holding every role.
    pub standalone: bool,
    /// The platforms the single-player game is made for: `standalone-windows`,
    /// `standalone-linux` and `standalone-android`.
    pub standalone_windows: bool,
    pub standalone_linux: bool,
    pub standalone_android: bool,
    /// The client for players of a hosted game.
    pub client: bool,
    /// The platforms the client is made for: `client-windows`, `client-linux` and
    /// `client-android`.
    pub client_windows: bool,
    pub client_linux: bool,
    pub client_android: bool,
    /// The server executables and the server pack.
    pub server: bool,
    /// The platforms the server is made for: `server-windows` and `server-linux`.
    pub server_windows: bool,
    pub server_linux: bool,
    /// The browser client's files.
    pub browser: bool,
    /// Attach the pack into the single-player exe, rather than beside it. The Linux
    /// program always has it attached.
    pub attach: bool,
}

impl Outputs {
    /// The ways the game is played with these: on the developer's servers, on the player's
    /// machine alone, or both.
    pub fn uses(&self) -> Vec<Use> {
        let hosted = self.client || self.server || self.browser;
        let ways = [(hosted, Use::Hosted), (self.standalone, Use::Alone)];
        ways.into_iter()
            .filter_map(|(on, way)| on.then_some(way))
            .collect()
    }

    /// The ways of playing these have for players on one of `platforms`. Where a server is
    /// made alone, its client is made elsewhere and may be for any of them.
    pub fn uses_on(&self, platforms: &[Platform]) -> Vec<Use> {
        let any = |outputs: Outputs| {
            let on = outputs.platforms();
            on.iter().any(|platform| platforms.contains(platform))
        };
        let alone = Outputs {
            client: false,
            browser: false,
            ..*self
        };
        let hosted = Outputs {
            standalone: false,
            ..*self
        };
        let is_server_alone = self.server && !self.client && !self.browser;
        let ways = [
            (is_server_alone || any(hosted), Use::Hosted),
            (any(alone), Use::Alone),
        ];
        ways.into_iter()
            .filter_map(|(on, way)| on.then_some(way))
            .collect()
    }

    /// Whether the single-player game is made for a computer, and the client is.
    pub fn for_computers(&self) -> (bool, bool) {
        (
            self.standalone && (self.standalone_windows || self.standalone_linux),
            self.client && (self.client_windows || self.client_linux),
        )
    }

    /// Whether the single-player game is made for Android, and the client is.
    pub fn for_android(&self) -> (bool, bool) {
        (
            self.standalone && self.standalone_android,
            self.client && self.client_android,
        )
    }

    /// What the players of these play on. Those of a server alone are not known: their
    /// client is made elsewhere.
    pub fn platforms(&self) -> Vec<Platform> {
        let either = |(alone, client)| alone || client;
        let all = [
            (either(self.for_computers()), Platform::Desktop),
            (self.browser, Platform::Browser),
            (either(self.for_android()), Platform::Android),
        ];
        all.into_iter()
            .filter_map(|(on, platform)| on.then_some(platform))
            .collect()
    }
}

impl Default for Outputs {
    fn default() -> Self {
        Outputs {
            standalone: true,
            standalone_windows: true,
            standalone_linux: true,
            standalone_android: false,
            client: false,
            client_windows: true,
            client_linux: true,
            client_android: false,
            server: false,
            server_windows: true,
            server_linux: true,
            browser: false,
            attach: false,
        }
    }
}

/// How the hosted game's server is laid out over machines: `outputs.hosting`, named
/// for the server commands it is run with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hosting {
    /// `placewright-server run` on one machine: the coordinator and its game servers.
    #[default]
    Run,
    /// `placewright-server coordinator` on one machine, and `agent` on each host
    /// machine, which runs the game servers.
    Agents,
}

impl Hosting {
    /// The value a project file gives it by.
    pub fn text(self) -> &'static str {
        match self {
            Hosting::Run => "run",
            Hosting::Agents => "agents",
        }
    }
}

/// How much smaller a build makes one kind of content, at what loss. What each level does
/// to a kind is said where that kind is made: [`Compress`] names the three.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Compression {
    /// Nothing is lost.
    None,
    /// What is lost is not to be noticed.
    #[default]
    Minimal,
    /// What is lost can be found by looking or listening for it.
    Medium,
    /// What is lost shows.
    High,
}

impl Compression {
    pub const ALL: [Compression; 4] = [
        Compression::None,
        Compression::Minimal,
        Compression::Medium,
        Compression::High,
    ];

    /// The value a project file gives it by.
    pub fn text(self) -> &'static str {
        match self {
            Compression::None => "none",
            Compression::Minimal => "minimal",
            Compression::Medium => "medium",
            Compression::High => "high",
        }
    }
}

/// How much smaller a build makes each kind of content: `outputs.compression` for all
/// three, or `image-compression`, `sound-compression` and `mesh-compression` there for
/// each. Whichever they are, a pack for a device that reads the ready forms holds no file
/// of an image or a mesh it has ready.
///
/// - **Images** go in the blocks a graphics card reads. `None`: those that come nearest.
///   `Minimal`: an image with nothing clear in it goes in blocks of half the bytes
///   wherever those come as near to it as any blocks must. `Medium`: every such image
///   does. `High`: and each image of over 256 pixels a side is held at half its width
///   and height.
/// - **Sounds** are written again as Ogg Vorbis, where that is smaller. `None`: no sound
///   is. `Minimal`: one that lost nothing yet, a WAV or FLAC file. `Medium` and `High`:
///   every sound, at fewer bits a second; `High` also holds no more than 32,000 samples
///   a second, and one channel of a sound heard only from a place in the world.
/// - **Meshes** ready to draw hold their corners in fewer bits. `None`: as their files
///   do. `Minimal`: places in 16 bits an axis. `Medium`: in 14. `High`: in 12.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Compress {
    pub images: Compression,
    pub sound: Compression,
    pub meshes: Compression,
}

impl Compress {
    /// The fields a project file gives each by, beside `compression` for them all.
    pub const FIELDS: [&'static str; 3] =
        ["image-compression", "sound-compression", "mesh-compression"];

    /// Every kind at one level.
    pub fn all(level: Compression) -> Compress {
        Compress {
            images: level,
            sound: level,
            meshes: level,
        }
    }

    /// The level every kind is at, where it is one.
    pub fn same(self) -> Option<Compression> {
        (self == Compress::all(self.images)).then_some(self.images)
    }

    /// Each kind's level, in the order of [`FIELDS`](Self::FIELDS).
    pub fn each(self) -> [Compression; 3] {
        [self.images, self.sound, self.meshes]
    }

    /// As `check` says it: one word where the kinds agree.
    pub fn text(self) -> String {
        match self.same() {
            Some(level) => level.text().to_owned(),
            None => format!(
                "images {}, sound {}, meshes {}",
                self.images.text(),
                self.sound.text(),
                self.meshes.text()
            ),
        }
    }
}

/// A field the file gives that this version does not act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The field, as a dotted path.
    pub field: String,
    /// Its line in the file.
    pub line: usize,
    /// Whether a later version reads it; otherwise it is not a field at all.
    pub later: bool,
}

/// Why a project file cannot be used: the file, the line if one is to blame, what
/// is wrong and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectError {
    pub file: PathBuf,
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "{}:{line}: {}", self.file.display(), self.message),
            None => write!(f, "{}: {}", self.file.display(), self.message),
        }
    }
}

impl std::error::Error for ProjectError {}

/// Every field, by table: whether this version reads it (`true`) or keeps it for a
/// later one (`false`).
const GAME_FIELDS: [(&str, bool); 8] = [
    ("name", true),
    ("id", true),
    ("key", true),
    ("icon", true),
    ("translations", true),
    ("saves", true),
    ("player-saves", true),
    ("version", true),
];
const PLACE_FIELDS: [(&str, bool); 5] = [
    ("id", true),
    ("file", true),
    ("world", true),
    ("start", true),
    ("max-players", true),
];
const OUTPUT_FIELDS: [(&str, bool); 24] = [
    ("standalone", true),
    ("standalone-windows", true),
    ("standalone-linux", true),
    ("standalone-android", true),
    ("client", true),
    ("client-windows", true),
    ("client-linux", true),
    ("client-android", true),
    ("server", true),
    ("server-windows", true),
    ("server-linux", true),
    ("browser", true),
    ("attach", true),
    ("sign", true),
    ("coordinator", true),
    ("hosting", true),
    ("coordinator-for-hosts", true),
    ("locked-down", true),
    ("admin-panel", true),
    ("admin-port", true),
    ("compression", true),
    ("image-compression", true),
    ("sound-compression", true),
    ("mesh-compression", true),
];
const ASSET_FIELDS: [(&str, bool); 5] = [
    ("folder", true),
    ("ffmpeg", true),
    ("extra-ids", true),
    ("skipped-ids", true),
    ("fallback-fonts", true),
];
const OPTION_FIELDS: [(&str, bool); 5] = [
    ("hide-core-menu", true),
    ("fullscreen", true),
    ("landscape", true),
    ("chat", true),
    ("player-list", true),
];
const LOGIN_FIELDS: [(&str, bool); 7] = [
    ("guest", true),
    ("steam", true),
    ("google", true),
    ("email", true),
    ("google-client", true),
    ("google-client-secret", true),
    ("google-web-client", true),
];
const AVATAR_FIELDS: [(&str, bool); 10] = [
    ("choose", true),
    ("everyone", true),
    ("originals", true),
    ("colors", true),
    ("size", true),
    ("hair", true),
    ("faces", true),
    ("shirts", true),
    ("pants", true),
    ("accessories", true),
];
const TABLES: [(&str, bool); 11] = [
    ("game", true),
    ("places", true),
    ("outputs", true),
    ("android", true),
    ("store-page", true),
    ("assets", true),
    ("options", true),
    ("login", true),
    ("avatar", true),
    ("purchases", true),
    ("player-data", true),
];

/// Reads and checks a project file. A place file it names must be there; whether it
/// is a place is found when it is loaded.
pub fn read(path: &Path) -> Result<Project, ProjectError> {
    read_with(path, Lacks::Nothing, placewright_payments::providers())
}

/// What a build needs that a project file may still lack.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lacks {
    Nothing,
    /// What the developer gets elsewhere: an Android app's id and Google Login's client ids.
    Ids,
    /// That, and the places' ids.
    PlaceIds,
}

/// Reads a project file as [`read`] does, but lets places have no id yet: each such one of
/// several has [`NO_ID`]. It is for what tells the developer the ids. An output for Android may
/// have no app id either, and Google Login no client id.
pub fn read_unfinished(path: &Path) -> Result<Project, ProjectError> {
    read_unfinished_among(path, placewright_payments::providers())
}

/// As [`read_unfinished`], of a game that may choose among these payment providers.
pub fn read_unfinished_among(
    path: &Path,
    providers: &[&'static dyn Provider],
) -> Result<Project, ProjectError> {
    read_with(path, Lacks::PlaceIds, providers)
}

fn read_with(
    path: &Path,
    lacks: Lacks,
    providers: &[&'static dyn Provider],
) -> Result<Project, ProjectError> {
    let text = std::fs::read_to_string(path).map_err(|error| ProjectError {
        file: path.to_owned(),
        line: None,
        message: format!(
            "cannot read the project file: {error}. Give the path of a {FILE_NAME} file"
        ),
    })?;
    let project = parse_with(path, &text, lacks, providers)?;
    let there = |what: &str, given: &Path, file: &Path, line: Option<usize>| {
        if file.is_file() {
            return Ok(());
        }
        Err(ProjectError {
            file: path.to_owned(),
            line,
            message: format!(
                "the {what} `{}` is not there (looked for {}). Give its path from the folder \
                 the project file is in",
                given.display(),
                file.display()
            ),
        })
    };
    if let (Some(given), Some(icon)) = (&project.icon, project.icon_path()) {
        there("icon", given, &icon, game_line(&text, "icon"))?;
    }
    if let (Some(given), Some(file)) = (&project.translations, project.translations_path()) {
        let line = game_line(&text, "translations");
        there("translations file", given, &file, line)?;
    }
    for font in &project.fallback_fonts {
        let line = text.lines().position(|line| {
            let line = line.trim_start();
            line.starts_with("fallback-fonts")
        });
        let file = project.folder().join(font);
        there("fallback font", font, &file, line.map(|line| line + 1))?;
    }
    for (entry, line) in project.places.iter().zip(place_lines(&text, "file")) {
        let file = project.place_path(entry);
        if !file.is_dir() {
            there("place file", &entry.file, &file, line)?;
        } else if placewright_project::project_file(&file) == file {
            return Err(ProjectError {
                file: path.to_owned(),
                line,
                message: format!(
                    "the place `{}` is a folder with no default.project.json (looked in {}). \
                     Add one, or name the folder's .project.json file",
                    entry.file.display(),
                    file.display()
                ),
            });
        }
    }
    let lines = place_lines(&text, "world");
    for (entry, line) in project.places.iter().zip(lines) {
        let (Some(given), Some(world)) = (&entry.world, project.world_path(entry)) else {
            continue;
        };
        if placewright_project::is_project(&world) {
            return Err(ProjectError {
                file: path.to_owned(),
                line,
                message: format!(
                    "the world `{}` is a project, and a world is taken from a place file. Give a \
                     .rbxl or .rbxlx file, or put what it holds in the place's own project by a \
                     `$path`",
                    given.display()
                ),
            });
        }
        there("world", given, &world, line)?;
    }
    Ok(project)
}

/// The line of a field of `[game]`, for the errors of [`read`].
fn game_line(text: &str, field: &str) -> Option<usize> {
    let document = toml_edit::Document::parse(text).ok()?;
    let game = document.as_table().get("game")?.as_table_like()?;
    let path = Path::new("");
    let providers = placewright_payments::providers();
    let checker = Checker {
        path,
        text,
        providers,
    };
    checker.value_line(game, field)
}

/// The line of a field of each `[[places]]` entry, or of the entry, for the errors of
/// [`read`].
fn place_lines(text: &str, field: &str) -> Vec<Option<usize>> {
    let Ok(document) = toml_edit::Document::parse(text) else {
        return Vec::new();
    };
    let places = document
        .as_table()
        .get("places")
        .and_then(Item::as_array_of_tables);
    places
        .map(|places| {
            places
                .iter()
                .map(|place| {
                    let span = place.get(field).and_then(Item::span).or(place.span());
                    span.map(|span| line_of(text, span.start))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Checks a project file's text. `path` is where it was read from: the errors name
/// it, and the places' files are found from its folder.
pub fn parse(path: &Path, text: &str) -> Result<Project, ProjectError> {
    parse_with(
        path,
        text,
        Lacks::Nothing,
        placewright_payments::providers(),
    )
}

/// As [`parse`], of a game that may choose among these payment providers. For checks of a
/// project with several, and with one that no game can choose yet.
pub fn parse_among(
    path: &Path,
    text: &str,
    providers: &[&'static dyn Provider],
) -> Result<Project, ProjectError> {
    parse_with(path, text, Lacks::Nothing, providers)
}

/// As [`parse_among`], of a project that is still being filled in: an output for Android may
/// have no app id yet, and Google Login no client id. A build takes neither.
pub fn parse_unfinished_among(
    path: &Path,
    text: &str,
    providers: &[&'static dyn Provider],
) -> Result<Project, ProjectError> {
    parse_with(path, text, Lacks::Ids, providers)
}

fn parse_with(
    path: &Path,
    text: &str,
    lacks: Lacks,
    providers: &[&'static dyn Provider],
) -> Result<Project, ProjectError> {
    let checker = Checker {
        path,
        text,
        providers,
    };
    let spanned = toml_edit::Document::parse(text).map_err(|error| {
        let line = error.span().map(|span| line_of(text, span.start));
        ProjectError {
            file: path.to_owned(),
            line,
            message: format!(
                "this is not TOML: {}. See https://toml.io for how it is written",
                error.message().trim_end_matches('\n')
            ),
        }
    })?;
    let document: DocumentMut = text
        .parse()
        .map_err(|_| checker.error(None, "cannot be read"))?;
    let root = spanned.as_table();
    if root.is_empty() {
        return Err(checker.error(
            None,
            &format!("the project file is empty. A project file holds at least:\n\n{EXAMPLE}"),
        ));
    }
    let mut notes = Vec::new();
    checker.note_fields(root, "", &TABLES, &mut notes);

    let game = checker.table(root, "game", true)?.expect("required");
    checker.note_fields(game, "game.", &GAME_FIELDS, &mut notes);
    let name = checker
        .string(
            game,
            "game",
            "name",
            "the game's name, as name = \"My Game\"",
        )?
        .ok_or_else(|| {
            checker.error(
                checker.table_line(root, "game"),
                "[game] has no name. Add one, as name = \"My Game\"",
            )
        })?;
    if let Err(message) = check_name(&name) {
        return Err(checker.error(checker.value_line(game, "name"), message));
    }
    let game_id = checker
        .integer(game, "game", "id", 0, LARGEST_ID)?
        .unwrap_or(0);
    let key = checker
        .string(game, "game", "key", "a folder, as key = \"game-key\"")?
        .unwrap_or_else(|| DEFAULT_KEY_FOLDER.to_owned());
    let icon = checker.string(
        game,
        "game",
        "icon",
        "a square PNG image, as icon = \"icon.png\"",
    )?;
    checker.not_empty(
        game,
        "game",
        "icon",
        &icon,
        "a square PNG image, as icon = \"icon.png\"",
    )?;
    let sheet = "a CSV file, as translations = \"translations.csv\"";
    let translations = checker.string(game, "game", "translations", sheet)?;
    checker.not_empty(game, "game", "translations", &translations, sheet)?;
    let saves = checker.string(game, "game", "saves", "a folder, as saves = \"save\"")?;
    checker.not_empty(
        game,
        "game",
        "saves",
        &saves,
        "a folder, as saves = \"save\"",
    )?;
    let player_saves = checker
        .string(
            game,
            "game",
            "player-saves",
            "a folder, as player-saves = \"My Game\"",
        )?
        .map(|text| check_player_saves(&text))
        .transpose()
        .map_err(|message| checker.error(checker.value_line(game, "player-saves"), message))?;
    let version = checker.string(game, "game", "version", "as version = \"1.2.3\"")?;
    if let Some(version) = &version {
        if let Err(message) = check_version(version) {
            return Err(checker.error(checker.value_line(game, "version"), message));
        }
    }

    let places = checker.places(root, lacks != Lacks::PlaceIds, &mut notes)?;

    let mut outputs = Outputs::default();
    let mut coordinator = None;
    let mut hosting = Hosting::default();
    let mut compression = Compress::default();
    let mut coordinator_for_hosts = None;
    let mut locked_down = false;
    let mut admin_panel = true;
    let mut admin_port = None;
    let mut sign = None;
    if let Some(table) = checker.table(root, "outputs", false)? {
        checker.note_fields(table, "outputs.", &OUTPUT_FIELDS, &mut notes);
        let flag = |field: &str, default: bool| {
            checker
                .boolean(table, "outputs", field)
                .map(|value| value.unwrap_or(default))
        };
        outputs = Outputs {
            standalone: flag("standalone", outputs.standalone)?,
            standalone_windows: flag("standalone-windows", outputs.standalone_windows)?,
            standalone_linux: flag("standalone-linux", outputs.standalone_linux)?,
            standalone_android: flag("standalone-android", outputs.standalone_android)?,
            client: flag("client", outputs.client)?,
            client_windows: flag("client-windows", outputs.client_windows)?,
            client_linux: flag("client-linux", outputs.client_linux)?,
            client_android: flag("client-android", outputs.client_android)?,
            server: flag("server", outputs.server)?,
            server_windows: flag("server-windows", outputs.server_windows)?,
            server_linux: flag("server-linux", outputs.server_linux)?,
            browser: flag("browser", outputs.browser)?,
            attach: flag("attach", outputs.attach)?,
        };
        coordinator = checker.string(
            table,
            "outputs",
            "coordinator",
            "the address players join at, as coordinator = \"https://play.example.com:50000\"",
        )?;
        if let Some(address) = &coordinator {
            if let Err(message) = check_coordinator(address) {
                return Err(checker.error(checker.value_line(table, "coordinator"), message));
            }
        }
        sign = checker.words(table, "outputs", "sign")?;
        let how = "\"run\", for `placewright-server run` on one machine, or \"agents\", for \
                   a coordinator with an agent on each host machine, as hosting = \"agents\"";
        hosting = match checker.string(table, "outputs", "hosting", how)?.as_deref() {
            None | Some("run") => Hosting::Run,
            Some("agents") => Hosting::Agents,
            Some(_) => {
                return Err(checker.error(
                    checker.value_line(table, "hosting"),
                    &format!("outputs.hosting must be {how}"),
                ))
            }
        };
        let level = |field: &str| -> Result<Option<Compression>, ProjectError> {
            let how =
                format!("\"none\", \"minimal\", \"medium\" or \"high\", as {field} = \"minimal\"");
            let Some(text) = checker.string(table, "outputs", field, &how)? else {
                return Ok(None);
            };
            match Compression::ALL.into_iter().find(|one| one.text() == text) {
                Some(one) => Ok(Some(one)),
                None => Err(checker.error(
                    checker.value_line(table, field),
                    &format!("outputs.{field} must be {how}"),
                )),
            }
        };
        let all = level("compression")?.unwrap_or_default();
        let [images, sound, meshes] = Compress::FIELDS;
        compression = Compress {
            images: level(images)?.unwrap_or(all),
            sound: level(sound)?.unwrap_or(all),
            meshes: level(meshes)?.unwrap_or(all),
        };
        locked_down = flag("locked-down", false)?;
        admin_panel = flag("admin-panel", true)?;
        if let Some(item) = table.get("admin-port") {
            let port = item.as_integer().and_then(|port| u16::try_from(port).ok());
            let Some(port) = port.filter(|port| *port != 0) else {
                let line = checker.value_line(table, "admin-port");
                return Err(checker.error(line, ADMIN_PORT_RANGE));
            };
            admin_port = Some(u32::from(port));
        }
        coordinator_for_hosts = checker.string(
            table,
            "outputs",
            "coordinator-for-hosts",
            "the address host machines join the coordinator at, as \
             coordinator-for-hosts = \"https://10.0.0.2:50000\"",
        )?;
        if let Some(address) = &coordinator_for_hosts {
            if let Err(message) = check_coordinator_for_hosts(address) {
                return Err(
                    checker.error(checker.value_line(table, "coordinator-for-hosts"), message)
                );
            }
        }
    }
    if let Err((field, message)) = check_outputs(&outputs) {
        let line = match (field, checker.table(root, "outputs", false)?) {
            (Some(field), Some(table)) => checker.value_line(table, field),
            _ => checker.table_line(root, "outputs"),
        };
        return Err(checker.error(line, message));
    }

    let android = checker.android(root, &outputs, lacks == Lacks::Nothing, &mut notes)?;
    let store_page = checker.store_page(root, &mut notes)?;
    let player_data = checker.player_data(root, &mut notes)?;

    let mut assets = None;
    let mut ffmpeg = None;
    let mut extra_ids = Vec::new();
    let mut skipped_ids = Vec::new();
    let mut fallback_fonts = Vec::new();
    if let Some(table) = checker.table(root, "assets", false)? {
        checker.note_fields(table, "assets.", &ASSET_FIELDS, &mut notes);
        assets = checker.string(
            table,
            "assets",
            "folder",
            "the folder of files for the game's assets, as folder = \"assets\"",
        )?;
        checker.not_empty(
            table,
            "assets",
            "folder",
            &assets,
            "a folder, as folder = \"assets\"",
        )?;
        let program = "the path of the program, as ffmpeg = \"C:/ffmpeg/bin/ffmpeg.exe\"";
        ffmpeg = checker.string(table, "assets", "ffmpeg", program)?;
        checker.not_empty(table, "assets", "ffmpeg", &ffmpeg, program)?;
        extra_ids = checker.ids(table, "assets", "extra-ids")?;
        skipped_ids = checker.ids(table, "assets", "skipped-ids")?;
        fallback_fonts = checker.files(table, "assets", "fallback-fonts", "fonts/a.ttf")?;
    }

    let mut options = GameOptions::default();
    if let Some(table) = checker.table(root, "options", false)? {
        checker.note_fields(table, "options.", &OPTION_FIELDS, &mut notes);
        for (field, on) in [
            ("hide-core-menu", &mut options.hide_core_menu),
            ("fullscreen", &mut options.fullscreen),
            ("landscape", &mut options.landscape),
            ("chat", &mut options.chat),
            ("player-list", &mut options.player_list),
        ] {
            *on = checker.boolean(table, "options", field)?.unwrap_or(*on);
        }
    }

    let mut logins = Logins::default();
    if let Some(table) = checker.table(root, "login", false)? {
        checker.note_fields(table, "login.", &LOGIN_FIELDS, &mut notes);
        for (field, on) in [
            ("guest", &mut logins.guest),
            ("steam", &mut logins.steam),
            ("google", &mut logins.google),
            ("email", &mut logins.email),
        ] {
            *on = checker.boolean(table, "login", field)?.unwrap_or(*on);
        }
        for (field, given) in [
            ("google-client", &mut logins.google_client),
            ("google-client-secret", &mut logins.google_secret),
            ("google-web-client", &mut logins.google_web_client),
        ] {
            let what = format!("the text Google Cloud shows, as {field} = \"...\"");
            *given = checker.string(table, "login", field, &what)?;
            if given.as_deref().is_some_and(|text| !is_one_word(text)) {
                let why = format!("login.{field} must be one word: {what}");
                return Err(checker.error(checker.value_line(table, field), &why));
            }
        }
    }
    let to_come = lacks != Lacks::Nothing
        && logins.google
        && (logins.google_client.is_none() || logins.google_web_client.is_none());
    let checked = check_logins(&logins, &outputs);
    if let Err((field, message)) = checked.or_else(|why| match why.0 {
        Some("google") if to_come => Ok(()),
        _ => Err(why),
    }) {
        let line = match (field, checker.table(root, "login", false)?) {
            (Some(field), Some(table)) => checker.value_line(table, field),
            _ => checker.table_line(root, "login"),
        };
        return Err(checker.error(line, message));
    }

    let mut avatar = Avatar::default();
    if let Some(table) = checker.table(root, "avatar", false)? {
        checker.note_fields(table, "avatar.", &AVATAR_FIELDS, &mut notes);
        for (field, on) in [
            ("choose", &mut avatar.choose),
            ("originals", &mut avatar.originals),
            ("colors", &mut avatar.colors),
            ("size", &mut avatar.size),
        ] {
            *on = checker.boolean(table, "avatar", field)?.unwrap_or(*on);
        }
        avatar.everyone = checker.integer(table, "avatar", "everyone", 1, LARGEST_ID)?;
        for ((field, _), ids) in Avatar::LISTS.iter().zip(&mut avatar.offered) {
            *ids = checker.ids(table, "avatar", field)?;
        }
    }

    let purchases = checker.purchases(root, &mut notes)?;

    let project = Project {
        path: path.to_owned(),
        name,
        game_id,
        key: PathBuf::from(key),
        icon: icon.map(PathBuf::from),
        translations: translations.map(PathBuf::from),
        saves,
        player_saves,
        version,
        places,
        outputs,
        android,
        store_page,
        player_data,
        coordinator,
        hosting,
        compression,
        coordinator_for_hosts,
        locked_down,
        admin_panel,
        admin_port,
        sign,
        assets: PathBuf::from(assets.as_deref().unwrap_or(DEFAULT_ASSETS)),
        ffmpeg: ffmpeg.map(PathBuf::from),
        extra_ids,
        skipped_ids,
        fallback_fonts,
        options,
        logins,
        avatar,
        purchases,
        notes,
        document,
    };
    if let Err(message) = project.check_admin_port() {
        let line = match checker.table(root, "outputs", false)? {
            Some(table) => checker.value_line(table, "admin-port"),
            None => None,
        };
        return Err(checker.error(line, message));
    }
    Ok(project)
}

/// Whether the outputs asked for can be built together: why not, if they cannot,
/// with the field to blame when there is one.
pub fn check_outputs(outputs: &Outputs) -> Result<(), (Option<&'static str>, &'static str)> {
    if outputs.attach && !outputs.standalone {
        return Err((
            Some("attach"),
            "attach = true attaches the pack to the single-player exe, but standalone \
             is false. Set standalone = true, or remove attach",
        ));
    }
    if outputs.standalone
        && !(outputs.standalone_windows || outputs.standalone_linux || outputs.standalone_android)
    {
        return Err((
            Some("standalone"),
            "standalone = true makes the single-player game, but standalone-windows, \
             standalone-linux and standalone-android are all false. Set one of them to true, or \
             standalone = false",
        ));
    }
    if outputs.client && !(outputs.client_windows || outputs.client_linux || outputs.client_android)
    {
        return Err((
            Some("client"),
            "client = true makes the client, but client-windows, client-linux and \
             client-android are all false. Set one of them to true, or client = false",
        ));
    }
    if outputs.server && !(outputs.server_windows || outputs.server_linux) {
        return Err((
            Some("server"),
            "server = true makes the server, but server-windows and server-linux are both \
             false. Set one of them to true, or server = false",
        ));
    }
    if !(outputs.standalone || outputs.client || outputs.server || outputs.browser) {
        return Err((
            None,
            "[outputs] asks for nothing to be built. Set at least one of standalone, \
             client, server or browser to true",
        ));
    }
    if outputs.browser && !outputs.server {
        return Err((
            None,
            "the browser client joins a hosted server, so browser = true needs server = true \
             as well",
        ));
    }
    Ok(())
}

/// Why a game cannot have no way to log in.
pub const NEEDS_A_LOGIN: &str = "players need a way to log in: set at least one of guest, \
     steam, google and email to true in [login]";

/// Whether players can log in by the ways chosen: why not, if they cannot, with the
/// field to blame when there is one.
pub fn check_logins(
    logins: &Logins,
    outputs: &Outputs,
) -> Result<(), (Option<&'static str>, &'static str)> {
    if logins.words().is_empty() {
        return Err((None, NEEDS_A_LOGIN));
    }
    if logins.google && logins.google_client.is_none() {
        return Err((
            Some("google"),
            "google = true needs the game's OAuth client id from Google Cloud: add \
             google-client = \"<id>.apps.googleusercontent.com\" to [login]",
        ));
    }
    if !logins.on_a_page().words().is_empty() {
        return Ok(());
    }
    if outputs.for_android() != (false, false) {
        return Err((
            Some("google"),
            "players on Android would have no way to log in: Google Login there needs an OAuth \
             client id of the type Web application too. Add google-web-client to [login], or \
             another way to log in",
        ));
    }
    if outputs.browser {
        return Err((
            Some("google"),
            "players in a browser would have no way to log in: Google knows a page by an \
             OAuth client id of its own. Add google-web-client to [login], or another way \
             to log in",
        ));
    }
    Ok(())
}

/// Whether a text is one word of printable characters, as an id or a secret is.
pub fn is_one_word(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_graphic())
}

/// Whether a coordinator address is one players can join at: `https://`, or
/// `http://` for this machine, with a host. Why not, if it is not.
pub fn check_coordinator(address: &str) -> Result<(), &'static str> {
    let rest = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"));
    match rest {
        Some(rest)
            if !rest.is_empty()
                && !rest.starts_with([':', '/'])
                && !rest.contains(char::is_whitespace) =>
        {
            Ok(())
        }
        _ => Err(
            "outputs.coordinator must be the address players join at, starting \
             https://, as coordinator = \"https://play.example.com:50000\"",
        ),
    }
}

/// Whether the address host machines join the coordinator at is one: as
/// [`check_coordinator`]. Why not, if it is not.
pub fn check_coordinator_for_hosts(address: &str) -> Result<(), &'static str> {
    check_coordinator(address).map_err(|_| {
        "outputs.coordinator-for-hosts must be the address host machines join the coordinator \
         at, starting https://, as coordinator-for-hosts = \"https://10.0.0.2:50000\"; leave it \
         out when they join where players do"
    })
}

/// Of a project locked down with nothing that checks the game key.
pub const LOCKED_DOWN_NEEDS_CLIENT: &str = "locked-down has no effect without the client: only \
     the client, and the host machines of a server for many machines, check the game key";

/// Of a project locked down whose address is plain HTTP.
pub const LOCKED_DOWN_NEEDS_HTTPS: &str = "locked-down has no effect at an http:// address, \
     where nothing is checked: that is for trying the game on this machine";

/// Of a project locked down that is played in browsers too.
pub const LOCKED_DOWN_NOT_BROWSERS: &str = "locked-down does not cover players in a browser: a \
     browser cannot check the game key, and trusts the certificate of the address it opens";

/// Of an admin panel's port that is not one.
pub const ADMIN_PORT_RANGE: &str = "outputs.admin-port must be a number from 1 to 65535, \
     without quotes, as admin-port = 50443";

/// Of an admin panel at the port players join at.
pub const ADMIN_PORT_TAKEN: &str = "outputs.admin-port is the port players join at: the \
     admin panel needs one of its own";

/// Why a server for many machines cannot be built without a coordinator address.
pub const AGENTS_NEED_COORDINATOR: &str = "a server for many machines needs the address \
     players join at, which its host machines join too: add to [outputs] \
     coordinator = \"https://<host>:<port>\"";

/// Why the client output cannot be built without a coordinator address.
pub const CLIENT_NEEDS_COORDINATOR: &str = "the client output needs the address players join \
     at: add to [outputs] coordinator = \"https://<host>:<port>\"";

/// Where `game.player-saves` puts the player's saves: a folder beside the game's
/// exe if it starts `./`, else one in the player's application data. Each part,
/// separated by `/`, must name a folder on every system. Why not, if it cannot.
pub fn check_player_saves(text: &str) -> Result<Saves, &'static str> {
    let (beside, folder) = match text.strip_prefix(BESIDE) {
        Some(folder) => (true, folder),
        None => (false, text),
    };
    let fits = |part: &str| {
        !part.trim().is_empty()
            && part != "."
            && part != ".."
            && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
            && !part.contains(char::is_control)
    };
    if !folder.split('/').all(fits) {
        return Err(
            "game.player-saves must be a folder in the player's application data, as \
             player-saves = \"My Game\", or one beside the game's exe, starting ./, as \
             player-saves = \"./saves\". Its parts are separated by /, and none may be empty, \
             . or .., or hold any of \\ : * ? \" < > |",
        );
    }
    Ok(if beside {
        Saves::Beside(folder.to_owned())
    } else {
        Saves::Data(folder.to_owned())
    })
}

/// `game.player-saves` as a project file writes it: `./` and the folder for one
/// beside the game's exe, the folder alone for one in application data.
pub fn player_saves_text(saves: &Saves) -> String {
    match saves {
        Saves::Data(folder) => folder.clone(),
        Saves::Beside(folder) => format!("{BESIDE}{folder}"),
    }
}

/// A game's version as its exes' version information holds it: one to four whole
/// numbers from 0 to 65535, separated by dots, the missing ones 0. Why not, if the
/// text is not one.
pub fn parse_version(text: &str) -> Result<[u16; 4], &'static str> {
    let wrong = "game.version must be one to four whole numbers from 0 to 65535 separated by \
                 dots, in quotes, as version = \"1.2.3\"";
    let mut numbers = [0u16; 4];
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() > 4 {
        return Err(wrong);
    }
    for (number, part) in numbers.iter_mut().zip(&parts) {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(wrong);
        }
        *number = part.parse().map_err(|_| wrong)?;
    }
    Ok(numbers)
}

/// Whether a game's version is one its exes can carry; see [`parse_version`].
pub fn check_version(text: &str) -> Result<(), &'static str> {
    parse_version(text).map(|_| ())
}

/// A game's name as the files built have it: with a hyphen for each space, so that no
/// file's name needs quotes in a command or changes in a link. A hyphen between spaces
/// is one with them: `Race - Demo` is `Race-Demo`.
pub fn file_name(name: &str) -> String {
    let words: Vec<_> = name.split_whitespace().collect();
    let said: Vec<_> = words.iter().copied().filter(|word| *word != "-").collect();
    if said.is_empty() { words } else { said }.join("-")
}

/// Whether a game's name can name the files built: why not, if it cannot.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.trim().is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Err(
            "the game's name must not be empty or hold any of / \\ : * ? \" < > |, as it names \
             the files built. Choose another",
        );
    }
    Ok(())
}

impl Project {
    /// The game's name as the files built have it; see [`file_name`].
    pub fn file_name(&self) -> String {
        file_name(&self.name)
    }

    /// A new project with no file behind it yet: the game's name, no places and the
    /// default outputs. [`Project::to_toml`] writes it as a new file; `path` is where it
    /// is to be saved, from which its places' files are read.
    pub fn new(path: PathBuf, name: String) -> Project {
        Project {
            path,
            name,
            game_id: 0,
            key: PathBuf::from(DEFAULT_KEY_FOLDER),
            icon: None,
            translations: None,
            saves: None,
            player_saves: None,
            version: None,
            places: Vec::new(),
            outputs: Outputs::default(),
            android: Android::default(),
            store_page: StorePage::default(),
            player_data: Vec::new(),
            coordinator: None,
            hosting: Hosting::Run,
            compression: Compress::default(),
            coordinator_for_hosts: None,
            locked_down: false,
            admin_panel: true,
            admin_port: None,
            sign: None,
            assets: PathBuf::from(DEFAULT_ASSETS),
            ffmpeg: None,
            extra_ids: Vec::new(),
            skipped_ids: Vec::new(),
            fallback_fonts: Vec::new(),
            options: GameOptions::default(),
            logins: Logins::default(),
            avatar: Avatar::default(),
            purchases: Purchases::default(),
            notes: Vec::new(),
            document: DocumentMut::new(),
        }
    }

    /// The folder the project file is in, from which its paths are read.
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    /// Where a place's file is.
    pub fn place_path(&self, place: &PlaceEntry) -> PathBuf {
        self.folder().join(&place.file)
    }

    /// Where the place file is that a place's project folder is laid over.
    pub fn world_path(&self, place: &PlaceEntry) -> Option<PathBuf> {
        let world = place.world.as_ref()?;
        Some(self.folder().join(world))
    }

    /// What a place is called, by its file: for a project folder, the folder's name.
    pub fn place_name(&self, place: &PlaceEntry) -> String {
        placewright_project::name_of(&self.place_path(place))
    }

    /// Where the game key is kept.
    pub fn key_folder(&self) -> PathBuf {
        self.folder().join(&self.key)
    }

    /// Where the files for the project's assets are.
    pub fn assets_folder(&self) -> PathBuf {
        self.folder().join(&self.assets)
    }

    /// Where the game's icon is, if it has one.
    pub fn icon_path(&self) -> Option<PathBuf> {
        self.icon.as_ref().map(|icon| self.folder().join(icon))
    }

    /// Where the game's translations are, if it has any.
    pub fn translations_path(&self) -> Option<PathBuf> {
        let file = self.translations.as_ref();
        file.map(|file| self.folder().join(file))
    }

    /// Where the server output keeps the game's saved data, from its own folder.
    pub fn saves_folder(&self) -> &str {
        self.saves.as_deref().unwrap_or(DEFAULT_SAVES)
    }

    /// The game's version, as its exes carry it.
    pub fn version(&self) -> &str {
        self.version.as_deref().unwrap_or(DEFAULT_VERSION)
    }

    /// Where `placewright build` writes the outputs when it is not told:
    /// `build` beside the project file.
    pub fn out_folder(&self) -> PathBuf {
        self.folder().join("build")
    }

    /// The address host machines join the coordinator at: the one given for them,
    /// or where players join.
    pub fn hosts_join(&self) -> Option<&str> {
        self.coordinator_for_hosts
            .as_deref()
            .or(self.coordinator.as_deref())
    }

    /// The port the server's admin panel listens on: the one given, or the default, or the
    /// one after it where players join at that.
    pub fn admin_port(&self) -> u32 {
        let default = u32::from(DEFAULT_ADMIN_PORT);
        let taken = default == u32::from(outputs::join_port(self));
        self.admin_port.unwrap_or(default + u32::from(taken))
    }

    /// Whether the admin panel can listen on the port given: why not, if it cannot. Only a
    /// server with the panel on is held to a port other than the one players join at.
    pub fn check_admin_port(&self) -> Result<(), &'static str> {
        let Some(port) = self.admin_port else {
            return Ok(());
        };
        if !(1..=u32::from(u16::MAX)).contains(&port) {
            return Err(ADMIN_PORT_RANGE);
        }
        let serves = self.outputs.server && self.admin_panel;
        if serves && port == u32::from(outputs::join_port(self)) {
            return Err(ADMIN_PORT_TAKEN);
        }
        Ok(())
    }

    /// What being locked down does not do for this project, in words for its developer.
    /// Empty if it is not locked down, or nothing is amiss.
    pub fn locked_down_limits(&self) -> Vec<&'static str> {
        if !self.locked_down {
            return Vec::new();
        }
        let plain = |address: &Option<String>| {
            address
                .as_ref()
                .is_some_and(|address| address.starts_with("http://"))
        };
        let checked = self.outputs.client || self.hosting == Hosting::Agents;
        [
            (!checked, LOCKED_DOWN_NEEDS_CLIENT),
            (
                plain(&self.coordinator) || plain(&self.coordinator_for_hosts),
                LOCKED_DOWN_NEEDS_HTTPS,
            ),
            (self.outputs.browser, LOCKED_DOWN_NOT_BROWSERS),
        ]
        .into_iter()
        .filter_map(|(so, words)| so.then_some(words))
        .collect()
    }

    /// Why players could not log in with Steam from the browser client at the address players
    /// join at, in words for the developer. `None` if they could.
    pub fn steam_refuses(&self) -> Option<String> {
        let address = self.coordinator.as_deref()?;
        self.outputs
            .browser
            .then(|| self.logins.steam_refuses(address))?
    }

    /// The place players start in.
    pub fn start_place(&self) -> &PlaceEntry {
        self.places
            .iter()
            .find(|place| place.start)
            .unwrap_or(&self.places[0])
    }

    /// The project as a project file: the text it was read from, with the fields
    /// this version reads set from the project as it is now. Comments, layout and
    /// every other field are kept as they were.
    pub fn to_toml(&self) -> String {
        let mut document = self.document.clone();
        let root = document.as_table_mut();
        let game = root.entry("game").or_insert_with(toml_edit::table);
        if let Some(game) = game.as_table_like_mut() {
            put(game, "name", false, self.name.as_str().into());
            put(game, "id", self.game_id == 0, (self.game_id as i64).into());
            let key = path_text(&self.key);
            put(game, "key", key == DEFAULT_KEY_FOLDER, key.as_str().into());
            put_text(game, "icon", self.icon.as_deref().map(path_text).as_deref());
            let translations = self.translations.as_deref().map(path_text);
            put_text(game, "translations", translations.as_deref());
            put_text(game, "saves", self.saves.as_deref());
            let player_saves = self.player_saves.as_ref().map(player_saves_text);
            put_text(game, "player-saves", player_saves.as_deref());
            put_text(game, "version", self.version.as_deref());
        }
        let places = root
            .entry("places")
            .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
        if let Some(places) = places.as_array_of_tables_mut() {
            while places.len() > self.places.len() {
                places.remove(places.len() - 1);
            }
            while places.len() < self.places.len() {
                places.push(Table::new());
            }
            let one = self.places.len() == 1;
            for (table, place) in places.iter_mut().zip(&self.places) {
                if place.id == NO_ID && !one {
                    table.remove("id");
                } else {
                    let default = one && place.id == ONLY_ID;
                    put(table, "id", default, (place.id as i64).into());
                }
                let file = path_text(&place.file);
                put(table, "file", false, file.as_str().into());
                let world = place.world.as_deref().map(path_text);
                put_text(table, "world", world.as_deref());
                put(table, "start", !place.start || one, place.start.into());
                let most = place.max_players;
                put(
                    table,
                    "max-players",
                    most == DEFAULT_MAX_PLAYERS,
                    i64::from(most).into(),
                );
            }
        }
        let o = self.outputs;
        let d = Outputs::default();
        let flags = [
            ("standalone", o.standalone, d.standalone),
            (
                "standalone-windows",
                o.standalone_windows,
                d.standalone_windows,
            ),
            ("standalone-linux", o.standalone_linux, d.standalone_linux),
            (
                "standalone-android",
                o.standalone_android,
                d.standalone_android,
            ),
            ("client", o.client, d.client),
            ("client-windows", o.client_windows, d.client_windows),
            ("client-linux", o.client_linux, d.client_linux),
            ("client-android", o.client_android, d.client_android),
            ("server", o.server, d.server),
            ("server-windows", o.server_windows, d.server_windows),
            ("server-linux", o.server_linux, d.server_linux),
            ("browser", o.browser, d.browser),
            ("attach", o.attach, d.attach),
        ];
        let hosted = self.hosting != Hosting::Run
            || self.coordinator.is_some()
            || self.coordinator_for_hosts.is_some()
            || self.locked_down
            || !self.admin_panel
            || self.admin_port.is_some();
        let compressed = self.compression != Compress::default();
        if root.contains_key("outputs") || o != d || hosted || compressed {
            let outputs = root.entry("outputs").or_insert_with(toml_edit::table);
            if let Some(outputs) = outputs.as_table_like_mut() {
                for (field, on, default) in flags {
                    put(outputs, field, on == default, on.into());
                }
                put_text(outputs, "coordinator", self.coordinator.as_deref());
                let hosting = self.hosting;
                let default = hosting == Hosting::Run;
                put(outputs, "hosting", default, hosting.text().into());
                let for_hosts = self.coordinator_for_hosts.as_deref();
                put_text(outputs, "coordinator-for-hosts", for_hosts);
                let locked = self.locked_down;
                put(outputs, "locked-down", !locked, locked.into());
                let panel = self.admin_panel;
                put(outputs, "admin-panel", panel, panel.into());
                match self.admin_port {
                    Some(port) => put(outputs, "admin-port", false, i64::from(port).into()),
                    None => drop(outputs.remove("admin-port")),
                }
                // One line where the kinds agree, and else a line for each.
                let each = self.compression.each();
                match self.compression.same() {
                    Some(all) => {
                        put(outputs, "compression", !compressed, all.text().into());
                        for field in Compress::FIELDS {
                            outputs.remove(field);
                        }
                    }
                    None => {
                        outputs.remove("compression");
                        for (field, level) in Compress::FIELDS.into_iter().zip(each) {
                            put(outputs, field, false, level.text().into());
                        }
                    }
                }
            }
        }
        android::write(root, &self.android);
        store_page::write(root, &self.store_page);
        let assets = path_text(&self.assets);
        let listed = !self.extra_ids.is_empty()
            || !self.skipped_ids.is_empty()
            || !self.fallback_fonts.is_empty()
            || self.ffmpeg.is_some();
        if root.contains_key("assets") || assets != DEFAULT_ASSETS || listed {
            let table = root.entry("assets").or_insert_with(toml_edit::table);
            if let Some(table) = table.as_table_like_mut() {
                let default = assets == DEFAULT_ASSETS;
                put(table, "folder", default, assets.as_str().into());
                put_text(
                    table,
                    "ffmpeg",
                    self.ffmpeg.as_deref().map(path_text).as_deref(),
                );
                put_ids(table, "extra-ids", &self.extra_ids);
                put_ids(table, "skipped-ids", &self.skipped_ids);
                put_files(table, "fallback-fonts", &self.fallback_fonts);
            }
        }
        let o = self.options;
        let d = GameOptions::default();
        if root.contains_key("options") || o != d {
            let table = root.entry("options").or_insert_with(toml_edit::table);
            if let Some(table) = table.as_table_like_mut() {
                for (field, on, default) in [
                    ("hide-core-menu", o.hide_core_menu, d.hide_core_menu),
                    ("fullscreen", o.fullscreen, d.fullscreen),
                    ("landscape", o.landscape, d.landscape),
                    ("chat", o.chat, d.chat),
                    ("player-list", o.player_list, d.player_list),
                ] {
                    put(table, field, on == default, on.into());
                }
            }
        }
        let (l, d) = (&self.logins, Logins::default());
        if root.contains_key("login") || *l != d {
            let table = root.entry("login").or_insert_with(toml_edit::table);
            if let Some(table) = table.as_table_like_mut() {
                for (field, on, default) in [
                    ("guest", l.guest, d.guest),
                    ("steam", l.steam, d.steam),
                    ("google", l.google, d.google),
                    ("email", l.email, d.email),
                ] {
                    put(table, field, on == default, on.into());
                }
                put_text(table, "google-client", l.google_client.as_deref());
                put_text(table, "google-client-secret", l.google_secret.as_deref());
                put_text(table, "google-web-client", l.google_web_client.as_deref());
            }
        }
        let (a, d) = (&self.avatar, Avatar::default());
        if root.contains_key("avatar") || *a != d {
            let table = root.entry("avatar").or_insert_with(toml_edit::table);
            if let Some(table) = table.as_table_like_mut() {
                for (field, on, default) in [
                    ("choose", a.choose, d.choose),
                    ("originals", a.originals, d.originals),
                    ("colors", a.colors, d.colors),
                    ("size", a.size, d.size),
                ] {
                    put(table, field, on == default, on.into());
                }
                match a.everyone {
                    Some(outfit) => put(table, "everyone", false, (outfit as i64).into()),
                    None => drop(table.remove("everyone")),
                }
                for ((field, _), ids) in Avatar::LISTS.iter().zip(&a.offered) {
                    put_ids(table, field, ids);
                }
            }
        }
        purchases::write(root, &self.purchases);
        document.to_string()
    }
}

/// Sets a field to a value, keeping the comment beside it. A field the file does not
/// give is added only if its value is not the default, so that a default is not
/// written out unasked; one it gives is kept, with the value it has now.
fn put(table: &mut dyn TableLike, field: &str, default: bool, mut value: toml_edit::Value) {
    match table.get_mut(field).and_then(Item::as_value_mut) {
        Some(old) => {
            let mut bare = old.clone();
            bare.decor_mut().clear();
            if bare.to_string() != value.to_string() {
                *value.decor_mut() = old.decor().clone();
                *old = value;
            }
        }
        None if default => {}
        None => {
            table.insert(field, Item::Value(value));
        }
    }
}

/// Sets a field that has no default to a text, or takes it out when there is none.
fn put_text(table: &mut dyn TableLike, field: &str, text: Option<&str>) {
    match text {
        Some(text) => put(table, field, false, text.into()),
        None => {
            table.remove(field);
        }
    }
}

/// A path as a project file writes it, its parts apart by `/` on every system.
fn path_text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Sets a list of ids. One that has not changed is left as it is written; an empty one
/// is taken out.
fn put_ids(table: &mut dyn TableLike, field: &str, ids: &[u64]) {
    if ids.is_empty() {
        table.remove(field);
        return;
    }
    let old = table.get_mut(field).and_then(Item::as_array_mut);
    let Some(old) = old else {
        let list: toml_edit::Array = ids.iter().map(|&id| id as i64).collect();
        table.insert(field, Item::Value(list.into()));
        return;
    };
    // Those still wanted keep the comments beside them.
    let id_of = |value: &toml_edit::Value| value.as_integer().and_then(|n| u64::try_from(n).ok());
    old.retain(|value| id_of(value).is_some_and(|id| ids.contains(&id)));
    for &id in ids {
        if !old.iter().any(|value| id_of(value) == Some(id)) {
            old.push(id as i64);
        }
    }
}

/// Puts in a list of files. One that has not changed is left as it was written.
fn put_files(table: &mut dyn TableLike, field: &str, files: &[PathBuf]) {
    let texts: Vec<String> = files.iter().map(|file| path_text(file)).collect();
    let old = table.get(field).and_then(Item::as_array);
    let same = old.is_some_and(|old| {
        old.len() == texts.len() && old.iter().zip(&texts).all(|(a, b)| a.as_str() == Some(b))
    });
    if texts.is_empty() {
        table.remove(field);
    } else if !same {
        let list: toml_edit::Array = texts.into_iter().collect();
        table.insert(field, Item::Value(list.into()));
    }
}

/// The line, from 1, that a byte of the text is on.
fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

/// Checks the fields of a parsed file, naming lines from its text.
struct Checker<'a> {
    path: &'a Path,
    text: &'a str,
    /// The payment providers a game may choose.
    providers: &'a [&'static dyn Provider],
}

impl Checker<'_> {
    fn error(&self, line: Option<usize>, message: &str) -> ProjectError {
        ProjectError {
            file: self.path.to_owned(),
            line,
            message: message.to_owned(),
        }
    }

    fn line(&self, span: Option<Range<usize>>) -> Option<usize> {
        span.map(|span| line_of(self.text, span.start))
    }

    /// The line of a field's value, or of its key.
    fn value_line(&self, table: &dyn TableLike, field: &str) -> Option<usize> {
        let (key, item) = table.get_key_value(field)?;
        self.line(item.span().or_else(|| key.span()))
    }

    /// The line of a table's header.
    fn table_line(&self, root: &dyn TableLike, field: &str) -> Option<usize> {
        let (key, item) = root.get_key_value(field)?;
        let span = match item {
            Item::Table(table) => table.span(),
            Item::ArrayOfTables(array) => array.span(),
            _ => None,
        };
        self.line(span.or_else(|| key.span()))
    }

    /// Notes every field of a table that this version does not act on.
    fn note_fields(
        &self,
        table: &dyn TableLike,
        prefix: &str,
        known: &[(&str, bool)],
        notes: &mut Vec<Note>,
    ) {
        for (field, _) in table.iter() {
            let read = known.iter().find(|(name, _)| *name == field);
            if read.is_some_and(|(_, read)| *read) {
                continue;
            }
            let line = table
                .key(field)
                .and_then(|key| self.line(key.span()))
                .unwrap_or(1);
            notes.push(Note {
                field: format!("{prefix}{field}"),
                line,
                later: read.is_some(),
            });
        }
    }

    /// A table field: a `[name]` table or an inline one.
    fn table<'t>(
        &self,
        root: &'t dyn TableLike,
        name: &str,
        required: bool,
    ) -> Result<Option<&'t dyn TableLike>, ProjectError> {
        match root.get(name) {
            None if required => Err(self.error(
                None,
                &format!("there is no [{name}] table. A project file holds at least:\n\n{EXAMPLE}"),
            )),
            None => Ok(None),
            Some(item) => item.as_table_like().map(Some).ok_or_else(|| {
                self.error(
                    self.value_line(root, name),
                    &format!("`{name}` must be a table, written [{name}] on a line of its own"),
                )
            }),
        }
    }

    fn string(
        &self,
        table: &dyn TableLike,
        within: &str,
        field: &str,
        example: &str,
    ) -> Result<Option<String>, ProjectError> {
        match table.get(field) {
            None => Ok(None),
            Some(item) => item.as_str().map(|s| Some(s.to_owned())).ok_or_else(|| {
                self.error(
                    self.value_line(table, field),
                    &format!(
                        "{within}.{field} must be text in quotes, not {}: {example}",
                        item.type_name()
                    ),
                )
            }),
        }
    }

    /// Refuses a field that is given and empty; `give` says what to give.
    fn not_empty(
        &self,
        table: &dyn TableLike,
        within: &str,
        field: &str,
        value: &Option<String>,
        give: &str,
    ) -> Result<(), ProjectError> {
        match value {
            Some(value) if value.trim().is_empty() => Err(self.error(
                self.value_line(table, field),
                &format!("{within}.{field} is empty. Give {give}, or remove it"),
            )),
            _ => Ok(()),
        }
    }

    /// A command: text, split at spaces, or an array of words.
    fn words(
        &self,
        table: &dyn TableLike,
        within: &str,
        field: &str,
    ) -> Result<Option<Vec<String>>, ProjectError> {
        let Some(item) = table.get(field) else {
            return Ok(None);
        };
        let words: Option<Vec<String>> = match (item.as_str(), item.as_array()) {
            (Some(text), _) => Some(text.split_whitespace().map(str::to_owned).collect()),
            (_, Some(array)) => array
                .iter()
                .map(|word| word.as_str().map(str::to_owned))
                .collect(),
            _ => None,
        };
        match words {
            Some(words) if !words.is_empty() => Ok(Some(words)),
            _ => Err(self.error(
                self.value_line(table, field),
                &format!(
                    "{within}.{field} must be a command: text, or a list of words in quotes, \
                     as {field} = [\"signtool\", \"sign\", \"/a\", \"{{file}}\"]"
                ),
            )),
        }
    }

    fn boolean(
        &self,
        table: &dyn TableLike,
        within: &str,
        field: &str,
    ) -> Result<Option<bool>, ProjectError> {
        match table.get(field) {
            None => Ok(None),
            Some(item) => item.as_bool().map(Some).ok_or_else(|| {
                self.error(
                    self.value_line(table, field),
                    &format!(
                        "{within}.{field} must be true or false, not {}",
                        item.type_name()
                    ),
                )
            }),
        }
    }

    fn integer(
        &self,
        table: &dyn TableLike,
        within: &str,
        field: &str,
        least: u64,
        most: u64,
    ) -> Result<Option<u64>, ProjectError> {
        let Some(item) = table.get(field) else {
            return Ok(None);
        };
        item.as_integer()
            .and_then(|n| u64::try_from(n).ok())
            .filter(|n| (least..=most).contains(n))
            .map(Some)
            .ok_or_else(|| {
                self.error(
                    self.value_line(table, field),
                    &format!(
                        "{within}.{field} must be a whole number from {least} to {most}, \
                         written without quotes, as {field} = {least}"
                    ),
                )
            })
    }

    /// A list of asset ids, each once.
    fn ids(
        &self,
        table: &dyn TableLike,
        within: &str,
        field: &str,
    ) -> Result<Vec<u64>, ProjectError> {
        let Some(item) = table.get(field) else {
            return Ok(Vec::new());
        };
        let Some(array) = item.as_array() else {
            return Err(self.error(
                self.value_line(table, field),
                &format!("{within}.{field} must be a list of asset ids, as {field} = [123, 456]"),
            ));
        };
        let mut ids = Vec::new();
        for value in array {
            let mut bare = value.clone();
            bare.decor_mut().clear();
            let text = value.as_str().map_or(bare.to_string(), str::to_owned);
            let id = ids::check(&text.replace('_', ""), Sure::Meant).map_err(|why| {
                self.error(
                    self.line(value.span()),
                    &format!(
                        "{within}.{field} holds what is not an asset id: {text} {why}. Give ids \
                         alone, as {field} = [123, 456]"
                    ),
                )
            })?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    /// A list of files, such as `example`.
    fn files(
        &self,
        table: &dyn TableLike,
        within: &str,
        field: &str,
        example: &str,
    ) -> Result<Vec<PathBuf>, ProjectError> {
        let Some(item) = table.get(field) else {
            return Ok(Vec::new());
        };
        let text = |value: &toml_edit::Value| {
            let text = value.as_str()?.trim();
            (!text.is_empty()).then(|| PathBuf::from(text))
        };
        let files = (item.as_array()).and_then(|list| list.iter().map(text).collect());
        files.ok_or_else(|| {
            self.error(
                self.value_line(table, field),
                &format!("{within}.{field} must be a list of files, as {field} = [\"{example}\"]"),
            )
        })
    }

    /// The `[[places]]` entries, checked together.
    fn places(
        &self,
        root: &dyn TableLike,
        needs_ids: bool,
        notes: &mut Vec<Note>,
    ) -> Result<Vec<PlaceEntry>, ProjectError> {
        let Some(item) = root.get("places") else {
            return Err(self.error(
                None,
                "there is no [[places]] entry, so the game has no place. Add one for each place \
                 file:\n\n[[places]]\nfile = \"My Game.rbxl\"",
            ));
        };
        let Some(array) = item.as_array_of_tables() else {
            return Err(self.error(
                self.value_line(root, "places"),
                "places must be a list of tables, each written [[places]] on a line of its own",
            ));
        };
        let mut places = Vec::new();
        let mut ids = BTreeSet::new();
        let mut starts = Vec::new();
        for table in array.iter() {
            let header = self.line(table.span());
            self.note_fields(table, "places.", &PLACE_FIELDS, notes);
            let one = array.len() == 1;
            let given = table.get("id").and_then(Item::as_integer);
            let id = if one && given == Some(0) {
                // Nothing goes by the id of a game's one place.
                Some(0)
            } else {
                self.integer(table, "places", "id", 1, LARGEST_ID)?
            };
            let id =
                match id {
                    Some(id) => id,
                    None if one => ONLY_ID,
                    None if !needs_ids => NO_ID,
                    None => return Err(self.error(
                        header,
                        "this place has no id. With several places each needs the id teleports \
                         name it by, as id = 123456. Run `placewright-cli check` on this file, or \
                         open it in the wizard, to see which id the game's scripts say it has",
                    )),
                };
            if id != NO_ID && !ids.insert(id) {
                return Err(self.error(
                    self.value_line(table, "id"),
                    &format!("two places have the id {id}. Give each place its own id"),
                ));
            }
            let file = self
                .string(table, "places", "file", "file = \"My Game.rbxl\"")?
                .ok_or_else(|| {
                    self.error(
                        header,
                        "this place has no file. Name its place file, as file = \"My Game.rbxl\"",
                    )
                })?;
            let world = self
                .string(table, "places", "world", "world = \"My World.rbxl\"")?
                .map(PathBuf::from);
            let is_place_file = ["rbxl", "rbxlx"].iter().any(|ending| {
                let given = Path::new(&file).extension();
                given.is_some_and(|given| given.eq_ignore_ascii_case(ending))
            });
            if world.is_some() && is_place_file {
                return Err(self.error(
                    self.value_line(table, "world"),
                    "the place has a world, and its file is a place file, which holds its own. \
                     Take out `world`, or name a Rojo project's .project.json as the file",
                ));
            }
            let start = self.boolean(table, "places", "start")?.unwrap_or(false);
            if start {
                starts.push(self.value_line(table, "start"));
            }
            let max_players = self
                .integer(table, "places", "max-players", 1, u64::from(MOST_PLAYERS))?
                .map_or(DEFAULT_MAX_PLAYERS, |n| n as u32);
            places.push(PlaceEntry {
                id,
                file: PathBuf::from(file),
                world,
                start,
                max_players,
            });
        }
        if places.is_empty() {
            return Err(self.error(
                self.value_line(root, "places"),
                "there is no [[places]] entry, so the game has no place. Add one for each place \
                 file",
            ));
        }
        match starts.len() {
            0 if places.len() > 1 => Err(self.error(
                self.table_line(root, "places"),
                "the game has several places and none is the start place. Add start = true to \
                 the place players start in",
            )),
            0 | 1 => {
                if places.len() == 1 {
                    places[0].start = true;
                }
                Ok(places)
            }
            _ => Err(self.error(
                starts[1],
                "more than one place has start = true. Players start in one place: keep it on \
                 that one",
            )),
        }
    }
}
