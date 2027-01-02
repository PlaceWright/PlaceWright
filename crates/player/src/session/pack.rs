//! Where the game's content comes from: the game's pack, read through the loader
//! from disk, over HTTP, or, given none, the engine's own pack made in memory; and
//! where a packaged game finds its pack.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use placewright_assets::{disk, FileFetch, Piece, BUNDLE_EXTENSION};
use placewright_native::loose;
use placewright_pack::ids::{self, GAME_ICON, START_PLACE};
use placewright_pack::{
    Fetch, Index, Loaded, Loader, Location, MemoryFetch, PackBuilder, Saves, Side,
};
use placewright_place::Unions;
use placewright_project::{Alone, Problem};
use placewright_rig::{bundled, Clip};
use placewright_roles::{PlaceId, BUILD_ID};

use super::saves;

/// How long the player waits at startup for what its first picture and its scripts
/// need, before it starts and lets the rest fill in.
pub const START_WAIT: Duration = Duration::from_secs(10);

/// How long it waits between two polls meanwhile.
const START_TURN: Duration = Duration::from_millis(2);

/// How long the player waits for the game's start place from its pack.
const PLACE_WAIT: Duration = Duration::from_secs(60);

/// Where the game's pack is, in the order it is looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// Named on the command line with `--pack`: a folder, a `.pwpack` file or an
    /// `http://` URL of either.
    Given(String),
    /// Attached to this executable.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Attached(PathBuf),
    /// Beside this executable, under its name: `MyGame.pwpack` for `MyGame.exe`.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    Beside(PathBuf),
    /// Stored as it is in parts of other files, as in an Android app's: one piece at least,
    /// in order.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Within(Vec<Piece>),
}

impl Found {
    /// The game's name, which its saves are kept under: the executable's, or, for a
    /// pack given by name, the pack's.
    pub fn game_name(&self) -> String {
        let path = match self {
            Found::Given(address) => Path::new(address.trim_end_matches(['/', '\\'])),
            Found::Attached(program) => program.as_path(),
            Found::Beside(pack) => pack.as_path(),
            Found::Within(pieces) => pieces.first().map_or(Path::new(""), |one| &one.file),
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if name.is_empty() {
            "game".to_owned()
        } else {
            name.into_owned()
        }
    }

    /// The fetch and the location to read the pack through.
    fn fetch(&self) -> Result<(Box<dyn Fetch>, Location), String> {
        match self {
            Found::Given(address) => placewright_assets::open(address),
            Found::Attached(program) => Ok((
                Box::new(FileFetch::attached(program)?),
                Location::Bundle(program.display().to_string()),
            )),
            Found::Beside(pack) => Ok((
                Box::new(FileFetch::new()),
                Location::Bundle(pack.display().to_string()),
            )),
            Found::Within(pieces) => Ok((
                Box::new(FileFetch::within(pieces.clone())),
                Location::Bundle("the app's pack".to_owned()),
            )),
        }
    }

    /// A loader over the pack, for one side.
    pub fn loader(&self, side: Side) -> Result<Loader, String> {
        let (fetch, location) = self.fetch()?;
        Ok(Loader::new(fetch, location)
            .expect_build(BUILD_ID)
            .expect_side(side))
    }
}

/// Finds the pack of the executable `program`: one attached to it, else one beside it under
/// its name. `None` if there is none.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub fn find(program: &Path) -> Option<Found> {
    if FileFetch::attached(program).is_ok() {
        return Some(Found::Attached(program.to_owned()));
    }
    let beside = program.with_extension(BUNDLE_EXTENSION);
    beside.is_file().then_some(Found::Beside(beside))
}

/// The asset of an Android app that is the game's pack, where it is one piece. In several,
/// each has its number after this, from 1, and [`PIECES`] has the length of each, one to a
/// line. `placewright-apk` writes them.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const PACK: &str = "game.pwpack";
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub const PIECES: &str = "game.pwpack.pieces";

/// Finds the pack among an app's assets: `lengths` is the text of [`PIECES`], if that is
/// there, and `open` says where the asset of a name lies. `None` if there is none.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn find_within(
    lengths: Option<&str>,
    mut open: impl FnMut(&str) -> Result<Option<Piece>, String>,
) -> Result<Option<Found>, String> {
    let Some(lengths) = lengths else {
        return Ok(open(PACK)?.map(|piece| Found::Within(vec![piece])));
    };
    let mut pieces = Vec::new();
    for (n, len) in (1..).zip(lengths.lines()) {
        let name = format!("{PACK}.{n}");
        let piece = open(&name)?.filter(|piece| len.parse() == Ok(piece.len));
        pieces.push(piece.ok_or_else(|| {
            format!("a part of the game's files, `{name}`, is missing or damaged. Install it again")
        })?);
    }
    Ok((!pieces.is_empty()).then_some(Found::Within(pieces)))
}

/// The client's file of where to join, beside its executable: a client made for a
/// hosted game, opened with no arguments, joins the coordinator it names.
pub const JOIN_FILE: &str = "join.toml";

/// Where to join, as a join file gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinFile {
    pub coordinator: String,
    /// The game key's public half.
    pub game_key: String,
    /// Whether the coordinator is trusted by the game key alone.
    pub locked_down: bool,
}

/// The join file beside `program`. `None` if there is no such file.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub fn join_file(program: &Path) -> Result<Option<JoinFile>, String> {
    let path = program.with_file_name(JOIN_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(disk::cannot_read(&path, &error)),
    };
    read_join_file(&text).map(Some)
}

/// What a join file's text says.
pub fn read_join_file(text: &str) -> Result<JoinFile, String> {
    let wrong =
        |what: &str| format!("`{JOIN_FILE}` is damaged: {what}. Unpack the whole game again");
    let document: toml_edit::DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| wrong(error.message()))?;
    let field = |name: &str| {
        document
            .get(name)
            .and_then(toml_edit::Item::as_str)
            .map(str::to_owned)
            .ok_or_else(|| wrong(&format!("it has no `{name}`")))
    };
    // One that does not read is not taken for a client that trusts more.
    let locked_down = match document.get("locked-down") {
        None => false,
        Some(item) => item
            .as_bool()
            .ok_or_else(|| wrong("`locked-down` is not true or false"))?,
    };
    Ok(JoinFile {
        coordinator: field("coordinator")?,
        game_key: field("game-key")?,
        locked_down,
    })
}

/// Polls `loader` until `take` makes something of what came, for at most `limit` from
/// now; `started` is where the loader's clock starts. `None` if the time ran out, and an
/// error if the pack cannot be read.
fn wait_for<T>(
    loader: &mut Loader,
    started: Instant,
    limit: Duration,
    mut take: impl FnMut(&Loader, Vec<Loaded>) -> Option<T>,
) -> Result<Option<T>, String> {
    let until = started.elapsed() + limit;
    while started.elapsed() < until {
        let came = loader.poll(started.elapsed().as_secs_f64());
        if let Some(taken) = take(loader, came) {
            return Ok(Some(taken));
        }
        if let Some(error) = loader.failure() {
            return Err(format!("cannot read the game's files: {error}"));
        }
        std::thread::sleep(START_TURN);
    }
    Ok(None)
}

/// The index of the game's pack, as the player's side reads it: the build the game
/// says and compares from startup on, the game's name and where it keeps saves.
/// Waits for it, at most [`PLACE_WAIT`].
pub fn index_of(found: &Found) -> Result<Index, String> {
    let mut loader = found.loader(Side::Client)?;
    wait_for(&mut loader, Instant::now(), PLACE_WAIT, |loader, _| {
        loader.index().cloned()
    })?
    .ok_or_else(|| "the game's files did not load in time".to_owned())
}

/// Where a packaged game keeps a player's saves when no folder is given: where its
/// pack says, in the player's application data or beside the executable `program`,
/// else in the player's application data in a folder named for the game.
pub fn save_folder(saves: Option<&Saves>, game: &str, program: &Path) -> Result<PathBuf, String> {
    let parts = |folder: &str| folder.split('/').collect::<PathBuf>();
    match saves {
        None => saves::in_user_data(game),
        Some(Saves::Data(folder)) => saves::in_user_data(parts(folder)),
        Some(Saves::Beside(folder)) => {
            let beside = program.parent().ok_or(saves::NOWHERE)?;
            Ok(beside.join(parts(folder)))
        }
    }
}

/// The words a player is shown when the game's pack is not there.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub fn missing(program: &Path) -> String {
    let name = program
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let pack = program
        .with_extension(BUNDLE_EXTENSION)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    format!(
        "The game's files are missing: `{pack}` should be in the same folder as `{name}`. \
         Unpack the whole game again, keeping its files together."
    )
}

/// A place of the game from its pack, baked, which
/// `placewright_assets::content::read_place` reads: the start place for `None`. Waits
/// for it, at most [`PLACE_WAIT`].
pub fn place(found: &Found, place: Option<PlaceId>) -> Result<Vec<u8>, String> {
    let (id, name) = match place {
        Some(place) => (ids::place(place.0), format!("place {place}")),
        None => (START_PLACE.to_owned(), "start place".to_owned()),
    };
    let mut loader = found.loader(Side::Server)?;
    loader.request(&id);
    let place = wait_for(&mut loader, Instant::now(), PLACE_WAIT, |_, mut came| {
        came.pop().map(|loaded| loaded.result)
    })?
    .ok_or_else(|| format!("the game's {name} did not load in time"))?;
    place.map_err(|error| format!("cannot read the game's {name}: {error}"))
}

/// Where what a place played with no pack needs is.
pub fn around(alone: &Alone) -> loose::Around {
    loose::Around {
        name: alone.name.clone(),
        assets: alone.assets.clone(),
        game: alone.game.clone(),
    }
}

/// Adds what a place played with no pack shows to the engine's own pack.
fn add_place(builder: &mut PackBuilder, place: &Path) -> Result<(), String> {
    let alone = placewright_project::alone(place);
    let said = |problem: Problem| problem.to_string();
    let mut unions = Unions::default();
    // The place is opened again only for its unions, of which most places have none.
    if alone.may_hold_unions().map_err(said)? {
        let classes = Rc::new(placewright_classdata::class_db());
        let mut model = alone.open(&classes).map_err(said)?.model;
        unions = loose::mesh_unions(&mut model, &alone.assets);
    }
    loose::add_place(builder, &around(&alone), &unions)
}

/// What the window and every join need of the game's client content, read away
/// from the window, on a thread of its own, as it opens: the engine's own pack when
/// the game has none, the default clips and the game's icon.
pub struct Content {
    /// The files of the engine's own pack, when the game has no pack of its own.
    built_in: Option<MemoryFetch>,
    /// The default clips the pack holds, each as its id and its text.
    clip_texts: Vec<(String, String)>,
    /// The game's icon, as RGBA pixels with its side, if its pack holds one.
    pub icon: Option<(Vec<u8>, u32, u32)>,
}

impl Content {
    /// Reads the content of the pack found, or makes the engine's own pack if there
    /// is none. Takes a while: the engine's pack compresses its images.
    ///
    /// `place` is a place played with no pack: its unions' meshes and the files of its
    /// assets folder go in the engine's pack, so they are drawn.
    pub fn read(found: Option<&Found>, place: Option<&Path>) -> Result<Content, String> {
        let started = Instant::now();
        let built_in = match found {
            Some(_) => None,
            None => Some(placewright_assets::built_in_files(
                BUILD_ID,
                Side::Client,
                |builder| place.map_or(Ok(()), |place| add_place(builder, place)),
            )?),
        };
        let mut content = Content {
            built_in,
            clip_texts: Vec::new(),
            icon: None,
        };
        let mut loader = content.open(found)?;
        content.clip_texts = clip_texts(&mut loader, started)?;
        if found.is_some() {
            content.icon = icon(&mut loader, started);
        }
        Ok(content)
    }

    /// The default clips the pack holds. One that cannot be read is warned of, and
    /// the clip compiled into the engine plays in its place.
    pub fn clips(&self) -> Vec<(String, Clip)> {
        let mut clips = Vec::new();
        for (id, text) in &self.clip_texts {
            match Clip::parse(text) {
                Ok(clip) => clips.push((id.clone(), clip)),
                Err(error) => {
                    eprintln!("placewright-player: cannot load the animation `{id}`: {error}")
                }
            }
        }
        clips
    }

    /// A loader over the game's client content: the pack found, or, if there is
    /// none, the engine's own pack.
    pub fn open(&self, found: Option<&Found>) -> Result<Loader, String> {
        match (found, &self.built_in) {
            (Some(found), _) => found.loader(Side::Client),
            (None, Some(files)) => Ok(placewright_assets::built_in_over(
                BUILD_ID,
                Side::Client,
                files.clone(),
            )),
            (None, None) => placewright_assets::built_in(BUILD_ID, Side::Client),
        }
    }
}

/// The text of each default clip in the pack. One that cannot be had is warned of,
/// and the clip compiled into the engine plays in its place.
fn clip_texts(loader: &mut Loader, started: Instant) -> Result<Vec<(String, String)>, String> {
    for (id, _) in bundled::CLIP_TEXTS {
        loader.request(id);
    }
    let mut clips = Vec::new();
    wait_for(loader, started, START_WAIT, |loader, came| {
        for loaded in came {
            let clip = loaded
                .result
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    String::from_utf8(bytes).map_err(|_| "it is not text".to_owned())
                });
            match clip {
                Ok(clip) => clips.push((loaded.id, clip)),
                Err(error) => eprintln!(
                    "placewright-player: cannot load the animation `{}`: {error}",
                    loaded.id
                ),
            }
        }
        (loader.pending() == 0).then_some(())
    })?;
    Ok(clips)
}

/// The game's icon from its pack, as RGBA pixels with its side, for the window. `None`
/// if the pack holds none or it cannot be read; waits at most [`START_WAIT`].
pub fn icon(loader: &mut Loader, started: Instant) -> Option<(Vec<u8>, u32, u32)> {
    loader.request(GAME_ICON);
    let icon = wait_for(loader, started, START_WAIT, |_, mut came| came.pop());
    let png = icon.ok()??.result.ok()?;
    let image = placewright_pack::image::decode_png(&png).ok()?;
    Some((image.rgba, image.width, image.height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use placewright_pack::{Kind, MemoryFetch, PackBuilder, Sides};

    fn loader(icon: Option<Vec<u8>>) -> Loader {
        let mut builder = PackBuilder::new();
        builder.add("placewright://other", Kind::Image, vec![1, 2, 3]);
        if let Some(png) = icon {
            builder.add(GAME_ICON, Kind::Image, png);
        }
        let pack = builder.build("b", Sides::BOTH).unwrap();
        let mut fetch = MemoryFetch::new();
        fetch.insert_folder("game", pack.folder());
        Loader::new(Box::new(fetch), Location::Folder("game".to_owned()))
    }

    #[test]
    fn a_game_saves_where_its_pack_says() {
        let program = Path::new("games").join("My Game").join("My Game.exe");
        assert_eq!(
            save_folder(Some(&Saves::Beside("saves/one".into())), "G", &program).unwrap(),
            Path::new("games").join("My Game").join("saves").join("one")
        );
        // In application data: the folder named, else the game's name.
        if let Some(data) = placewright_store::save_folder("") {
            assert_eq!(
                save_folder(Some(&Saves::Data("Studio/G".into())), "G", &program).unwrap(),
                data.join("Studio").join("G")
            );
            assert_eq!(save_folder(None, "G", &program).unwrap(), data.join("G"));
        }
    }

    #[test]
    fn the_window_takes_the_games_icon_from_its_pack() {
        let rgba = [10, 20, 30, 255].repeat(16 * 16);
        let png = placewright_pack::image::encode_png(16, 16, &rgba).unwrap();
        let started = Instant::now();
        assert_eq!(icon(&mut loader(Some(png)), started), Some((rgba, 16, 16)));
        // A pack with none gives none, at once, and the loader still serves the rest.
        let mut without = loader(None);
        assert_eq!(icon(&mut without, started), None);
        assert!(started.elapsed() < START_WAIT);
        without.request("placewright://other");
        let mut got = Vec::new();
        while got.is_empty() && started.elapsed() < START_WAIT {
            got = without.poll(started.elapsed().as_secs_f64());
        }
        assert_eq!(got[0].result.as_deref().ok(), Some(&[1u8, 2, 3][..]));
    }
}
