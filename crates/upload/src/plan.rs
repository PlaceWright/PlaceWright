//! Where each file of the assets folder stands with an owner on Roblox, and what would be
//! sent for it.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use placewright_download::UploadKind;
use placewright_native::asset_lock::{Lock, Sent, Stage, To};
use placewright_pack::{image, FileType, Kind};
use placewright_packager::assets::{AssetFile, Files};
use placewright_packager::naming::sent_for;
use sha2::{Digest, Sha256};

/// The most a file may hold, by the documentation: 20 MB.
pub const LARGEST: u64 = 20 * 1024 * 1024;

/// What a side of an image must be under, in pixels, by the documentation.
pub const MOST_SIDE: u32 = 8000;

/// The longest a sound may be, by the documentation, in seconds.
pub const LONGEST_SOUND: f64 = 7.0 * 60.0;

/// A file of the assets folder, as it stands with one owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// Its path in the assets folder.
    pub file: String,
    pub state: State,
    /// The id it has there, whatever the state: of what it holds now, or held before.
    pub id: Option<u64>,
    /// What would be sent for it, or why nothing can be.
    pub sends: Result<Sends, String>,
    /// The file that this one is only kept beside, for Roblox, if it is: the WebM of an MP4.
    pub beside: Option<String>,
}

/// Where a file stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    NotUploaded,
    /// It is there as it is here. Roblox may still be looking at it.
    Uploaded {
        reviewing: bool,
    },
    /// It is there, and was changed here since.
    Changed,
    /// It was sent, and what comes of it is not known yet.
    Waiting,
    /// It was being sent when the program stopped or the connection was lost, so it may be
    /// there. It is not sent again unless the developer says so, or gives its id.
    MayHaveArrived,
    /// Roblox refused it, with why.
    Refused(String),
    /// Roblox takes no such file, with why and what would do.
    NotTaken(String),
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            State::NotUploaded => f.write_str("not uploaded"),
            State::Uploaded { reviewing: false } => f.write_str("uploaded"),
            State::Uploaded { reviewing: true } => {
                f.write_str("uploaded, and Roblox is still looking at it")
            }
            State::Changed => f.write_str("changed since it was uploaded"),
            State::Waiting => f.write_str("sent, and waiting for Roblox"),
            State::MayHaveArrived => f.write_str("it may have been uploaded: that was interrupted"),
            State::Refused(why) => write!(f, "refused: {why}"),
            State::NotTaken(why) => write!(f, "cannot be uploaded: {why}"),
        }
    }
}

/// What is sent for a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sends {
    /// The file that is sent in its place, by its path in the folder, if another is.
    pub from: Option<String>,
    /// Where the file that is sent is.
    pub path: PathBuf,
    pub kind: UploadKind,
    pub size: u64,
    /// It is made a PNG first, as Roblox does not take its type.
    pub converted: bool,
    pub(crate) content_type: &'static str,
    pub(crate) sha256: String,
    /// The model there that gets this as its new content, and keeps its id.
    pub(crate) over: Option<u64>,
}

impl Sends {
    /// Whether the id wanted is that of the mesh in what is sent.
    pub(crate) fn is_mesh(&self) -> bool {
        self.kind == UploadKind::Model
    }

    pub(crate) fn record(&self, file: &str, to: To) -> Sent {
        Sent {
            file: file.to_owned(),
            to,
            from: self.from.clone(),
            kind: self.kind.name().to_owned(),
            sha256: self.sha256.clone(),
        }
    }
}

impl Item {
    /// Whether it is sent when it is chosen, with nothing more said.
    pub fn is_to_send(&self) -> bool {
        self.sends.is_ok() && matches!(self.state, State::NotUploaded | State::Changed)
    }

    /// Looks at the record again.
    pub(crate) fn look(&mut self, lock: &Lock, to: To) {
        let there = lock.of(&self.file, to);
        let attempt = lock.attempt(&self.file, to);
        self.id = there.map(|one| one.id);
        let sends = match &mut self.sends {
            Ok(sends) => sends,
            Err(why) => {
                self.state = State::NotTaken(why.clone());
                return;
            }
        };
        // Only an FBX may be given new content under the id it has.
        sends.over = there
            .and_then(|one| one.model)
            .filter(|_| sends.content_type == FBX);
        let is_same = |sent: &Sent| sent.sha256 == sends.sha256 && sent.kind == sends.kind.name();
        let of_attempt = attempt.filter(|one| is_same(&one.sent));
        self.state = match of_attempt.map(|one| &one.stage) {
            Some(Stage::Refused(why)) => {
                // What it was given is of no use either, where it is for the same content.
                if there.is_some_and(|one| is_same(&one.sent)) {
                    self.id = None;
                }
                State::Refused(why.clone())
            }
            Some(Stage::Waiting(_) | Stage::Arrived(_)) => State::Waiting,
            // New content for what is there can be sent twice and is there once.
            Some(Stage::Sending) if sends.over.is_none() => State::MayHaveArrived,
            _ => match there {
                Some(one) if is_same(&one.sent) => State::Uploaded {
                    reviewing: one.reviewing,
                },
                Some(_) => State::Changed,
                None => State::NotUploaded,
            },
        };
    }
}

/// What a file's bytes tell.
#[derive(Clone, Debug)]
struct Looked {
    sha256: String,
    content_type: &'static str,
    /// Why Roblox would not take it.
    trouble: Option<String>,
}

/// What each file held when it was last read, so that looking again reads only what is new.
#[derive(Clone, Debug, Default)]
pub struct Sums(HashMap<PathBuf, (u64, Option<SystemTime>, Looked)>);

const FBX: &str = "model/fbx";

impl Sums {
    fn of(&mut self, path: &Path, file_type: FileType) -> Result<(u64, Looked), String> {
        let meta = std::fs::metadata(path)
            .map_err(|error| placewright_native::files::cannot_read(path, &error))?;
        let (size, time) = (meta.len(), meta.modified().ok());
        if let Some((s, t, looked)) = self.0.get(path) {
            if *s == size && *t == time && t.is_some() {
                return Ok((size, looked.clone()));
            }
        }
        let bytes = placewright_native::files::read(path)?;
        let looked = Looked {
            sha256: Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            content_type: content_type(file_type, &bytes),
            trouble: trouble(file_type, &bytes),
        };
        self.0.insert(path.to_owned(), (size, time, looked.clone()));
        Ok((size, looked))
    }
}

fn content_type(file_type: FileType, bytes: &[u8]) -> &'static str {
    match file_type {
        FileType::Jpeg => "image/jpeg",
        FileType::Bmp => "image/bmp",
        FileType::Tga => "image/tga",
        FileType::Mp3 => "audio/mpeg",
        FileType::Ogg => "audio/ogg",
        FileType::Wav => "audio/wav",
        FileType::Flac => "audio/flac",
        // A MOV says so as its first thing.
        FileType::Mp4 if bytes.get(4..12) == Some(b"ftypqt  ") => "video/mov",
        FileType::Mp4 => "video/mp4",
        FileType::Fbx => FBX,
        FileType::Gltf if bytes.starts_with(b"glTF") => "model/gltf-binary",
        FileType::Gltf => "model/gltf+json",
        FileType::Model => "model/x-rbxm",
        _ => "image/png",
    }
}

/// Why Roblox would not take a file of a type it does take.
fn trouble(file_type: FileType, bytes: &[u8]) -> Option<String> {
    if bytes.len() as u64 > LARGEST {
        return Some("Roblox takes files of up to 20 MB".to_owned());
    }
    match file_type {
        FileType::Png
        | FileType::Jpeg
        | FileType::Bmp
        | FileType::Tga
        | FileType::Gif
        | FileType::Webp => {
            // A file of the types a build makes PNGs is known by the PNG.
            let (_, read) = placewright_place::supply(bytes).ok()?;
            let (width, height) = image::size(&read)?;
            (width >= MOST_SIDE || height >= MOST_SIDE).then(|| {
                format!(
                    "it is {width} by {height} pixels, and Roblox takes images smaller than \
                     {MOST_SIDE} a side"
                )
            })
        }
        FileType::Mp3 | FileType::Ogg | FileType::Wav | FileType::Flac => {
            let seconds = placewright_sound::seconds(bytes).ok()?;
            (seconds > LONGEST_SOUND).then(|| {
                format!(
                    "it is {:.1} minutes long, and Roblox takes sounds of up to 7",
                    seconds / 60.0
                )
            })
        }
        FileType::Gltf if !bytes.starts_with(b"glTF") => {
            let json: serde_json::Value = serde_json::from_slice(bytes).ok()?;
            let outside = |list: &str| {
                json[list].as_array().into_iter().flatten().any(|one| {
                    one["uri"]
                        .as_str()
                        .is_some_and(|uri| !uri.starts_with("data:"))
                })
            };
            (outside("buffers") || outside("images")).then(|| {
                "it takes parts of it from files beside it, and one file is sent. Save it as .glb"
                    .to_owned()
            })
        }
        _ => None,
    }
}

/// What would be sent for a file, by its path in the folder.
fn sends(files: &Files, name: &str, file: &AssetFile, sums: &mut Sums) -> Result<Sends, String> {
    let companion = || sent_for(files.paths(), name).map(str::to_owned);
    let needs =
        |what: &str| format!("{what} of the same name beside it, and that is sent in its place");
    let (kind, from) = match file.file_type {
        FileType::Png
        | FileType::Jpeg
        | FileType::Bmp
        | FileType::Tga
        | FileType::Gif
        | FileType::Webp => (UploadKind::Image, None),
        FileType::Mp3 | FileType::Ogg | FileType::Wav | FileType::Flac => (UploadKind::Audio, None),
        FileType::Mp4 => (UploadKind::Video, None),
        FileType::Fbx | FileType::Gltf => (UploadKind::Model, None),
        FileType::Model if file.packed == Ok(Kind::Animation) => (UploadKind::Animation, None),
        FileType::Video | FileType::OtherVideo => {
            let from =
                companion().ok_or_else(|| needs("Roblox takes videos as MP4 or MOV. Keep one"))?;
            (UploadKind::Video, Some(from))
        }
        FileType::Mesh => {
            let from = companion().ok_or_else(|| {
                needs("Roblox takes no mesh file by itself. Keep the FBX or glTF it was made from")
            })?;
            (UploadKind::Model, Some(from))
        }
        FileType::Model => {
            return Err(
                "of model files only those that are an animation and nothing else are sent"
                    .to_owned(),
            )
        }
        FileType::Font | FileType::FontFamily => {
            return Err("Roblox takes no fonts. Use one of its own there".to_owned())
        }
        FileType::Texture => return Err("Roblox takes images as PNG or JPEG".to_owned()),
        FileType::TexturePack | FileType::Page | FileType::Unknown => {
            return Err("it is not a file an asset can be".to_owned())
        }
    };
    if let (UploadKind::Image | UploadKind::Audio, Err(why)) = (kind, &file.packed) {
        return Err(why.clone());
    }
    let (path, file_type) = match &from {
        None => (file.path.clone(), file.file_type),
        Some(from) => {
            let other = files.by_path.get(from);
            let other = other.ok_or_else(|| format!("`{from}` beside it cannot be read"))?;
            let fits = match kind {
                UploadKind::Video => other.file_type == FileType::Mp4,
                _ => [FileType::Fbx, FileType::Gltf].contains(&other.file_type),
            };
            if !fits {
                return Err(format!("`{from}` beside it is not what its name says"));
            }
            (other.path.clone(), other.file_type)
        }
    };
    let (size, looked) = sums.of(&path, file_type)?;
    if let Some(why) = looked.trouble {
        return Err(match &from {
            Some(from) => format!("`{from}`, which is sent for it: {why}"),
            None => why,
        });
    }
    Ok(Sends {
        from,
        path,
        kind,
        size,
        converted: matches!(file_type, FileType::Gif | FileType::Webp),
        content_type: looked.content_type,
        sha256: looked.sha256,
        over: None,
    })
}

/// Where each file of a project's assets folder that is named by its path stands with an
/// owner. One named for an id is on Roblox already, and is not among them.
pub fn items(files: &Files, lock: &Lock, to: To, sums: &mut Sums) -> Vec<Item> {
    let mut beside: BTreeMap<&str, &str> = BTreeMap::new();
    for name in files.by_path.keys() {
        if let Some(other) = sent_for(files.paths(), name) {
            beside.insert(other, name);
        }
    }
    let item = |(name, file): (&String, &AssetFile)| {
        let mut item = Item {
            file: name.clone(),
            state: State::NotUploaded,
            id: None,
            sends: sends(files, name, file, sums),
            beside: beside.get(name.as_str()).map(|of| (*of).to_owned()),
        };
        item.look(lock, to);
        item
    };
    files.by_path.iter().map(item).collect()
}

/// What an upload of these counts against, by the documentation: a line for each kind that
/// has a limit.
pub fn counts<'i>(items: impl IntoIterator<Item = &'i Item>) -> Vec<String> {
    let mut of: BTreeMap<UploadKind, usize> = BTreeMap::new();
    for sends in items
        .into_iter()
        .filter_map(|item| item.sends.as_ref().ok())
    {
        *of.entry(sends.kind).or_default() += 1;
    }
    let line = |(kind, count): (UploadKind, usize)| {
        let many = |one: &str| match count {
            1 => format!("1 {one} counts"),
            count => format!("{count} {one}s count"),
        };
        match kind {
            UploadKind::Audio => Some(format!(
                "{} against the 100 sounds a month that Roblox takes from a verified account, \
                 and 10 from another",
                many("sound")
            )),
            UploadKind::Video => Some(format!(
                "{} against the 20 videos a day that Roblox takes, from verified accounts alone",
                many("video")
            )),
            _ => None,
        }
    };
    of.into_iter().filter_map(line).collect()
}
