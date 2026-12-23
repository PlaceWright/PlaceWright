//! Where the game's content comes from: the game's pack, read through the loader
//! from disk, over HTTP, or, given none, the engine's own pack made in memory; and
//! where a packaged game finds its pack.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use placewright_assets::{FileFetch, BUNDLE_EXTENSION};
use placewright_pack::{Fetch, Index, Loader, Location, Saves, Side};
use placewright_rig::{bundled, Clip};
use placewright_roles::BUILD_ID;

/// How long the player waits at startup for what its first picture and its scripts
/// need, before it starts and lets the rest fill in.
pub const START_WAIT: Duration = Duration::from_secs(10);

/// How long it waits between two polls meanwhile.
const START_TURN: Duration = Duration::from_millis(2);

/// How long the player waits for the game's start place from its pack.
const PLACE_WAIT: Duration = Duration::from_secs(60);

/// The reference of the place a packaged game starts in: the packager makes it
/// stand for the start place's baked place.
pub const START_PLACE: &str = placewright_assets::content::START_PLACE;

/// The place a packaged game starts in, as its pack holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartPlace {
    /// The baked place, which `placewright_assets::content::read_place` reads.
    pub bytes: Vec<u8>,
    /// The game's name, if the pack's index gives one.
    pub game: Option<String>,
}

/// Where the game's pack is, in the order it is looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// Named on the command line with `--pack`: a folder, a `.pwpack` file or an
    /// `http://` URL of either.
    Given(String),
    /// Attached to this executable.
    Attached(PathBuf),
    /// Beside this executable, under its name: `MyGame.pwpack` for `MyGame.exe`.
    Beside(PathBuf),
}

impl Found {
    /// The game's name, which its saves are kept under: the executable's, or, for a
    /// pack given by name, the pack's.
    pub fn game_name(&self) -> String {
        let path = match self {
            Found::Given(address) => Path::new(address.trim_end_matches(['/', '\\'])),
            Found::Attached(program) => program.as_path(),
            Found::Beside(pack) => pack.as_path(),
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

/// Finds the game's pack: the one `given` names, else one attached to the executable
/// `program`, else one beside it under its name. `None` if there is none.
pub fn find(given: Option<&str>, program: &Path) -> Option<Found> {
    if let Some(given) = given {
        return Some(Found::Given(given.to_owned()));
    }
    if FileFetch::attached(program).is_ok() {
        return Some(Found::Attached(program.to_owned()));
    }
    let beside = program.with_extension(BUNDLE_EXTENSION);
    beside.is_file().then_some(Found::Beside(beside))
}

/// The client's file of where to join, beside its executable: a client made for a
/// hosted game, opened with no arguments, joins the coordinator it names.
pub const JOIN_FILE: &str = "join.toml";

/// Where to join, as the join file beside `program` gives it: the coordinator's
/// address and the game key's public half. `None` if there is no such file.
pub fn join_file(program: &Path) -> Result<Option<(String, String)>, String> {
    let path = program.with_file_name(JOIN_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot read `{}`: {error}", path.display())),
    };
    let wrong = |what: &str| {
        format!(
            "`{}` is damaged: {what}. Unpack the whole game again",
            path.display()
        )
    };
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
    Ok(Some((field("coordinator")?, field("game-key")?)))
}

/// The index of the game's pack, as the player's side reads it: the build the game
/// says and compares from startup on, the game's name and where it keeps saves.
/// Waits for it, at most [`PLACE_WAIT`].
pub fn index_of(found: &Found) -> Result<Index, String> {
    let mut loader = found.loader(Side::Client)?;
    let started = Instant::now();
    while started.elapsed() < PLACE_WAIT {
        loader.poll(started.elapsed().as_secs_f64());
        if let Some(index) = loader.index() {
            return Ok(index.clone());
        }
        if let Some(error) = loader.failure() {
            return Err(format!("cannot read the game's files: {error}"));
        }
        std::thread::sleep(START_TURN);
    }
    Err("the game's files did not load in time".to_owned())
}

/// Where a packaged game keeps a player's saves when no folder is given: where its
/// pack says, in the player's application data or beside the executable `program`,
/// else in the player's application data in a folder named for the game.
pub fn save_folder(saves: Option<&Saves>, game: &str, program: &Path) -> Result<PathBuf, String> {
    let nowhere = || "there is no folder to save in: give one with `--save`".to_owned();
    let parts = |folder: &str| folder.split('/').collect::<PathBuf>();
    match saves {
        None => placewright_store::save_folder(game).ok_or_else(nowhere),
        Some(Saves::Data(folder)) => {
            placewright_store::save_folder(parts(folder)).ok_or_else(nowhere)
        }
        Some(Saves::Beside(folder)) => {
            let beside = program.parent().ok_or_else(nowhere)?;
            Ok(beside.join(parts(folder)))
        }
    }
}

/// The words a player is shown when the game's pack is not there.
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

/// The place the game starts in, from its pack, with the game's name. Waits for it,
/// at most [`PLACE_WAIT`].
pub fn start_place(found: &Found) -> Result<StartPlace, String> {
    let mut loader = found.loader(Side::Server)?;
    loader.request(START_PLACE);
    let started = Instant::now();
    while started.elapsed() < PLACE_WAIT {
        if let Some(loaded) = loader.poll(started.elapsed().as_secs_f64()).pop() {
            let bytes = loaded
                .result
                .map_err(|error| format!("cannot read the game's start place: {error}"))?;
            let game = loader.index().and_then(|index| index.game.clone());
            return Ok(StartPlace { bytes, game });
        }
        if let Some(error) = loader.failure() {
            return Err(format!("cannot read the game's files: {error}"));
        }
        std::thread::sleep(START_TURN);
    }
    Err("the game's start place did not load in time".to_owned())
}

/// A pack's files, each its path in the pack and its bytes.
type Files = Vec<(String, Vec<u8>)>;

/// What the window and every join need of the game's client content, read away
/// from the window, on a thread of its own, as it opens: the engine's own pack when
/// the game has none, the default clips and the game's icon.
pub struct Content {
    /// The files of the engine's own pack, when the game has no pack of its own.
    built_in: Option<Arc<Files>>,
    /// The default clips the pack holds, each as its id and its text.
    clip_texts: Vec<(String, String)>,
    /// The game's icon, as RGBA pixels with its side, if its pack holds one.
    pub icon: Option<(Vec<u8>, u32, u32)>,
}

impl Content {
    /// Reads the content of the pack found, or makes the engine's own pack if there
    /// is none. Takes a while: the engine's pack compresses its images.
    ///
    /// `loose` is the assets folder beside a place played with no pack: its files
    /// go in the engine's pack, so the place's own images and meshes are drawn.
    pub fn read(found: Option<&Found>, loose: Option<&Path>) -> Result<Content, String> {
        let started = Instant::now();
        let built_in = match found {
            Some(_) => None,
            None => Some(Arc::new(placewright_assets::built_in_files(
                BUILD_ID,
                Side::Client,
                |builder| loose.map_or(Ok(()), |folder| add_loose(builder, folder)),
            )?)),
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
                files.as_ref().clone(),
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
    let until = started.elapsed() + START_WAIT;
    while loader.pending() > 0 && started.elapsed() < until {
        for loaded in loader.poll(started.elapsed().as_secs_f64()) {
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
        if let Some(error) = loader.failure() {
            return Err(format!("cannot read the game's files: {error}"));
        }
        std::thread::sleep(START_TURN);
    }
    Ok(clips)
}

/// The id of the game's icon in its pack, where the packager puts a project's
/// `game.icon`.
pub const GAME_ICON: &str = "placewright://game/icon";

/// The game's icon from its pack, as RGBA pixels with its side, for the window. `None`
/// if the pack holds none or it cannot be read; waits at most [`START_WAIT`].
pub fn icon(loader: &mut Loader, started: Instant) -> Option<(Vec<u8>, u32, u32)> {
    loader.request(GAME_ICON);
    let until = started.elapsed() + START_WAIT;
    while started.elapsed() < until && loader.failure().is_none() {
        if let Some(loaded) = loader.poll(started.elapsed().as_secs_f64()).pop() {
            let image = loaded
                .result
                .ok()
                .and_then(|bytes| placewright_pack::image::decode_png(&bytes).ok())?;
            return Some((image.rgba, image.width, image.height));
        }
        std::thread::sleep(START_TURN);
    }
    None
}

/// Adds every file of an assets folder that the engine can use, under the ways a
/// place writes its id: a file named for an asset id that is a PNG or JPEG image, a
/// mesh or a WAV sound. Any other is left out, as the packager would leave it.
fn add_loose(builder: &mut placewright_pack::PackBuilder, folder: &Path) -> Result<(), String> {
    use placewright_pack::Kind;
    let Ok(read) = std::fs::read_dir(folder) else {
        return Ok(());
    };
    let mut paths: Vec<PathBuf> = read.flatten().map(|item| item.path()).collect();
    paths.sort();
    for path in paths {
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<u64>().ok());
        let (Some(id), true) = (id, path.is_file()) else {
            continue;
        };
        let bytes = std::fs::read(&path)
            .map_err(|error| format!("cannot read `{}`: {error}", path.display()))?;
        let kind = if bytes.starts_with(b"\x89PNG") || bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            Kind::Image
        } else if bytes.starts_with(b"version ") {
            Kind::Mesh
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE") {
            Kind::Sound
        } else {
            continue;
        };
        let ours = format!("placewright://assets/{id}");
        builder.add(&ours, kind, bytes);
        for reference in [
            format!("rbxassetid://{id}"),
            format!("http://www.roblox.com/asset/?id={id}"),
            format!("https://www.roblox.com/asset/?id={id}"),
        ] {
            builder.alias(&reference, &ours);
        }
    }
    Ok(())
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
    fn a_place_played_alone_takes_the_assets_folder_beside_it() {
        let folder = std::env::temp_dir().join(format!("pw-loose-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let png = placewright_pack::image::encode_png(1, 1, &[1, 2, 3, 255]).unwrap();
        std::fs::write(folder.join("42.png"), &png).unwrap();
        std::fs::write(folder.join("43.rbxm"), b"<roblox!").unwrap();
        std::fs::write(folder.join("notes.png"), &png).unwrap();
        let mut builder = PackBuilder::new();
        add_loose(&mut builder, &folder).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let index = builder.build("test", Sides::CLIENT).unwrap().index;
        assert!(index.resolve("rbxassetid://42").is_some());
        assert!(index
            .resolve("https://www.roblox.com/asset/?id=42")
            .is_some());
        assert!(index.resolve("rbxassetid://43").is_none());
        // No folder is no assets, and no fault.
        add_loose(&mut PackBuilder::new(), &folder).unwrap();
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
        // Where the packager puts it.
        assert_eq!(GAME_ICON, placewright_packager::icon::ICON_ID);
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
