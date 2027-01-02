//! The assets a project's places name, and the files the developer supplies for them.
//!
//! The files are kept in one folder beside the project file, `assets` unless
//! `assets.folder` says otherwise, each named for its asset's id: `123456.png`,
//! `123456.ogg`, `123456`. A reference that names no id has its file in a folder there
//! named for its scheme, as `rbxasset/textures/Star.png`: see
//! [`placewright_pack::ids::file_of`]. Every other file, in a folder there or in none, is
//! named by its path: `asset://images/door.png` is `images/door.png`. The folder is the whole
//! record: the same folder builds the same game on any machine. A file's type is read from
//! its contents, not its name.
//!
//! A file that was uploaded to Roblox is also found by the ids it was given there, which
//! [the record of uploads](placewright_native::asset_lock) keeps.
//!
//! What a file itself names, as a model names its images, is of the project's assets too.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use placewright_core::value::asset::{project_path, reference_to_path, references_to, wrong_path};
use placewright_core::ClassDb;
pub use placewright_native::asset_folder::id_of_file;
use placewright_native::asset_folder::{self, is_kept_for_others, is_set_aside, store, Paths};
use placewright_native::asset_lock::{self, Lock};
use placewright_native::details;
use placewright_pack::ids::{self as content_ids, Thumbnail};
pub use placewright_pack::FileType;
use placewright_pack::{Kind, PackBuilder};
use placewright_place::{ModelFile, StandsFor};

use crate::asset_refs::defaults;
use crate::asset_refs::ids::{self, Sure};
use crate::asset_refs::references::{self, AssetKind, Resolution};
use crate::asset_refs::videos::{self, Conversion, Programs};
use crate::bake::Wants;
use crate::project::{Avatar, Project, FILE_NAME};
use crate::report::{self, MadeId, PlaceReport, Use};
use crate::room::{self, Room};

/// The kinds of asset a file of a type can be; empty when that is not known.
fn kinds_of(file_type: FileType) -> &'static [AssetKind] {
    match file_type {
        FileType::Png
        | FileType::Jpeg
        | FileType::Gif
        | FileType::Bmp
        | FileType::Tga
        | FileType::Webp
        | FileType::Texture => &[AssetKind::Image, AssetKind::Clothing],
        FileType::Wav | FileType::Ogg | FileType::Mp3 | FileType::Flac => &[AssetKind::Sound],
        FileType::Mesh => &[AssetKind::Mesh],
        FileType::Fbx | FileType::Gltf => &[AssetKind::Mesh, AssetKind::Model],
        // What one can be used as is told from what it holds.
        FileType::Model => &[],
        FileType::Font | FileType::FontFamily => &[AssetKind::Font],
        FileType::Video | FileType::Mp4 | FileType::OtherVideo => &[AssetKind::Video],
        FileType::TexturePack | FileType::Page | FileType::Unknown => &[],
    }
}

/// A file in the assets folder that is named for an asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetFile {
    pub path: PathBuf,
    pub file_type: FileType,
    pub size: u64,
    /// The kind of pack asset it becomes, or why it becomes none: the engine does not
    /// read its type, or the file is damaged.
    pub packed: Result<Kind, String>,
    /// The assets the file itself names: those of a model's parts and scripts, those its
    /// unions are made of, the font files of a font family.
    pub uses: Vec<Use>,
    /// Where a script of a model makes an id that cannot be told.
    pub made: Vec<MadeId>,
    /// The numbers in a model's scripts not taken for ids.
    pub refused: Vec<String>,
    /// What a model file is beside a model.
    pub model: AsModel,
    /// How a video the engine does not play as it is becomes one it does.
    pub conversion: Option<Conversion>,
}

/// What a model file can be used as beside a model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AsModel {
    /// An animation is at its top, and there is no model round it.
    is_animation: bool,
    /// There is an animation somewhere in it.
    has_animation: bool,
    /// The image its decal or its clothing shows, which stands for it where an image is
    /// wanted.
    image: Option<String>,
    /// The animation its `Animation` plays, which stands for it where one is wanted.
    animation: Option<String>,
}

impl AssetFile {
    fn read(path: &Path) -> Result<AssetFile, String> {
        let bytes = read_bytes(path)?;
        let file_type = FileType::of(&bytes);
        let mut file = AssetFile {
            path: path.to_owned(),
            file_type,
            size: bytes.len() as u64,
            packed: file_type.packed_as().map_err(str::to_owned),
            uses: Vec::new(),
            made: Vec::new(),
            refused: Vec::new(),
            model: AsModel::default(),
            conversion: None,
        };
        if file_type.is_video() {
            let plays = match file_type {
                FileType::Video => placewright_video::check(bytes.clone()),
                FileType::Mp4 => Err("the engine does not play MP4 or MOV".to_owned()),
                _ => Err("the engine does not play its type".to_owned()),
            };
            file.packed = Ok(Kind::Video);
            file.conversion = plays.err().map(|why| Conversion::of(&bytes, why));
            return Ok(file);
        }
        if let Ok(kind) = file.packed {
            if let Err(why) = file.look_in(kind, &bytes) {
                file.packed = Err(format!("the file cannot be read: {why}"));
            }
        }
        Ok(file)
    }

    /// What the file is called where it uses another: its reference, or its name.
    fn called(&self) -> String {
        let folder = self.path.parent().map(file_name).unwrap_or_default();
        if [details::OUTFITS, details::USERS].contains(&folder.as_str()) {
            return format!("{folder}/{}", self.name());
        }
        match id_of_file(&self.path) {
            Some(id) => references::reference_to(id),
            None => self.name(),
        }
    }

    /// Reads the file as the kind of asset it is packed as, and notes what it names.
    fn look_in(&mut self, kind: Kind, bytes: &[u8]) -> Result<(), String> {
        if self.file_type == FileType::Model {
            return self.look_in_model(bytes);
        }
        let (_, bytes) = placewright_place::supply(bytes)?;
        match kind {
            Kind::Sound => placewright_sound::read(&bytes).map(drop),
            Kind::Mesh => placewright_mesh::read(&bytes)
                .map(drop)
                .map_err(|why| why.to_string()),
            Kind::Image => placewright_pack::image::decode(&bytes).map(drop),
            _ if self.file_type == FileType::FontFamily => {
                let at = format!("the font family {}", self.called());
                let faces = placewright_place::family_faces(&read_bytes(&self.path)?)?;
                let named = faces.into_iter().map(|face| face.file);
                self.uses = named
                    .filter(|reference| references::is_reference(reference))
                    .map(|reference| Use::at(reference, at.clone(), Some(AssetKind::Font)))
                    .collect();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn look_in_model(&mut self, bytes: &[u8]) -> Result<(), String> {
        thread_local! {
            static CLASSES: Rc<ClassDb> = Rc::new(placewright_classdata::class_db());
        }
        let model = CLASSES.with(|classes| ModelFile::open(bytes, classes));
        let model = model.map_err(|why| why.to_string())?;
        let text = |found| match found {
            StandsFor::Image(of) | StandsFor::Animation(of) => of.to_string(),
        };
        self.model = AsModel {
            is_animation: model.is_animation(),
            has_animation: model.has_animation(),
            image: model.stands_for(true).map(text),
            animation: model.stands_for(false).map(text),
        };
        let called = format!("the model {}", self.called());
        let within = report::uses_of_model(&model, &called);
        (self.uses, self.made, self.refused) = within;
        let needed = placewright_place::needed_by_unions(bytes);
        for (names, kind) in [
            (needed.parts, AssetKind::Union),
            (needed.meshes, AssetKind::Mesh),
        ] {
            for name in names {
                let same = |used: &Use| used.reference == name && used.kind == Some(kind);
                if !self.uses.iter().any(same) {
                    self.uses.push(Use::at(name, called.clone(), Some(kind)));
                }
            }
        }
        if self.model.is_animation {
            self.packed = Ok(Kind::Animation);
        }
        Ok(())
    }

    /// What a video the engine does not play as it is becomes, in words that follow its
    /// name and type. Empty for any other file.
    pub fn becomes(&self) -> &'static str {
        match &self.conversion {
            None => "",
            Some(Conversion { made: None, .. }) => ": a build converts it to WebM with ffmpeg",
            Some(_) => ": converted to WebM",
        }
    }

    /// The file's name.
    pub fn name(&self) -> String {
        file_name(&self.path)
    }
}

/// Reads files, several at once, as a folder may hold thousands and each is read whole
/// to tell what it is, but no more than there is [room](Room) for; `said` is told how many
/// are read, and of how many, as they are.
fn read_all(
    paths: &[&Path],
    at_once: Option<usize>,
    said: &mut dyn FnMut(usize, usize),
) -> HashMap<PathBuf, Result<AssetFile, String>> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = at_once.map_or(threads, |most| most.clamp(1, threads));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let room = &Room::new(room::MOST);
    let (send, results) = std::sync::mpsc::channel();
    let mut read = HashMap::new();
    std::thread::scope(|scope| {
        for _ in 0..threads.min(paths.len()) {
            let (send, next) = (send.clone(), &next);
            scope.spawn(move || {
                while let Some(path) =
                    paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let part = room.take(needed(path));
                    let file = AssetFile::read(path);
                    drop(part);
                    let _ = send.send((path.to_path_buf(), file));
                }
            });
        }
        drop(send);
        for (path, file) in results {
            said(read.len(), paths.len());
            read.insert(path, file);
        }
    });
    read
}

/// How much of a file's start tells what it is and how large an image it holds.
const HEAD: u64 = 64 * 1024;

/// About how much memory reading a file takes. One that cannot be read takes none.
fn needed(path: &Path) -> u64 {
    let look = || {
        let file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        let mut head = Vec::new();
        file.take(HEAD).read_to_end(&mut head)?;
        std::io::Result::Ok(room::needed(&head, len).saturating_add(len))
    };
    look().unwrap_or(0)
}

fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path)
        .map_err(|error| format!("cannot read the asset file {}: {error}", path.display()))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What each file held when it was last read, by its size and time, so that looking at
/// the folder again reads only what is new.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    files: HashMap<PathBuf, (u64, Option<SystemTime>, AssetFile)>,
    programs: Programs,
    /// How many files are read at a time, where it is not as many as the machine can.
    at_once: Option<usize>,
}

impl Seen {
    /// One that has at most so many files read at a time, for who has a window to draw
    /// meanwhile.
    pub fn reading_at_once(most: usize) -> Seen {
        Seen {
            at_once: Some(most),
            ..Seen::default()
        }
    }

    /// Has the files of an asset read again, however little they seem to have changed.
    pub fn forget(&mut self, id: u64) {
        self.files.retain(|path, _| id_of_file(path) != Some(id));
    }

    /// Has a file read again.
    pub fn forget_file(&mut self, file: &Path) {
        self.files.remove(file);
    }

    /// Reads every file of an assets folder, which a folder of thousands takes seconds
    /// for, saying how many are read and how many there are as it goes: looking at the
    /// folder with what this gives reads none of them again. A file that cannot be read
    /// stops it, and is told of when the folder is looked at.
    pub fn of_folder(folder: &Path, said: &mut dyn FnMut(usize, usize)) -> Seen {
        let mut seen = Seen::default();
        let _ = Files::read_with(folder, &mut seen, said);
        seen
    }

    /// Takes what another has read as read.
    pub fn take(&mut self, other: Seen) {
        self.files.extend(other.files);
    }
}

/// What the assets folder holds.
#[derive(Clone, Debug, Default)]
pub struct Files {
    /// The files for each asset id. More than one is a mistake to put right.
    pub by_id: BTreeMap<u64, Vec<AssetFile>>,
    /// The files for each reference that names no id, by [`file_key`], each with the
    /// reference its place in the folder gives it.
    pub by_name: BTreeMap<String, Vec<(String, AssetFile)>>,
    /// The files named by their paths, each by its path in the folder. One named for an id
    /// is not among them, though its path names it too.
    pub by_path: BTreeMap<String, AssetFile>,
    /// The files of [`by_path`](Self::by_path) that were uploaded, by each id they were
    /// given: one a file is named for is left out.
    pub uploaded: BTreeMap<u64, String>,
    /// The files that say how an outfit or a user looks. What they name is the game's too.
    pub looks: Vec<AssetFile>,
    /// The names of files that no asset can be: of a type that is none, or named for nothing
    /// in a folder whose files stand for references.
    pub unnamed: Vec<String>,
    /// What [`asset_folder::by_path`] found.
    paths: Paths,
}

impl Files {
    /// Looks at a project's folder, and at whether its videos can be converted: one that
    /// cannot be is of no use, and says why.
    pub fn of(project: &Project, seen: &mut Seen) -> Result<Files, String> {
        let mut files = Files::read(&project.assets_folder(), seen)?;
        files.take_ids(&Lock::read(&asset_lock::beside(&project.path))?);
        for (file, mut conversion) in files.waiting() {
            conversion.look(project);
            if conversion.made.is_none() {
                if let Err(trouble) = seen.programs.ready(project) {
                    file.packed = Err(videos::cannot(&file.path, &conversion, &trouble));
                }
            }
            file.conversion = Some(conversion);
        }
        Ok(files)
    }

    /// Has the files found by the ids they were uploaded under.
    fn take_ids(&mut self, lock: &Lock) {
        for (id, file) in lock.ids() {
            if self.by_path.contains_key(file) && !self.by_id.contains_key(&id) {
                self.uploaded.entry(id).or_insert_with(|| file.to_owned());
            }
        }
    }

    /// Every file of the folder that has a path, those named for ids too.
    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// What the developer should know of how the files are named: those no reference can
    /// name, and those only the case of their names tells apart.
    pub fn notes(&self) -> Vec<String> {
        let wrong = self.paths.wrong.iter();
        let wrong =
            wrong.map(|(name, why)| format!("the asset file `{name}` cannot be used: {why}"));
        let alike = self.paths.alike().into_iter().map(|names| {
            format!(
                "the asset files `{}` differ by their case alone, which Windows and macOS cannot \
                 keep apart",
                names.join("` and `")
            )
        });
        wrong.chain(alike).collect()
    }

    /// How many videos a build has yet to convert.
    pub fn unconverted(&mut self) -> usize {
        self.waiting().count()
    }

    /// Converts the videos that have to be, saying each before it is begun. One that cannot
    /// be converted is of no use, and says why.
    pub fn convert(&mut self, project: &Project, seen: &mut Seen, say: &mut dyn FnMut(&str)) {
        for (file, mut conversion) in self.waiting() {
            say(&format!("converting the video {} with ffmpeg", file.name()));
            let kept = conversion.kept_at(project);
            let made = seen
                .programs
                .ready(project)
                .and_then(|program| videos::convert(&program, &file.path, &kept));
            match made {
                Ok(()) => conversion.made = Some(kept),
                Err(trouble) => {
                    file.packed = Err(videos::cannot(&file.path, &conversion, &trouble));
                }
            }
            file.conversion = Some(conversion);
        }
    }

    /// The videos with no result yet that are of use, each with a copy of how it is to be
    /// converted.
    fn waiting(&mut self) -> impl Iterator<Item = (&mut AssetFile, Conversion)> {
        let named = self.by_name.values_mut().flatten().map(|(_, file)| file);
        let all = self.by_id.values_mut().flatten().chain(named);
        let all = all.chain(self.by_path.values_mut());
        all.filter(|file| file.packed.is_ok()).filter_map(|file| {
            let conversion = file.conversion.clone()?;
            conversion.made.is_none().then_some((file, conversion))
        })
    }

    /// Looks at the folder. One that is not there holds nothing.
    pub fn read(folder: &Path, seen: &mut Seen) -> Result<Files, String> {
        Files::read_with(folder, seen, &mut |_, _| {})
    }

    /// [`Files::read`], saying how many files are looked at, and of how many, as it goes.
    fn read_with(
        folder: &Path,
        seen: &mut Seen,
        said: &mut dyn FnMut(usize, usize),
    ) -> Result<Files, String> {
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
        for named in content_ids::NAMED_FOLDERS {
            files_under(&folder.join(named), &mut paths).map_err(failed)?;
        }
        for looks in [details::OUTFITS, details::USERS] {
            files_under(&folder.join(looks), &mut paths).map_err(failed)?;
        }
        files.paths = asset_folder::by_path(folder);
        for (name, path) in &files.paths.files {
            if name.contains('/') {
                let meta = std::fs::metadata(path).map_err(failed)?;
                paths.push((path.clone(), meta.len(), meta.modified().ok()));
            }
        }
        paths.sort();
        let named = |path: &Path| {
            let name = within(folder, path);
            let of_look = [details::OUTFITS, details::USERS]
                .iter()
                .any(|looks| name.starts_with(&format!("{looks}/")));
            let id = id_of_file(path).filter(|_| of_look || !name.contains('/'));
            let reference = content_ids::reference_of(&name).filter(|_| !is_set_aside(path));
            id.is_some() || reference.is_some() || files.paths.files.contains_key(&name)
        };
        let new: Vec<&Path> = paths
            .iter()
            .filter(|(path, size, time)| match seen.files.get(path) {
                Some((s, t, _)) => !(s == size && t == time && t.is_some()),
                None => true,
            })
            .map(|(path, ..)| path.as_path())
            .filter(|path| named(path))
            .collect();
        let mut read = read_all(&new, seen.at_once, said);
        for (path, size, time) in paths {
            let name = within(folder, &path);
            let of_look = [details::OUTFITS, details::USERS]
                .iter()
                .any(|looks| name.starts_with(&format!("{looks}/")));
            let id = id_of_file(&path).filter(|_| of_look || !name.contains('/'));
            let set_aside = is_set_aside(&path);
            let reference = content_ids::reference_of(&name).filter(|_| !set_aside);
            let has_path = files.paths.files.contains_key(&name);
            if id.is_none() && reference.is_none() && !has_path {
                let wrong = files.paths.wrong.iter().any(|(wrong, _)| *wrong == name);
                if !set_aside && !wrong && !file_name(&path).starts_with('.') {
                    files.unnamed.push(name);
                }
                continue;
            }
            let file = match (read.remove(&path), seen.files.get(&path)) {
                (Some(file), _) => file?,
                (None, Some((_, _, file))) => file.clone(),
                (None, None) => AssetFile::read(&path)?,
            };
            seen.files.insert(path, (size, time, file.clone()));
            if of_look {
                files.looks.push(file);
            } else if let Some(id) = id {
                files.by_id.entry(id).or_default().push(file);
            } else if let Some(reference) = reference {
                if let Some(key) = file_key(&reference) {
                    let all = files.by_name.entry(key).or_default();
                    all.push((reference, file));
                }
            } else {
                if kinds_of(file.file_type).is_empty() && file.file_type != FileType::Model {
                    files.unnamed.push(name.clone());
                }
                files.by_path.insert(name, file);
            }
        }
        files.pass_over_originals();
        Ok(files)
    }

    /// Leaves out each MP4 or MOV with a WebM of its name beside it: the WebM is what the
    /// game plays, and the other is kept for Roblox, which takes no WebM.
    fn pass_over_originals(&mut self) {
        let webm_of = |name: &str| {
            let webm = Path::new(name).with_extension("webm");
            let webm = webm.to_string_lossy().replace('\\', "/");
            (webm != name && self.by_path.contains_key(&webm)).then_some(webm)
        };
        let originals = self
            .by_path
            .iter()
            .filter(|(_, file)| file.conversion.is_some());
        let originals: Vec<_> = originals
            .filter_map(|(name, _)| Some((name.clone(), webm_of(name)?)))
            .collect();
        for (name, webm) in originals {
            if let Some(file) = self.by_path.get_mut(&name) {
                file.conversion = None;
                file.packed = Err(format!(
                    "the game plays the WebM beside it: name that, {}",
                    reference_to_path(&webm)
                ));
            }
        }
    }

    /// Every file that is named for an asset, or says how somebody looks.
    fn all(&self) -> impl Iterator<Item = &AssetFile> {
        let named = self.by_name.values().flatten().map(|(_, file)| file);
        self.by_id
            .values()
            .flatten()
            .chain(named)
            .chain(self.by_path.values())
            .chain(&self.looks)
    }

    /// The bytes of the file for the asset a reference names, if there is one.
    pub fn bytes_of(&self, reference: &str) -> Option<Vec<u8>> {
        let file = match key_of(reference, self) {
            Key::Id(id) => self.by_id.get(&id)?.first()?,
            Key::Other(reference) => self.by_path.get(project_path(&reference)?)?,
        };
        std::fs::read(&file.path).ok()
    }

    /// The id the file at a path is named for, if it is one of those.
    fn id_at(&self, path: &str) -> Option<u64> {
        let id = id_of_file(Path::new(path)).filter(|_| !path.contains('/'))?;
        self.paths.files.contains_key(path).then_some(id)
    }

    /// The ids the file at a path was uploaded under.
    fn ids_of<'f>(&'f self, path: &'f str) -> impl Iterator<Item = u64> + 'f {
        let all = self.uploaded.iter().filter(move |(_, file)| *file == path);
        all.map(|(id, _)| *id)
    }

    /// Where the scripts of the folder's models make ids that cannot be told.
    pub fn made(&self) -> Vec<MadeId> {
        self.all().flat_map(|file| file.made.clone()).collect()
    }

    /// The numbers in the scripts of the folder's models not taken for ids.
    pub fn refused(&self) -> Vec<String> {
        self.all().flat_map(|file| file.refused.clone()).collect()
    }
}

/// What two references that one file stands for have in common. `None` for a reference no
/// file can be named for but by an id.
fn file_key(reference: &str) -> Option<String> {
    Some(content_ids::file_of(reference)?.to_lowercase())
}

/// A file's path in a folder, with `/` between its parts.
fn within(folder: &Path, path: &Path) -> String {
    let inner = path.strip_prefix(folder).unwrap_or(path);
    let parts: Vec<_> = inner.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

type Found = Vec<(PathBuf, u64, Option<SystemTime>)>;

/// The files of a folder and of those in it. One that is not there has none.
fn files_under(folder: &Path, found: &mut Found) -> std::io::Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for item in std::fs::read_dir(folder)? {
        let path = item?.path();
        let meta = std::fs::metadata(&path)?;
        if meta.is_dir() {
            files_under(&path, found)?;
        } else {
            found.push((path, meta.len(), meta.modified().ok()));
        }
    }
    Ok(())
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

/// Copies a file the developer chose into the folder as the one that stands for a
/// reference that names no id.
pub fn attach_named(folder: &Path, reference: &str, file: &Path) -> Result<PathBuf, String> {
    let Some(place) = content_ids::file_of(reference) else {
        return Err(format!("no file can be named for {reference}"));
    };
    let bytes =
        std::fs::read(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    if bytes.is_empty() {
        return Err(format!("{} is empty", file.display()));
    }
    let path = folder.join(&place);
    let (Some(parent), Some(stem)) = (path.parent(), path.file_name()) else {
        return Err(format!("no file can be named for {reference}"));
    };
    let extension = file.extension().and_then(|extension| extension.to_str());
    let same = |old: &Path| {
        let set_aside = is_set_aside(old);
        let of = content_ids::reference_of(&within(folder, old));
        !set_aside && of.and_then(|of| file_key(&of)) == file_key(reference)
    };
    asset_folder::store_as(parent, &stem.to_string_lossy(), &bytes, extension, &same)
}

/// The folder a file that is added goes in, by what it is. `None` for one no asset can be.
fn folder_for(file_type: FileType) -> Option<&'static str> {
    Some(match kinds_of(file_type).first() {
        Some(AssetKind::Image) => "images",
        Some(AssetKind::Sound) => "sounds",
        Some(AssetKind::Mesh) => "meshes",
        Some(AssetKind::Font) => "fonts",
        Some(AssetKind::Video) => "videos",
        _ if file_type == FileType::Model => "models",
        _ => return None,
    })
}

/// A file's name with what no path of an asset may hold taken out.
fn fit_name(name: &str) -> String {
    let letter = |letter: char| match letter {
        ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\\' | '/' => '-',
        letter if letter.is_control() => '-',
        letter => letter,
    };
    let name: String = name.chars().map(letter).collect();
    let (stem, ending) = name.rsplit_once('.').unwrap_or((&name, ""));
    let stem = stem.trim_matches(['.', ' ']);
    let fit = |stem: &str| match ending {
        "" => stem.to_owned(),
        ending => format!("{stem}.{}", ending.trim()),
    };
    match wrong_path(&fit(stem)) {
        None => fit(stem),
        // A name that Windows keeps for a device, or none at all.
        Some(_) => fit(format!("asset {stem}").trim_end()),
    }
}

/// Copies a file the developer chose into the assets folder, to be named by its path, which
/// this gives: `images/door.png`. One that is in the folder already stays where it is, one
/// that holds what a file of its name there does is not copied again, and no file is ever
/// written over.
pub fn add(folder: &Path, file: &Path) -> Result<String, String> {
    let paths = asset_folder::by_path(folder);
    let whole = |path: &Path| path.canonicalize().ok();
    if let (Some(inner), Some(outer)) = (whole(file), whole(folder)) {
        if inner.starts_with(&outer) {
            let path = within(&outer, &inner);
            return match paths.files.contains_key(&path) {
                true => Ok(path),
                false => Err(format!(
                    "{} is in the assets folder already, where nothing can name it by its path",
                    file.display()
                )),
            };
        }
    }
    let bytes = read_bytes(file)?;
    let Some(kind) = folder_for(FileType::of(&bytes)) else {
        return Err(format!(
            "{} is a {}, which no asset can be",
            file.display(),
            FileType::of(&bytes)
        ));
    };
    let name = fit_name(&file_name(file));
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) => (stem, format!(".{ending}")),
        None => (name.as_str(), String::new()),
    };
    for n in 1.. {
        let path = match n {
            1 => format!("{kind}/{stem}{ending}"),
            n => format!("{kind}/{stem} {n}{ending}"),
        };
        let taken = match paths.files.contains_key(&path) {
            true => Some(path.as_str()),
            false => paths.in_other_case(&path),
        };
        match taken.and_then(|taken| paths.files.get_key_value(taken)) {
            Some((taken, old)) if std::fs::read(old).is_ok_and(|old| old == bytes) => {
                return Ok(taken.clone());
            }
            Some(_) => {}
            None => {
                let to = path
                    .split('/')
                    .fold(folder.to_owned(), |at, part| at.join(part));
                if to.exists() {
                    // Something that has no path is called so, such as a link.
                    continue;
                }
                placewright_project::write_whole(&to, &bytes).map_err(|why| why.to_string())?;
                return Ok(path);
            }
        }
    }
    unreachable!("some number is free")
}

/// What an asset is known by.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Id(u64),
    /// A reference that names no id.
    Other(String),
}

impl Key {
    pub fn id(&self) -> Option<u64> {
        match self {
            Key::Id(id) => Some(*id),
            Key::Other(_) => None,
        }
    }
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
    Supplied(Box<AssetFile>),
    /// The project has several files for it, by name: one must go.
    Clash(Vec<String>),
    /// The project has no file for it.
    Missing,
    /// The project has no file for it, and says it is not an asset: it was only possible.
    Skipped,
    /// It names no asset id and there is no file for it: what file would stand for it, or
    /// why none can.
    NoFile(String),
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
    /// The ids it was uploaded under, for a file named by its path.
    pub uploaded: Vec<u64>,
    pub status: Status,
}

impl Asset {
    pub fn id(&self) -> Option<u64> {
        self.key.id()
    }

    /// Its path in the assets folder, where it is named by that.
    pub fn path(&self) -> Option<&str> {
        match &self.key {
            Key::Id(_) => None,
            Key::Other(reference) => project_path(reference),
        }
    }

    /// Whether every use of it is only a number that may be an id.
    pub fn is_possible(&self) -> bool {
        !self.added && !self.uses.is_empty() && self.uses.iter().all(|found| found.possible)
    }

    /// The kind of pack asset its file becomes, or why it becomes none. `None` is one with
    /// no file, or whose file a union is made of, which goes in the pack as a mesh.
    pub fn packed(&self) -> Option<Result<Kind, String>> {
        let Status::Supplied(file) = &self.status else {
            return None;
        };
        if file.file_type == FileType::Model && file.packed.is_ok() {
            return self
                .of_model(&file.model)
                .map(|made| made.map(|made| made.kind()))
                .transpose();
        }
        let can_be = kinds_of(file.file_type);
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

    /// What a model file goes into the pack as, by what the asset is used as and what the
    /// file holds. `None` for one only unions are made of.
    fn of_model<'a>(&self, holds: &'a AsModel) -> Result<Option<Made<'a>>, String> {
        let used = |kind| self.kinds.contains(&kind);
        let untold = self.kinds.is_empty();
        let as_image = untold || used(AssetKind::Image) || used(AssetKind::Clothing);
        let as_animation = untold || used(AssetKind::Animation);
        let animation = as_animation && holds.has_animation;
        let made = Made {
            // One that is an animation and nothing round it is no model unless it is
            // asked for as one.
            model: used(AssetKind::Model)
                || used(AssetKind::Module)
                || (untold && !holds.is_animation),
            animation,
            image: holds.image.as_deref().filter(|_| as_image),
            plays: holds
                .animation
                .as_deref()
                .filter(|_| as_animation && !animation),
        };
        let others = made.animation || made.image.is_some() || made.plays.is_some();
        if made.model && !others && self.path().is_some() && self.uploaded.is_empty() {
            return Err(
                "a model is loaded by its asset id, so its file has to be named for that"
                    .to_owned(),
            );
        }
        if made.model || others {
            return Ok(Some(made));
        }
        if used(AssetKind::Union) {
            return Ok(None);
        }
        let holds = if used(AssetKind::Animation) {
            ", which holds no animation"
        } else if as_image {
            ", which holds no decal and no clothing"
        } else {
            ""
        };
        let hint = match self.picture_of() {
            Some(place) => format!(". For a picture of it, give {place}.png in the assets folder"),
            None => String::new(),
        };
        Err(format!(
            "it is used as {}, and the file is a model file{holds}{hint}",
            self.kinds_text()
        ))
    }

    /// The file that would stand for a thumbnail of the asset, if one is used.
    fn picture_of(&self) -> Option<String> {
        let of = |used: &Use| {
            Thumbnail::read(&used.reference).and_then(|_| content_ids::file_of(&used.reference))
        };
        self.uses.iter().find_map(of)
    }

    /// Whether it is only the icon of something the game sells: what lacks it is no worse a
    /// game for it.
    pub fn is_sale_icon(&self) -> bool {
        let of_sale = |used: &Use| used.at.starts_with(SALE);
        !self.added && !self.uses.is_empty() && self.uses.iter().all(of_sale)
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

/// What a model file goes into a pack as: any of these together.
struct Made<'a> {
    model: bool,
    animation: bool,
    /// The image that stands for it.
    image: Option<&'a str>,
    /// The animation that stands for it.
    plays: Option<&'a str>,
}

impl Made<'_> {
    /// The kind to tell the developer of.
    fn kind(&self) -> Kind {
        if self.model {
            Kind::Model
        } else if self.animation || self.plays.is_some() {
            Kind::Animation
        } else {
            Kind::Image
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
            Status::Missing if self.is_sale_icon() => f.write_str(NO_ICON),
            Status::Missing => write!(f, "MISSING: the project has no file for it"),
            Status::Skipped => write!(f, "left out: the project says it is not an asset"),
            Status::NoFile(why) => write!(f, "MISSING: {why}"),
            Status::Clash(names) => write!(f, "several files: {}. Keep one", names.join(", ")),
            Status::Supplied(file) => match self.packed() {
                Some(Err(why)) => {
                    write!(f, "{} ({}) NOT USED: {why}", file.name(), file.file_type)
                }
                _ => write!(f, "{} ({}){}", file.name(), file.file_type, file.becomes()),
            },
        }
    }
}

/// What the asset a reference names is kept under in the list. A thumbnail of an asset is
/// that asset, unless it has a file of its own.
fn key_of(reference: &str, files: &Files) -> Key {
    let of_id = |id| match files.uploaded.get(&id) {
        Some(path) => Key::Other(reference_to_path(path)),
        None => Key::Id(id),
    };
    if let Some(id) = references::asset_id(reference) {
        return of_id(id);
    }
    if let Some(path) = project_path(reference) {
        let id = files.id_at(path).map(Key::Id);
        return id.unwrap_or_else(|| Key::Other(reference_to_path(path)));
    }
    let Some(thumbnail) = Thumbnail::read(reference) else {
        // One file stands for every way of writing it, so it is listed once.
        let had = file_key(reference).and_then(|key| files.by_name.get(&key)?.first());
        let written = had.map_or(reference.trim(), |(written, _)| written.as_str());
        return Key::Other(written.to_owned());
    };
    let own = thumbnail.reference();
    let has_file = file_key(&own).is_some_and(|key| files.by_name.contains_key(&key));
    match thumbnail.of {
        "Asset" if !has_file && ids::check(&thumbnail.id.to_string(), Sure::Meant).is_ok() => {
            of_id(thumbnail.id)
        }
        _ => Key::Other(own),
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
    let mut note = |used: &Use| {
        let mut used = used.clone();
        if used.kind.is_none() && Thumbnail::read(&used.reference).is_some() {
            used.kind = Some(AssetKind::Image);
        }
        let key = key_of(&used.reference, files);
        found.entry(key).or_default().push(used);
    };
    uses.into_iter().for_each(&mut note);
    files.all().flat_map(|file| &file.uses).for_each(&mut note);
    for &id in files.by_id.keys().chain(&project.extra_ids) {
        let key = key_of(&references::reference_to(id), files);
        found.entry(key).or_default();
    }
    for path in files
        .by_path
        .keys()
        .filter(|path| !files.unnamed.contains(path))
    {
        found
            .entry(Key::Other(reference_to_path(path)))
            .or_default();
    }
    for (reference, _) in files.by_name.values().filter_map(|all| all.first()) {
        found.entry(Key::Other(reference.clone())).or_default();
    }
    found
        .into_iter()
        .map(|(key, uses)| {
            let id = key.id();
            let uploaded: Vec<u64> = match &key {
                Key::Other(reference) => project_path(reference)
                    .map(|path| files.ids_of(path).collect())
                    .unwrap_or_default(),
                Key::Id(_) => Vec::new(),
            };
            let mut asset = Asset {
                status: status(&key, project, files),
                kinds: uses.iter().filter_map(|used| used.kind).collect(),
                added: (id.iter().chain(&uploaded)).any(|id| project.extra_ids.contains(id)),
                uploaded,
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

fn status(key: &Key, project: &Project, files: &Files) -> Status {
    let of_files = |all: Vec<&AssetFile>| match all.as_slice() {
        [] => None,
        [file] => Some(Status::Supplied(Box::new((*file).clone()))),
        several => Some(Status::Clash(several.iter().map(|f| f.name()).collect())),
    };
    let reference = match key {
        Key::Id(id) => {
            return match references::resolve(&key.to_string()) {
                Resolution::Replaced(id) => Status::Ours(id),
                Resolution::NotNeeded(why) => Status::SetAside(why),
                Resolution::Unresolved => {
                    let all = files.by_id.get(id).into_iter().flatten().collect();
                    of_files(all).unwrap_or(Status::Missing)
                }
            }
        }
        Key::Other(reference) => reference,
    };
    if let Some(path) = project_path(reference) {
        return match files.by_path.get(path) {
            Some(file) => Status::Supplied(Box::new(file.clone())),
            None => Status::NoFile(no_file_at(path, files)),
        };
    }
    // The developer's own file goes before what the engine has.
    let own = file_key(reference).and_then(|key| files.by_name.get(&key));
    let own = own.map(|all| all.iter().map(|(_, file)| file).collect());
    if let Some(status) = own.and_then(of_files) {
        return status;
    }
    match references::resolve(reference) {
        Resolution::Replaced(id) => return Status::Ours(id),
        Resolution::NotNeeded(why) => return Status::SetAside(why),
        Resolution::Unresolved => {}
    }
    let thumbnail = Thumbnail::read(reference);
    if thumbnail.is_some_and(|t| t.of == "GameIcon") && project.icon_path().is_some() {
        return Status::SetAside("the game's icon, which the project gives");
    }
    // A file of the client's own has no id to download it by, and is not ours to copy.
    let shipped = references::is_shipped(reference);
    Status::NoFile(match content_ids::file_of(reference) {
        Some(place) if shipped => format!(
            "it is one of the files Roblox ships with its own programs, which PlaceWright \
             does not use, and it names no asset id to download. Give a file of your own \
             for it, {place}, in the assets folder"
        ),
        Some(place) => {
            format!("it names no asset id. Give a file for it, {place}, in the assets folder")
        }
        None => "it names no asset id, so no file can be named for it".to_owned(),
    })
}

/// Why there is no file at a path of the assets folder that the game names, in words.
fn no_file_at(path: &str, files: &Files) -> String {
    if let Some(why) = wrong_path(path) {
        return format!("no file of the assets folder can be named so: {why}");
    }
    if is_kept_for_others(path) {
        let folder = path.split('/').next().unwrap_or_default();
        return format!(
            "a file in the folder `{folder}` is not named by its path: that folder is for files \
             that stand for other references"
        );
    }
    match files.paths.in_other_case(path) {
        Some(other) => format!(
            "the file is `{other}`, and the case of its letters counts: write {}",
            reference_to_path(other)
        ),
        None => format!("there is no file {path} in the assets folder"),
    }
}

/// A project's assets: what its places name, by their reports in the project's order,
/// and what its folder holds. With several places, each use says which it is in.
pub fn of_project(
    project: &Project,
    places: &[PlaceReport],
    seen: &mut Seen,
) -> Result<(Vec<Asset>, Files), String> {
    let mut files = Files::of(project, seen)?;
    let list = list(project, &uses(project, places), &files);
    let is_listed = |name: &String| list.iter().any(|asset| asset.path() == Some(name));
    files.unnamed.retain(|name| !is_listed(name));
    Ok((list, files))
}

/// How the use of an icon by something the game sells begins.
const SALE: &str = "[[purchases.";

/// What lacking the icon of something the game sells means.
const NO_ICON: &str = "it was not downloaded. What it is for still sells, and shows no icon";

/// Every use of an asset in a project's places, by their reports in the project's
/// order, and in what it offers its players to wear.
pub fn uses(project: &Project, places: &[PlaceReport]) -> Vec<Use> {
    let several = places.len() > 1;
    let offered = Avatar::LISTS.iter().zip(&project.avatar.offered);
    let offered = offered.flat_map(|((field, _), ids)| {
        let kind = match *field {
            "hair" | "accessories" => AssetKind::Model,
            _ => AssetKind::Clothing,
        };
        ids.iter().map(move |id| {
            let at = format!("[avatar] {field} in {FILE_NAME}");
            Use::at(references::reference_to(*id), at, Some(kind))
        })
    });
    let sales = &project.purchases.sales;
    let sold = [
        ("products", &sales.products),
        ("passes", &sales.passes),
        ("subscriptions", &sales.subscriptions),
    ];
    let icons = sold.into_iter().flat_map(|(list, items)| {
        items.iter().filter_map(move |item| {
            let at = format!("{SALE}{list}]] {} in {FILE_NAME}", item.id);
            let icon = references::reference_to(item.icon?);
            Some(Use::at(icon, at, Some(AssetKind::Image)))
        })
    });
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
        .chain(offered)
        .chain(icons)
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

/// Adds every supplied file the engine can use to the packs, under each way the places
/// write its reference, and has each default stand for every way it is written. An
/// asset with several files stops the build. What the models use each image and mesh as is
/// noted in `wants`. Returns the unions of models left as their
/// boxes, with why.
pub fn pack(
    builder: &mut PackBuilder,
    assets: &[Asset],
    files: &Files,
    wants: &mut Wants,
) -> Result<Vec<String>, String> {
    let mut boxes = Vec::new();
    // The model files that another asset stands for, with which: that one may come later.
    let mut stand_ins: Vec<(&Asset, &str)> = Vec::new();
    let mut held: BTreeMap<&Key, String> = BTreeMap::new();
    for asset in assets {
        let (file, kind) = match (&asset.status, asset.packed()) {
            (Status::Clash(names), _) => {
                return Err(format!(
                    "the assets folder has several files for {}: {}. Keep one",
                    asset.key,
                    names.join(", ")
                ))
            }
            (Status::Ours(ours), _) => {
                // One of the defaults library is in a pack only for being named.
                if let Some(kind) = defaults::kind(ours) {
                    builder.add(ours, kind, defaults::bytes(ours)?.into_owned());
                }
                held.insert(&asset.key, (*ours).to_owned());
                name_as_used(builder, asset, ours);
                continue;
            }
            (Status::Supplied(file), Some(Ok(kind))) => (file, kind),
            _ => continue,
        };
        let failed = |why: String| format!("{}: {why}", file.path.display());
        let made = file.conversion.as_ref().and_then(|how| how.made.as_ref());
        let bytes = read_bytes(made.unwrap_or(&file.path))?;
        let ours = match asset.id() {
            Some(id) => content_ids::asset(id),
            None => content_ids::named(&asset.key.to_string()),
        };
        if file.file_type != FileType::Model {
            let (_, bytes) = placewright_place::supply(&bytes).map_err(failed)?;
            builder.add(&ours, kind, bytes.into_owned());
            name_as_used(builder, asset, &ours);
            name_as_file(builder, asset, file, &ours);
            held.insert(&asset.key, ours);
            continue;
        }
        let Some(made) = asset.of_model(&file.model)? else {
            continue;
        };
        let ids: Vec<u64> = asset
            .id()
            .into_iter()
            .chain(asset.uploaded.clone())
            .collect();
        if made.model && !ids.is_empty() {
            let model = pack_model(builder, &asset.key, &bytes, files, wants, &mut boxes);
            let model = model.map_err(failed)?;
            for id in ids {
                builder.add(&content_ids::model(id), Kind::Model, model.clone());
            }
        }
        if made.animation {
            let animation = placewright_place::pack_animation(&bytes);
            let animation = animation.map_err(|why| failed(why.to_string()))?;
            builder.add(&ours, Kind::Animation, animation);
            name_as_used(builder, asset, &ours);
            name_as_file(builder, asset, file, &ours);
            held.insert(&asset.key, ours);
        } else if let Some(of) = made.image.or(made.plays) {
            stand_ins.push((asset, of));
        }
    }
    for (asset, of) in &stand_ins {
        let mut key = key_of(of, files);
        // One may name another that is a model file too, and two may name each other.
        for _ in 0..stand_ins.len() {
            match stand_ins.iter().find(|(asset, _)| asset.key == key) {
                Some((_, next)) => key = key_of(next, files),
                None => break,
            }
        }
        let Some(ours) = held.get(&key) else {
            continue;
        };
        name_as_used(builder, asset, ours);
        if let Status::Supplied(file) = &asset.status {
            name_as_file(builder, asset, file, ours);
        }
        // A thumbnail of it is looked for under the id of its own.
        if let Some(id) = asset.id() {
            builder.alias(&content_ids::asset(id), ours);
        }
    }
    Ok(boxes)
}

/// A model as a pack holds it: its unions made into meshes, which go in beside it, and its
/// scripts compiled.
fn pack_model(
    builder: &mut PackBuilder,
    asset: &Key,
    bytes: &[u8],
    files: &Files,
    wants: &mut Wants,
    boxes: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    let classes = Rc::new(placewright_classdata::class_db());
    let mut model = ModelFile::open(bytes, &classes).map_err(|why| why.to_string())?;
    let unions = model.make_unions(&|reference| files.bytes_of(reference));
    for (id, mesh) in unions.meshes {
        builder.add(&id, Kind::Mesh, mesh);
    }
    let holder = model.model.full_name(model.holder).unwrap_or_default() + ".";
    boxes.extend(unions.boxes.into_iter().map(|(name, why)| {
        let name = name.strip_prefix(&holder).unwrap_or(&name);
        format!("model {asset}: {name} is drawn and collides as its box: {why}")
    }));
    wants.note_tree(&model.model);
    crate::build::compile_scripts(&mut model.model, &HashMap::new())?;
    model.write()
}

/// Has a pack's asset found by every way the places write its reference.
fn name_as_used(builder: &mut PackBuilder, asset: &Asset, ours: &str) {
    builder.alias(&asset.key.to_string(), ours);
    for used in &asset.uses {
        // A pack's index is lines: a reference is in one without the spaces after it, and is
        // looked for without them. One with other space round it cannot be, and Studio does
        // not load it.
        let reference = used.reference.trim_end_matches(' ');
        let fits = reference.trim() == reference && !reference.contains(char::is_control);
        if fits && !reference.is_empty() {
            builder.alias(reference, ours);
        }
    }
}

/// Has it found by the other names its file has, which a script may put together: its path
/// where it is named for an id, and the ids it was uploaded under where it is named by its
/// path.
fn name_as_file(builder: &mut PackBuilder, asset: &Asset, file: &AssetFile, ours: &str) {
    let name = file.name();
    if asset.id().is_some() && wrong_path(&name).is_none() {
        builder.alias(&reference_to_path(&name), ours);
    }
    for &id in &asset.uploaded {
        for reference in references_to(id) {
            builder.alias(&reference, ours);
        }
        builder.alias(&content_ids::asset(id), ours);
    }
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
            // Files are kept beside those the game uses, as the originals they are made from.
            (_, Some(Err(_))) if asset.path().is_some() && asset.uses.is_empty() => {}
            (_, Some(Err(_))) => lines.push(format!("not used: {asset}")),
            (Status::Missing, _) if asset.is_sale_icon() => {
                lines.push(format!("no icon: {asset}"));
            }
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
