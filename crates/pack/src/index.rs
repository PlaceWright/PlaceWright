//! The index: the small text file a reader fetches first, which says what the pack
//! holds and where each piece is.
//!
//! ```text
//! placewright-pack 2
//! build dev-0.0.0-wire1
//! sides client server
//! game <name>
//! id <game id>
//! place <place id> <most players> [start]
//! saves data|beside <folder>
//! options [hide-core-menu] [windowed] [no-chat] [no-player-list]
//! piece <hash> <stored size> <encoding> <size> [at <offset>]
//! asset <kind> <hash> <content id>
//! alias <content id> <reference>
//! end <hash>
//! ```
//!
//! Lines come in that order, places as the game's project lists them, pieces sorted by hash, assets by content id and aliases
//! by reference, so one pack always writes the same index. `end` is the SHA-256 of
//! every byte before its line: an index cut short or changed is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use crate::hash::Hash;
use crate::ids::Thumbnail;

/// The newest index this build reads. An index of a later version is refused with
/// [`IndexError::Newer`].
pub const VERSION: u32 = 2;

const MAGIC: &str = "placewright-pack";

/// What an asset is, which decides the sides that carry it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A PNG or JPEG image; one of another type is made a PNG as it is packed. Client
    /// only.
    Image,
    /// A mesh file, of any version the mesh crate reads. Client only.
    Mesh,
    /// A sound: a WAV, Ogg or MP3 file. Client only.
    Sound,
    /// How long each sound is, which a server is told in its place. Server only.
    SoundLengths,
    /// A video: a WebM file of VP8 pictures and Vorbis sound. Client only.
    Video,
    /// A font file, TrueType or OpenType, or the list of a font family's faces. Client
    /// only.
    Font,
    /// A model of the game's own, by its asset id: its instances, scripts and all. Server
    /// only, as only a server loads one, and what it puts in the tree crosses as any
    /// instance does.
    Model,
    /// A rig in the rig format. Both sides: the server builds characters from it.
    Rig,
    /// A clip in the clip format. Both sides: either may play one.
    Animation,
    /// The source of a script that runs on a client. Both sides: a server holds the
    /// place's client scripts in its tree and sends them.
    ClientScript,
    /// The source of a script that runs on a server. Server only.
    ServerScript,
    /// What the game says of its assets, bundles, places and people, as JSON. Both sides:
    /// scripts of either ask.
    Details,
    /// A place as the server holds it, with its server scripts. Server only.
    Place,
    /// A place as a client is first told of it: the replication changes that fill an
    /// empty tree. Client only.
    PlaceView,
}

impl Kind {
    /// Every kind, in the order of their names.
    pub const ALL: [Kind; 14] = [
        Kind::Animation,
        Kind::ClientScript,
        Kind::Details,
        Kind::Font,
        Kind::Image,
        Kind::Mesh,
        Kind::Model,
        Kind::Place,
        Kind::PlaceView,
        Kind::Rig,
        Kind::ServerScript,
        Kind::Sound,
        Kind::SoundLengths,
        Kind::Video,
    ];

    /// The kind's name in an index.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Mesh => "mesh",
            Kind::Sound => "sound",
            Kind::SoundLengths => "sound-lengths",
            Kind::Video => "video",
            Kind::Details => "details",
            Kind::Font => "font",
            Kind::Model => "model",
            Kind::Rig => "rig",
            Kind::Animation => "animation",
            Kind::ClientScript => "client-script",
            Kind::ServerScript => "server-script",
            Kind::Place => "place",
            Kind::PlaceView => "place-view",
        }
    }

    /// The kind an index names so.
    pub fn named(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The sides whose pack carries an asset of this kind.
    pub fn sides(self) -> Sides {
        match self {
            Kind::Image | Kind::Sound | Kind::Video | Kind::Font | Kind::PlaceView => Sides::CLIENT,
            Kind::ServerScript | Kind::Place | Kind::Model | Kind::SoundLengths => Sides::SERVER,
            // A server draws no mesh; its parts collide as theirs.
            Kind::Mesh | Kind::Rig | Kind::Animation | Kind::ClientScript | Kind::Details => {
                Sides::BOTH
            }
        }
    }

    /// Whether the stored bytes are already compressed, so compressing them again
    /// gains nothing. A sound is a WAV file of plain samples, which may still shrink.
    pub fn is_compressed(self) -> bool {
        matches!(self, Kind::Image | Kind::Video)
    }
}

/// One side of a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Client,
    Server,
}

impl Side {
    fn name(self) -> &'static str {
        match self {
            Side::Client => "client",
            Side::Server => "server",
        }
    }
}

/// The sides a pack is for, or an asset is carried to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sides {
    pub client: bool,
    pub server: bool,
}

impl Sides {
    pub const CLIENT: Sides = Sides {
        client: true,
        server: false,
    };
    pub const SERVER: Sides = Sides {
        client: false,
        server: true,
    };
    pub const BOTH: Sides = Sides {
        client: true,
        server: true,
    };

    /// Whether these sides include one.
    pub fn has(self, side: Side) -> bool {
        match side {
            Side::Client => self.client,
            Side::Server => self.server,
        }
    }

    /// Whether these sides include any of the others.
    pub fn meet(self, other: Sides) -> bool {
        self.client && other.client || self.server && other.server
    }

    fn names(self) -> Vec<&'static str> {
        [Side::Client, Side::Server]
            .into_iter()
            .filter(|side| self.has(*side))
            .map(Side::name)
            .collect()
    }
}

impl From<Side> for Sides {
    /// The one side alone.
    fn from(side: Side) -> Sides {
        match side {
            Side::Client => Sides::CLIENT,
            Side::Server => Sides::SERVER,
        }
    }
}

/// How a piece's bytes are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// As they are.
    None,
    /// Compressed with raw DEFLATE.
    Deflate,
}

impl Encoding {
    fn name(self) -> &'static str {
        match self {
            Encoding::None => "none",
            Encoding::Deflate => "deflate",
        }
    }
}

/// Where a game's player side, the single-player game and the client, keeps a
/// player's saves, when its project chooses. Without one it keeps them in the
/// player's application data, in a folder named for the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saves {
    /// A folder in the player's own application data, its parts separated by `/`.
    Data(String),
    /// A folder beside the game's executable, its parts separated by `/`: a game
    /// that keeps everything in its own folder.
    Beside(String),
}

/// What the game's developer chose of the window the game is played in, and of the
/// engine's own interface in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameOptions {
    /// Whether the core menu, and its button at the top left, are left out.
    pub hide_core_menu: bool,
    /// Whether the game starts filling the screen rather than in a window.
    pub fullscreen: bool,
    /// Whether the game has the engine's chat.
    pub chat: bool,
    /// Whether the game has the engine's list of players.
    pub player_list: bool,
}

impl Default for GameOptions {
    fn default() -> Self {
        GameOptions {
            hide_core_menu: false,
            fullscreen: true,
            chat: true,
            player_list: true,
        }
    }
}

const HIDE_CORE_MENU: &str = "hide-core-menu";
const WINDOWED: &str = "windowed";
const NO_CHAT: &str = "no-chat";
const NO_PLAYER_LIST: &str = "no-player-list";

impl GameOptions {
    /// The words that say how these differ from the default.
    fn words(self) -> Vec<&'static str> {
        [
            (self.hide_core_menu, HIDE_CORE_MENU),
            (!self.fullscreen, WINDOWED),
            (!self.chat, NO_CHAT),
            (!self.player_list, NO_PLAYER_LIST),
        ]
        .into_iter()
        .filter_map(|(said, word)| said.then_some(word))
        .collect()
    }

    /// Those a server is told: what the game has, and not how its window is.
    fn of_server(self) -> GameOptions {
        GameOptions {
            chat: self.chat,
            player_list: self.player_list,
            ..GameOptions::default()
        }
    }

    fn from_words(words: &str) -> Option<GameOptions> {
        let mut options = GameOptions::default();
        for word in words.split(' ') {
            match word {
                HIDE_CORE_MENU => options.hide_core_menu = true,
                WINDOWED => options.fullscreen = false,
                NO_CHAT => options.chat = false,
                NO_PLAYER_LIST => options.player_list = false,
                _ => return None,
            }
        }
        Some(options)
    }
}

impl Saves {
    /// The word an index gives for where the folder is.
    fn word(&self) -> &'static str {
        match self {
            Saves::Data(_) => "data",
            Saves::Beside(_) => "beside",
        }
    }

    /// The folder, its parts separated by `/`.
    pub fn folder(&self) -> &str {
        match self {
            Saves::Data(folder) | Saves::Beside(folder) => folder,
        }
    }
}

/// One piece: bytes stored once, however many assets name them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// The SHA-256 of the bytes as stored, which names the piece.
    pub hash: Hash,
    /// How many bytes are stored.
    pub stored_size: u64,
    pub encoding: Encoding,
    /// How many bytes the piece holds once decoded.
    pub size: u64,
    /// Where the piece starts in a bundle, counted from the bundle's start. `None` in
    /// a folder, where each piece is a file of its own.
    pub offset: Option<u64>,
}

/// One asset: a content id and the piece that holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub kind: Kind,
    pub piece: Hash,
}

/// One place of the game a pack is for, whether or not the pack holds it: a client's
/// pack names the places it may be teleported to, and holds none of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub id: u64,
    /// The most players one server of it takes.
    pub max_players: u32,
    /// Whether players who join the game start here. One place does.
    pub start: bool,
}

/// What a pack holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    /// The id of the build the pack was made for. A reader of another build refuses
    /// it.
    pub build: String,
    /// The sides the pack is for: one pack for single player and the packager's
    /// output, a client pack and a server pack for a game hosted apart.
    pub sides: Sides,
    /// The game's name, as its project file gives it, if the pack was made for a
    /// game: a packaged game keeps its saves and titles its window by it.
    pub game: Option<String>,
    /// The game's id, 0 for a pack that was not made for one.
    pub game_id: u64,
    /// The game's places, in its project's order; none for a pack not made for a game.
    pub places: Vec<Place>,
    /// Where the game's player side keeps a player's saves, if its project chose. A
    /// client pack carries it and a server pack does not: a hosted server's saves
    /// are set where it runs.
    pub saves: Option<Saves>,
    /// How the game's window is, as its developer chose. A server pack says nothing of it.
    pub options: GameOptions,
    pub pieces: BTreeMap<Hash, Piece>,
    /// Each content id and its asset.
    pub assets: BTreeMap<String, Asset>,
    /// References that name an asset by another id: how a place's own reference,
    /// such as an asset id, reaches the asset that stands for it.
    pub aliases: BTreeMap<String, String>,
}

/// Why an index cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexError {
    /// The index is of a later version than this build reads.
    Newer { version: u32 },
    /// The index ends before its `end` line, or its `end` does not match.
    Damaged(String),
    /// A line is wrong. Lines count from 1.
    Malformed { line: usize, what: String },
}

impl fmt::Display for IndexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IndexError::Newer { version } => write!(
                f,
                "the game's files are a newer version (pack version {version}) than this \
                 copy of the game reads (up to {VERSION}). Get the current version of the \
                 game and try again"
            ),
            IndexError::Damaged(what) => write!(f, "the pack's index is damaged: {what}"),
            IndexError::Malformed { line, what } => {
                write!(f, "the pack's index is wrong at line {line}: {what}")
            }
        }
    }
}

impl std::error::Error for IndexError {}

impl Index {
    /// The place players who join the game start in; `None` for a pack not made for a
    /// game.
    pub fn start_place(&self) -> Option<&Place> {
        self.places.iter().find(|place| place.start)
    }

    /// The asset a content id or a reference names, with the id it is held under. A
    /// thumbnail, `rbxthumb://`, is one the pack has a picture for, whatever its size: its
    /// own, the image it is of, the game's icon, or our figure for a person.
    pub fn resolve<'a>(&'a self, id: &'a str) -> Option<(&'a str, &'a Asset)> {
        self.named(id).or_else(|| {
            let thumbnail = Thumbnail::read(id)?;
            self.named(&thumbnail.reference()).or_else(|| {
                let of = thumbnail.stands_for()?;
                self.named(&of)
                    .filter(|(_, asset)| asset.kind == Kind::Image)
            })
        })
    }

    fn named(&self, id: &str) -> Option<(&str, &Asset)> {
        let id = self.aliases.get(id).map_or(id, String::as_str);
        self.assets
            .get_key_value(id)
            .map(|(id, asset)| (id.as_str(), asset))
    }

    /// The assets not fit for the pack's sides: a kind no side of the pack carries,
    /// such as an image in a server pack or a server script in a client pack. Empty
    /// for a pack that is right.
    pub fn misplaced(&self) -> Vec<String> {
        let pack = self.sides.names().join(" and ");
        self.assets
            .iter()
            .filter(|(_, asset)| !asset.kind.sides().meet(self.sides))
            .map(|(id, asset)| {
                format!(
                    "{id} is a {} asset, which a {pack} pack does not carry",
                    asset.kind.name()
                )
            })
            .collect()
    }

    /// Writes the index as text.
    pub fn write(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "{MAGIC} {VERSION}");
        let _ = writeln!(out, "build {}", self.build);
        let _ = writeln!(out, "sides {}", self.sides.names().join(" "));
        if let Some(game) = &self.game {
            let _ = writeln!(out, "game {game}");
        }
        if self.game_id != 0 {
            let _ = writeln!(out, "id {}", self.game_id);
        }
        for place in &self.places {
            let start = if place.start { " start" } else { "" };
            let _ = writeln!(out, "place {} {}{start}", place.id, place.max_players);
        }
        if let Some(saves) = &self.saves {
            let _ = writeln!(out, "saves {} {}", saves.word(), saves.folder());
        }
        let options = self.options.words();
        if !options.is_empty() {
            let _ = writeln!(out, "options {}", options.join(" "));
        }
        for piece in self.pieces.values() {
            let _ = write!(
                out,
                "piece {} {} {} {}",
                piece.hash,
                piece.stored_size,
                piece.encoding.name(),
                piece.size
            );
            if let Some(offset) = piece.offset {
                let _ = write!(out, " at {offset}");
            }
            out.push('\n');
        }
        for (id, asset) in &self.assets {
            let _ = writeln!(out, "asset {} {} {id}", asset.kind.name(), asset.piece);
        }
        for (reference, id) in &self.aliases {
            let _ = writeln!(out, "alias {id} {reference}");
        }
        let end = Hash::of(out.as_bytes());
        let _ = writeln!(out, "end {end}");
        out
    }

    /// Reads an index [`write`](Self::write) wrote, checking its `end`.
    pub fn parse(bytes: &[u8]) -> Result<Index, IndexError> {
        // The version first, so a newer index is named as one whatever else changed.
        let first = bytes.split(|b| *b == b'\n').next().unwrap_or_default();
        let first = std::str::from_utf8(first).unwrap_or_default();
        match first.strip_prefix(MAGIC).map(str::trim) {
            Some(number) => match number.parse::<u32>() {
                Ok(version) if version > VERSION => return Err(IndexError::Newer { version }),
                Ok(_) => {}
                Err(_) => return Err(malformed(1, "the version is not a number")),
            },
            None => {
                return Err(IndexError::Damaged(
                    "it does not start as a PlaceWright pack's index".to_owned(),
                ))
            }
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|_| IndexError::Damaged("it is not text".to_owned()))?;
        let Some(end_at) = text.rfind("\nend ").map(|at| at + 1) else {
            return Err(IndexError::Damaged(
                "it ends early: its last line is missing".to_owned(),
            ));
        };
        let end_line = text[end_at..].trim_end_matches('\n');
        let expected = Hash::from_hex(end_line.trim_start_matches("end "))
            .ok_or_else(|| IndexError::Damaged("its last line is cut short".to_owned()))?;
        if Hash::of(&bytes[..end_at]) != expected {
            return Err(IndexError::Damaged(
                "it does not match its own check".to_owned(),
            ));
        }

        let mut build = None;
        let mut sides = None;
        let mut game = None;
        let mut game_id = 0;
        let mut places: Vec<Place> = Vec::new();
        let mut saves = None;
        let mut options = GameOptions::default();
        let mut pieces = BTreeMap::new();
        let mut assets = BTreeMap::new();
        let mut aliases = BTreeMap::new();
        for (number, line) in text[..end_at].lines().enumerate().skip(1) {
            let number = number + 1;
            let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
            match word {
                "build" if !rest.is_empty() => build = Some(rest.to_owned()),
                "game" if !rest.is_empty() => game = Some(rest.to_owned()),
                "id" => {
                    game_id = rest
                        .parse()
                        .map_err(|_| malformed(number, "the game's id is not a number"))?;
                }
                "place" => {
                    let place = parse_place(rest)
                        .filter(|place| places.iter().all(|other| other.id != place.id))
                        .ok_or_else(|| {
                            malformed(number, "a place is `place <id> <most players> [start]`")
                        })?;
                    places.push(place);
                }
                "saves" => {
                    saves = match rest.split_once(' ') {
                        Some(("data", folder)) if !folder.is_empty() => {
                            Some(Saves::Data(folder.to_owned()))
                        }
                        Some(("beside", folder)) if !folder.is_empty() => {
                            Some(Saves::Beside(folder.to_owned()))
                        }
                        _ => {
                            return Err(malformed(
                                number,
                                "saves are `saves data <folder>` or `saves beside <folder>`",
                            ))
                        }
                    };
                }
                "options" => {
                    options = GameOptions::from_words(rest).ok_or_else(|| {
                        malformed(
                            number,
                            "options are `options [hide-core-menu] [windowed] [no-chat] \
                             [no-player-list]`",
                        )
                    })?;
                }
                "sides" => {
                    let mut found = Sides {
                        client: false,
                        server: false,
                    };
                    for name in rest.split(' ') {
                        match name {
                            "client" => found.client = true,
                            "server" => found.server = true,
                            other => return Err(malformed(number, &format!("no side `{other}`"))),
                        }
                    }
                    sides = Some(found);
                }
                "piece" => {
                    let piece = parse_piece(rest).ok_or_else(|| {
                        malformed(
                            number,
                            "a piece is `piece <hash> <stored size> <encoding> <size> [at <offset>]`",
                        )
                    })?;
                    pieces.insert(piece.hash, piece);
                }
                "asset" => {
                    let mut words = rest.splitn(3, ' ');
                    let (Some(kind), Some(hash), Some(id)) =
                        (words.next(), words.next(), words.next())
                    else {
                        return Err(malformed(number, "an asset is `asset <kind> <hash> <id>`"));
                    };
                    let kind = Kind::named(kind)
                        .ok_or_else(|| malformed(number, &format!("no kind `{kind}`")))?;
                    let piece = Hash::from_hex(hash)
                        .filter(|hash| pieces.contains_key(hash))
                        .ok_or_else(|| malformed(number, "the asset names no piece listed"))?;
                    assets.insert(id.to_owned(), Asset { kind, piece });
                }
                "alias" => {
                    let Some((id, reference)) = rest.split_once(' ') else {
                        return Err(malformed(number, "an alias is `alias <id> <reference>`"));
                    };
                    if !assets.contains_key(id) {
                        return Err(malformed(number, "the alias names no asset listed"));
                    }
                    aliases.insert(reference.to_owned(), id.to_owned());
                }
                _ => return Err(malformed(number, &format!("`{word}` starts no line"))),
            }
        }
        if !places.is_empty() && places.iter().filter(|place| place.start).count() != 1 {
            return Err(IndexError::Damaged(
                "one of its places is the start".to_owned(),
            ));
        }
        Ok(Index {
            build: build.ok_or_else(|| malformed(2, "the build is missing"))?,
            sides: sides.ok_or_else(|| malformed(3, "the sides are missing"))?,
            game,
            game_id,
            places,
            saves,
            options,
            pieces,
            assets,
            aliases,
        })
    }

    /// The part of the index one side's pack holds: the assets of the kinds that side
    /// carries, the pieces they name and the aliases to them.
    pub fn subset(&self, side: Side) -> Index {
        let assets: BTreeMap<String, Asset> = self
            .assets
            .iter()
            .filter(|(_, asset)| asset.kind.sides().has(side))
            .map(|(id, asset)| (id.clone(), asset.clone()))
            .collect();
        let named: BTreeSet<Hash> = assets.values().map(|asset| asset.piece).collect();
        Index {
            build: self.build.clone(),
            sides: side.into(),
            game: self.game.clone(),
            game_id: self.game_id,
            places: self.places.clone(),
            saves: match side {
                Side::Client => self.saves.clone(),
                Side::Server => None,
            },
            options: match side {
                Side::Client => self.options,
                Side::Server => self.options.of_server(),
            },
            pieces: self
                .pieces
                .iter()
                .filter(|(hash, _)| named.contains(hash))
                .map(|(hash, piece)| (*hash, piece.clone()))
                .collect(),
            aliases: self
                .aliases
                .iter()
                .filter(|(_, id)| assets.contains_key(*id))
                .map(|(reference, id)| (reference.clone(), id.clone()))
                .collect(),
            assets,
        }
    }
}

fn malformed(line: usize, what: &str) -> IndexError {
    IndexError::Malformed {
        line,
        what: what.to_owned(),
    }
}

fn parse_place(text: &str) -> Option<Place> {
    let mut words = text.split(' ');
    let (id, max_players) = (words.next()?.parse().ok()?, words.next()?.parse().ok()?);
    let start = match words.next() {
        None => false,
        Some("start") => true,
        Some(_) => return None,
    };
    words.next().is_none().then_some(Place {
        id,
        max_players,
        start,
    })
}

fn parse_piece(rest: &str) -> Option<Piece> {
    let words: Vec<&str> = rest.split(' ').collect();
    let (hash, stored, encoding, size) = match words[..] {
        [hash, stored, encoding, size] | [hash, stored, encoding, size, "at", _] => {
            (hash, stored, encoding, size)
        }
        _ => return None,
    };
    Some(Piece {
        hash: Hash::from_hex(hash)?,
        stored_size: stored.parse().ok()?,
        encoding: match encoding {
            "none" => Encoding::None,
            "deflate" => Encoding::Deflate,
            _ => return None,
        },
        size: size.parse().ok()?,
        offset: match words[..] {
            [.., "at", offset] => Some(offset.parse().ok()?),
            _ => None,
        },
    })
}
