//! The assets a project's places name, and the files the developer supplies for them.
//!
//! The files are kept in one folder beside the project file, `assets` unless
//! `assets.folder` says otherwise, each named for its asset's id: `123456.png`,
//! `123456.ogg`, `123456`. The folder is the whole record: the same folder builds the
//! same game on any machine. A file's type is read from its contents, not its name.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use placewright_pack::{Kind, PackBuilder};

use crate::asset_refs::ids::{self, Sure};
use crate::asset_refs::references::{self, AssetKind, Resolution};
use crate::project::Project;
use crate::report::{MadeId, PlaceReport, Use};

/// What is added to the name of a file another has taken the place of. Such a file is
/// no longer read.
pub const REPLACED: &str = "replaced";

/// The type of a file, as its first bytes tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileType {
    Png,
    Jpeg,
    Gif,
    Bmp,
    Webp,
    Wav,
    Ogg,
    Mp3,
    Flac,
    Mesh,
    Fbx,
    /// A model file, binary or XML: a model, a module or an animation.
    Model,
    /// The list of a surface appearance's images, which its other properties name too.
    TexturePack,
    Font,
    Video,
    /// A web page, which is never an asset.
    Page,
    Unknown,
}

impl FileType {
    /// Tells a file's type from its contents.
    pub fn of(bytes: &[u8]) -> FileType {
        let starts = |head: &[u8]| bytes.starts_with(head);
        let holds = |at: usize, word: &[u8]| bytes.get(at..at + word.len()) == Some(word);
        let text = |word: &str| {
            let skip = bytes
                .iter()
                .take_while(|b| b.is_ascii_whitespace() || b"\xef\xbb\xbf".contains(b))
                .count();
            bytes
                .get(skip..skip + word.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(word.as_bytes()))
        };
        if starts(b"\x89PNG\r\n\x1a\n") {
            FileType::Png
        } else if starts(b"\xff\xd8\xff") {
            FileType::Jpeg
        } else if starts(b"GIF8") {
            FileType::Gif
        } else if starts(b"RIFF") && holds(8, b"WEBP") {
            FileType::Webp
        } else if starts(b"RIFF") && holds(8, b"WAVE") {
            FileType::Wav
        } else if starts(b"OggS") {
            FileType::Ogg
        } else if starts(b"fLaC") {
            FileType::Flac
        } else if starts(b"<roblox>") {
            FileType::TexturePack
        } else if starts(b"<roblox") {
            FileType::Model
        } else if starts(b"version ") && bytes.get(8).is_some_and(u8::is_ascii_digit) {
            FileType::Mesh
        } else if starts(b"Kaydara FBX") {
            FileType::Fbx
        } else if starts(b"\0\x01\0\0") || starts(b"OTTO") {
            FileType::Font
        } else if starts(b"\x1a\x45\xdf\xa3") || holds(4, b"ftyp") {
            FileType::Video
        } else if text("<!doctype html") || text("<html") {
            FileType::Page
        } else if starts(b"ID3")
            || matches!(bytes, [0xff, second, third, ..]
                if second & 0xe6 == 0xe2 && third & 0xf0 != 0xf0)
        {
            FileType::Mp3
        } else if starts(b"BM") && holds(6, &[0; 4]) {
            FileType::Bmp
        } else {
            FileType::Unknown
        }
    }

    /// The extension a file of this type is given.
    pub fn extension(self) -> Option<&'static str> {
        Some(match self {
            FileType::Png => "png",
            FileType::Jpeg => "jpg",
            FileType::Gif => "gif",
            FileType::Bmp => "bmp",
            FileType::Webp => "webp",
            FileType::Wav => "wav",
            FileType::Ogg => "ogg",
            FileType::Mp3 => "mp3",
            FileType::Flac => "flac",
            FileType::Mesh => "mesh",
            FileType::Fbx => "fbx",
            FileType::Model => "rbxm",
            FileType::TexturePack => "xml",
            FileType::Font => "ttf",
            FileType::Video => "webm",
            FileType::Page => "html",
            FileType::Unknown => return None,
        })
    }

    /// The kinds of asset a file of this type can be; empty when that is not known.
    fn kinds(self) -> &'static [AssetKind] {
        match self {
            FileType::Png | FileType::Jpeg | FileType::Gif | FileType::Bmp | FileType::Webp => {
                &[AssetKind::Image]
            }
            FileType::Wav | FileType::Ogg | FileType::Mp3 | FileType::Flac => &[AssetKind::Sound],
            FileType::Mesh | FileType::Fbx => &[AssetKind::Mesh],
            FileType::Model => &[AssetKind::Model, AssetKind::Module, AssetKind::Animation],
            FileType::Font => &[AssetKind::Font],
            FileType::Video => &[AssetKind::Video],
            FileType::TexturePack | FileType::Page | FileType::Unknown => &[],
        }
    }

    /// The kind of pack asset the engine reads a file of this type as, or why it reads
    /// none.
    fn packed_as(self) -> Result<Kind, &'static str> {
        match self {
            FileType::Png | FileType::Jpeg => Ok(Kind::Image),
            FileType::Wav => Ok(Kind::Sound),
            FileType::Gif | FileType::Bmp | FileType::Webp => {
                Err("the engine draws PNG and JPEG images alone. Save it as a PNG to use it")
            }
            FileType::Ogg | FileType::Mp3 | FileType::Flac => {
                Err("the engine plays WAV sounds alone. Save it as a WAV to use it")
            }
            FileType::Mesh => Ok(Kind::Mesh),
            FileType::Fbx => Err("the engine reads mesh files, not models as they are made"),
            FileType::Model => {
                Err("the engine loads no models, modules or animations by asset id yet")
            }
            FileType::TexturePack => {
                Err("it only lists the images of a surface, which the place names one by one")
            }
            FileType::Font => Err("the engine draws text in its own fonts alone"),
            FileType::Video => Err("the engine plays no video"),
            FileType::Page => Err("it is a web page and not an asset"),
            FileType::Unknown => Err("its type is not one this knows"),
        }
    }
}

impl fmt::Display for FileType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FileType::Png => "PNG image",
            FileType::Jpeg => "JPEG image",
            FileType::Gif => "GIF image",
            FileType::Bmp => "BMP image",
            FileType::Webp => "WebP image",
            FileType::Wav => "WAV sound",
            FileType::Ogg => "Ogg sound",
            FileType::Mp3 => "MP3 sound",
            FileType::Flac => "FLAC sound",
            FileType::Mesh => "mesh",
            FileType::Fbx => "FBX model",
            FileType::Model => "model file",
            FileType::TexturePack => "list of a surface's images",
            FileType::Font => "font",
            FileType::Video => "video",
            FileType::Page => "web page",
            FileType::Unknown => "file of an unknown type",
        })
    }
}

/// A file in the assets folder that is named for an asset's id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetFile {
    pub path: PathBuf,
    pub file_type: FileType,
    pub size: u64,
    /// The kind of pack asset it becomes, or why it becomes none: the engine does not
    /// read its type, or the file is damaged.
    pub packed: Result<Kind, String>,
}

impl AssetFile {
    fn read(path: &Path) -> Result<AssetFile, String> {
        let bytes = std::fs::read(path)
            .map_err(|error| format!("cannot read the asset file {}: {error}", path.display()))?;
        let file_type = FileType::of(&bytes);
        let packed = file_type
            .packed_as()
            .map_err(str::to_owned)
            .and_then(|kind| {
                match kind {
                    Kind::Sound => placewright_sound::wav::read(&bytes).map(|_| ()),
                    Kind::Mesh => placewright_mesh::read(&bytes)
                        .map(|_| ())
                        .map_err(|why| why.to_string()),
                    _ => placewright_pack::image::decode(&bytes).map(|_| ()),
                }
                .map(|()| kind)
                .map_err(|why| format!("the file cannot be read: {why}"))
            });
        Ok(AssetFile {
            path: path.to_owned(),
            file_type,
            size: bytes.len() as u64,
            packed,
        })
    }

    /// The file's name.
    pub fn name(&self) -> String {
        file_name(&self.path)
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The asset id a file is named for: its name, less one extension, is the id's digits.
pub fn id_of_file(path: &Path) -> Option<u64> {
    let stem = path.file_stem()?.to_str()?;
    if path.extension().is_some_and(|e| e == REPLACED) || !stem.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    ids::check(stem, Sure::Meant).ok()
}

/// What each file held when it was last read, by its size and time, so that looking at
/// the folder again reads only what is new.
#[derive(Clone, Debug, Default)]
pub struct Seen(HashMap<PathBuf, (u64, Option<SystemTime>, AssetFile)>);

impl Seen {
    /// Has the files of an asset read again, however little they seem to have changed.
    pub fn forget(&mut self, id: u64) {
        self.0.retain(|path, _| id_of_file(path) != Some(id));
    }
}

/// What the assets folder holds.
#[derive(Clone, Debug, Default)]
pub struct Files {
    /// The files for each asset id. More than one is a mistake to put right.
    pub by_id: BTreeMap<u64, Vec<AssetFile>>,
    /// The names of files that are not named for an id, and so are not used.
    pub unnamed: Vec<String>,
}

impl Files {
    /// Looks at the folder. One that is not there holds nothing.
    pub fn read(folder: &Path, seen: &mut Seen) -> Result<Files, String> {
        let mut files = Files::default();
        let failed = |error| {
            format!(
                "cannot read the assets folder {}: {error}",
                folder.display()
            )
        };
        let read = match std::fs::read_dir(folder) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(files),
            Err(error) => return Err(failed(error)),
        };
        let mut paths = Vec::new();
        for item in read {
            let item = item.map_err(failed)?;
            let path = item.path();
            let meta = std::fs::metadata(&path).map_err(failed)?;
            if meta.is_file() {
                paths.push((path, meta.len(), meta.modified().ok()));
            }
        }
        paths.sort();
        for (path, size, time) in paths {
            let Some(id) = id_of_file(&path) else {
                let name = file_name(&path);
                let set_aside = path.extension().is_some_and(|e| e == REPLACED);
                if !set_aside && !name.starts_with('.') {
                    files.unnamed.push(name);
                }
                continue;
            };
            let file = match seen.0.get(&path) {
                Some((s, t, file)) if *s == size && *t == time && t.is_some() => file.clone(),
                _ => AssetFile::read(&path)?,
            };
            seen.0.insert(path, (size, time, file.clone()));
            files.by_id.entry(id).or_default().push(file);
        }
        Ok(files)
    }
}

/// Puts an asset's bytes in the folder, named for its id and its type, whole or not at
/// all. A file the asset had is kept, `.replaced` added to its name. `extension` names
/// the file when its contents do not tell its type.
pub fn store(
    folder: &Path,
    id: u64,
    bytes: &[u8],
    extension: Option<&str>,
) -> Result<PathBuf, String> {
    let failed =
        |path: &Path, error: std::io::Error| format!("cannot write {}: {error}", path.display());
    std::fs::create_dir_all(folder).map_err(|error| failed(folder, error))?;
    let name = match FileType::of(bytes).extension().or(extension) {
        Some(extension) => format!("{id}.{extension}"),
        None => id.to_string(),
    };
    let path = folder.join(name);
    let part = folder.join(format!(".{id}.part"));
    std::fs::write(&part, bytes).map_err(|error| failed(&part, error))?;
    let had: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|error| failed(folder, error))?
        .flatten()
        .map(|item| item.path())
        .filter(|old| id_of_file(old) == Some(id) && old.is_file())
        .collect();
    for old in had {
        if old == path && std::fs::read(&old).is_ok_and(|old| old == bytes) {
            continue;
        }
        let aside = free_name(&old);
        std::fs::rename(&old, &aside).map_err(|error| failed(&aside, error))?;
    }
    std::fs::rename(&part, &path).map_err(|error| failed(&path, error))?;
    Ok(path)
}

/// `<name>.replaced`, or `<name>.2.replaced` and on when that is taken.
fn free_name(old: &Path) -> PathBuf {
    let name = file_name(old);
    (1..)
        .map(|n| match n {
            1 => format!("{name}.{REPLACED}"),
            n => format!("{name}.{n}.{REPLACED}"),
        })
        .map(|name| old.with_file_name(name))
        .find(|path| !path.exists())
        .expect("a name is free")
}

/// Copies a file the developer chose into the folder as an asset's.
pub fn attach(folder: &Path, id: u64, file: &Path) -> Result<PathBuf, String> {
    let reference = references::reference_to(id);
    if matches!(references::resolve(&reference), Resolution::Replaced(_)) {
        return Err(format!(
            "asset {id} is one of the defaults, which the engine's own original stands for"
        ));
    }
    let bytes =
        std::fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    if bytes.is_empty() {
        return Err(format!("{} is empty", file.display()));
    }
    let same =
        |a: &Path| matches!((a.canonicalize(), file.canonicalize()), (Ok(a), Ok(b)) if a == b);
    let in_folder = file.parent().is_some_and(
        |parent| matches!((parent.canonicalize(), folder.canonicalize()), (Ok(a), Ok(b)) if a == b),
    );
    if in_folder && id_of_file(file) == Some(id) && same(file) {
        return Ok(file.to_owned());
    }
    store(
        folder,
        id,
        &bytes,
        file.extension().and_then(|extension| extension.to_str()),
    )
}

/// What an asset is known by.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Id(u64),
    /// A reference that names no id.
    Other(String),
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Id(id) => f.write_str(&references::reference_to(*id)),
            Key::Other(reference) => f.write_str(reference),
        }
    }
}

/// Where an asset stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// The engine's own original stands for it.
    Ours(&'static str),
    /// Nothing is needed, for the reason given.
    SetAside(&'static str),
    /// The project has a file for it.
    Supplied(AssetFile),
    /// The project has several files for it, by name: one must go.
    Clash(Vec<String>),
    /// The project has no file for it.
    Missing,
    /// The project has no file for it, and says it is not an asset: it was only possible.
    Skipped,
    /// It names no asset id, so no file can stand for it.
    NoFile(&'static str),
}

/// One asset the project's places name, or one it has a file for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub key: Key,
    /// What it is, by every use that tells.
    pub kinds: BTreeSet<AssetKind>,
    /// Where it is used, in the places' order: none for a file no place names, which
    /// is packed all the same, as a script may make its id as it runs.
    pub uses: Vec<Use>,
    /// Whether the developer added it to the project by hand.
    pub added: bool,
    pub status: Status,
}

impl Asset {
    pub fn id(&self) -> Option<u64> {
        match self.key {
            Key::Id(id) => Some(id),
            Key::Other(_) => None,
        }
    }

    /// Whether every use of it is only a number that may be an id.
    pub fn is_possible(&self) -> bool {
        !self.added && !self.uses.is_empty() && self.uses.iter().all(|found| found.possible)
    }

    /// The kind of pack asset its file becomes, or why it becomes none.
    pub fn packed(&self) -> Option<Result<Kind, String>> {
        let Status::Supplied(file) = &self.status else {
            return None;
        };
        let can_be = file.file_type.kinds();
        if !can_be.is_empty()
            && !self.kinds.is_empty()
            && !can_be.iter().any(|kind| self.kinds.contains(kind))
        {
            return Some(Err(format!(
                "it is used as {}, and the file is a {}",
                self.kinds_text(),
                file.file_type
            )));
        }
        Some(file.packed.clone())
    }

    /// What it is, in words: `image`, or `image or mesh` where its uses differ.
    pub fn kinds_text(&self) -> String {
        if self.kinds.is_empty() {
            return "asset of a kind not told".to_owned();
        }
        let kinds: Vec<String> = self.kinds.iter().map(AssetKind::to_string).collect();
        kinds.join(" or ")
    }

    /// Where it is used, in words.
    pub fn uses_text(&self) -> String {
        let uses: Vec<String> = self.uses.iter().map(Use::to_string).collect();
        self.uses_with(&uses.join(", "))
    }

    /// Where it is used, given its uses in words.
    pub fn uses_with(&self, uses: &str) -> String {
        match (self.added, uses) {
            (true, "") => "added by hand".to_owned(),
            (true, uses) => format!("added by hand; used by {uses}"),
            (false, "") => "no place names it".to_owned(),
            (false, uses) => format!("used by {uses}"),
        }
    }
}

impl fmt::Display for Asset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let possible = if self.is_possible() { "possible " } else { "" };
        write!(
            f,
            "{} ({possible}{}; {}): ",
            self.key,
            self.kinds_text(),
            self.uses_text()
        )?;
        match &self.status {
            Status::Ours(id) => write!(f, "our own {id} stands for it"),
            Status::SetAside(why) => write!(f, "not packed: {why}"),
            Status::Missing => write!(f, "MISSING: the project has no file for it"),
            Status::Skipped => write!(f, "left out: the project says it is not an asset"),
            Status::NoFile(why) => write!(f, "MISSING: {why}"),
            Status::Clash(names) => write!(f, "several files: {}. Keep one", names.join(", ")),
            Status::Supplied(file) => match self.packed() {
                Some(Err(why)) => {
                    write!(f, "{} ({}) NOT USED: {why}", file.name(), file.file_type)
                }
                _ => write!(f, "{} ({})", file.name(), file.file_type),
            },
        }
    }
}

/// Every asset the places name, every one the project adds and every file the folder
/// holds, each once: those by id in the ids' order, then the others.
pub fn list<'u>(
    project: &Project,
    uses: impl IntoIterator<Item = &'u Use>,
    files: &Files,
) -> Vec<Asset> {
    let mut found: BTreeMap<Key, Vec<Use>> = BTreeMap::new();
    for used in uses {
        let key = match references::asset_id(&used.reference) {
            Some(id) => Key::Id(id),
            None => Key::Other(used.reference.trim().to_owned()),
        };
        found.entry(key).or_default().push(used.clone());
    }
    for &id in files.by_id.keys().chain(&project.extra_ids) {
        found.entry(Key::Id(id)).or_default();
    }
    found
        .into_iter()
        .map(|(key, uses)| {
            let id = match key {
                Key::Id(id) => Some(id),
                Key::Other(_) => None,
            };
            let mut asset = Asset {
                status: status(&key, files),
                kinds: uses.iter().filter_map(|used| used.kind).collect(),
                added: id.is_some_and(|id| project.extra_ids.contains(&id)),
                key,
                uses,
            };
            let skipped = id.is_some_and(|id| project.skipped_ids.contains(&id));
            if skipped && asset.status == Status::Missing && asset.is_possible() {
                asset.status = Status::Skipped;
            }
            asset
        })
        .collect()
}

fn status(key: &Key, files: &Files) -> Status {
    match (references::resolve(&key.to_string()), key) {
        (Resolution::Replaced(id), _) => Status::Ours(id),
        (Resolution::NotNeeded(why), _) => Status::SetAside(why),
        (Resolution::Unresolved, Key::Other(reference)) => {
            let lower = reference.to_ascii_lowercase();
            Status::NoFile(if lower.starts_with("rbxasset://") {
                "it is a file Studio ships, which no original of the engine's stands for"
            } else if lower.starts_with("rbxthumb://") {
                "it is a thumbnail, which is made on request and has no file"
            } else {
                "it names no asset id, so no file can be named for it"
            })
        }
        (Resolution::Unresolved, Key::Id(id)) => match files.by_id.get(id).map(Vec::as_slice) {
            None | Some([]) => Status::Missing,
            Some([file]) => Status::Supplied(file.clone()),
            Some(several) => Status::Clash(several.iter().map(AssetFile::name).collect()),
        },
    }
}

/// A project's assets: what its places name, by their reports in the project's order,
/// and what its folder holds. With several places, each use says which it is in.
pub fn of_project(
    project: &Project,
    places: &[PlaceReport],
    seen: &mut Seen,
) -> Result<(Vec<Asset>, Files), String> {
    let files = Files::read(&project.assets_folder(), seen)?;
    Ok((list(project, &uses(project, places), &files), files))
}

/// Every use of an asset in a project's places, by their reports in the project's
/// order.
pub fn uses(project: &Project, places: &[PlaceReport]) -> Vec<Use> {
    let several = places.len() > 1;
    project
        .places
        .iter()
        .zip(places)
        .flat_map(|(entry, report)| {
            report.uses.iter().map(move |used| {
                let mut used = used.clone();
                used.place = several.then_some(entry.id);
                used
            })
        })
        .collect()
}

/// Every line that makes an id that cannot be told, in a project's places, each saying
/// which place it is in when there are several.
pub fn made(project: &Project, places: &[PlaceReport]) -> Vec<MadeId> {
    of_each(
        project,
        places,
        |report| &report.made,
        |place, made| MadeId {
            at: format!("{place}{}", made.at),
            ..made.clone()
        },
    )
}

/// Every number not taken for an id in a project's places, with where it is and why.
pub fn refused(project: &Project, places: &[PlaceReport]) -> Vec<String> {
    of_each(
        project,
        places,
        |report| &report.refused,
        |place, refused| format!("{place}{refused}"),
    )
}

fn of_each<T>(
    project: &Project,
    places: &[PlaceReport],
    of: impl Fn(&PlaceReport) -> &Vec<T>,
    say: impl Fn(&str, &T) -> T,
) -> Vec<T> {
    let mut all = Vec::new();
    for (entry, report) in project.places.iter().zip(places) {
        let place = match places.len() {
            1 => String::new(),
            _ => format!("place {}: ", entry.id),
        };
        all.extend(of(report).iter().map(|one| say(&place, one)));
    }
    all
}

/// The content id a supplied asset has in the packs.
pub fn content_id(id: u64) -> String {
    format!("placewright://assets/{id}")
}

/// Adds every supplied file the engine can use to the packs, under each way the places
/// write its reference, and has each default stand for every way it is written. An
/// asset with several files stops the build.
pub fn pack(builder: &mut PackBuilder, assets: &[Asset]) -> Result<(), String> {
    for asset in assets {
        let ours = match &asset.status {
            Status::Clash(names) => {
                return Err(format!(
                    "the assets folder has several files for {}: {}. Keep one",
                    asset.key,
                    names.join(", ")
                ))
            }
            Status::Ours(ours) => (*ours).to_owned(),
            Status::Supplied(file) => {
                let (Some(id), Some(Ok(kind))) = (asset.id(), asset.packed()) else {
                    continue;
                };
                let bytes = std::fs::read(&file.path).map_err(|error| {
                    format!(
                        "cannot read the asset file {}: {error}",
                        file.path.display()
                    )
                })?;
                let ours = content_id(id);
                builder.add(&ours, kind, bytes);
                builder.alias(&asset.key.to_string(), &ours);
                ours
            }
            _ => continue,
        };
        for used in &asset.uses {
            // A pack's index is lines: a reference with space round it cannot be in one.
            if used.reference.trim() == used.reference {
                builder.alias(&used.reference, &ours);
            }
        }
    }
    Ok(())
}

/// What the developer must know of the assets after a build: one line for each that is
/// missing or whose file is not used, and how many of the project's own went in.
pub fn report(assets: &[Asset]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut packed = 0;
    for asset in assets {
        let used = asset.packed();
        match (&asset.status, used) {
            (_, Some(Ok(_))) => packed += 1,
            (_, Some(Err(_))) => lines.push(format!("not used: {asset}")),
            (Status::Missing | Status::NoFile(_), _) => {
                lines.push(format!("unresolved: {asset}"));
            }
            _ => {}
        }
    }
    if packed > 0 {
        lines.push(format!("assets: {packed} of the project's own in the pack"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_type_is_told_from_its_contents() {
        for (bytes, file_type) in [
            (&b"\x89PNG\r\n\x1a\n...."[..], FileType::Png),
            (b"\xff\xd8\xff\xe0", FileType::Jpeg),
            (b"RIFF\0\0\0\0WAVEfmt ", FileType::Wav),
            (b"RIFF\0\0\0\0WEBPVP8 ", FileType::Webp),
            (b"OggS\0", FileType::Ogg),
            (b"ID3\x04", FileType::Mp3),
            (b"\xff\xfb\x90\x00", FileType::Mp3),
            (b"version 2.00\n", FileType::Mesh),
            (b"<roblox>\n<", FileType::TexturePack),
            (b"<roblox!\x89\xff", FileType::Model),
            (b"\n<!DOCTYPE html><p>", FileType::Page),
            (b"hello", FileType::Unknown),
            (b"", FileType::Unknown),
            (b"\xff", FileType::Unknown),
        ] {
            assert_eq!(FileType::of(bytes), file_type, "{bytes:?}");
        }
    }

    #[test]
    fn a_file_is_named_for_an_id_by_its_digits_alone() {
        for (name, id) in [
            ("123.png", Some(123)),
            ("123", Some(123)),
            ("123.PNG", Some(123)),
            ("0.png", None),
            ("logo.png", None),
            ("123a.png", None),
            ("123.png.replaced", None),
            ("123.replaced", None),
            (".123.part", None),
            ("99999999999999999999999.png", None),
        ] {
            assert_eq!(id_of_file(Path::new(name)), id, "{name}");
        }
    }
}
