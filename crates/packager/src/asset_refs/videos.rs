//! Videos the engine does not play as they are: converted to a WebM of VP8 and Vorbis by
//! the developer's own `ffmpeg`. The developer's file is only read. A result is kept under
//! the hash of what it was made from, so a file that has not changed is converted once.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use placewright_pack::Hash;

use crate::project::{Project, FILE_NAME};

/// The folder of the converted videos, in the project's `build` folder.
pub const FOLDER: &str = "videos";

/// Where a developer gets `ffmpeg`.
pub const SITE: &str = "https://ffmpeg.org/download.html";

/// The encoders asked of `ffmpeg`. Not every build of it has them.
const ENCODERS: [&str; 2] = ["libvpx", "libvorbis"];

/// What makes the file the engine plays: pictures of VP8 and sound of Vorbis.
const CODECS: [&str; 6] = ["-c:v", "libvpx", "-b:v", "2M", "-c:a", "libvorbis"];

/// A video that is to be converted, or has been.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversion {
    /// Why the engine does not play the file as it is.
    pub why: String,
    /// The name its result is kept under.
    name: String,
    /// The result, once there is one.
    pub made: Option<PathBuf>,
}

impl Conversion {
    pub(crate) fn of(bytes: &[u8], why: String) -> Conversion {
        // The same file asked for in another way is another result.
        let asked = arguments(OsStr::new("from"), OsStr::new("to"));
        let key = format!("{} {asked:?}", Hash::of(bytes));
        Conversion {
            why,
            name: format!("{}.webm", Hash::of(key.as_bytes())),
            made: None,
        }
    }

    /// Where the result is kept.
    pub fn kept_at(&self, project: &Project) -> PathBuf {
        project.out_folder().join(FOLDER).join(&self.name)
    }

    /// Finds a result an earlier build left.
    pub(crate) fn look(&mut self, project: &Project) {
        let kept = self.kept_at(project);
        self.made = kept.is_file().then_some(kept);
    }
}

/// The words `ffmpeg` is given to convert a video. The first pictures and the first sound,
/// if there is one, are taken, and nothing the file says of its making, as where a
/// telephone was.
pub fn arguments(from: &OsStr, to: &OsStr) -> Vec<OsString> {
    let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    let mut all = words(&["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"]);
    all.push(from.to_owned());
    all.extend(words(&["-map", "0:v:0", "-map", "0:a:0?"]));
    all.extend(words(&["-map_metadata", "-1", "-map_chapters", "-1"]));
    all.extend(words(&CODECS));
    // VP8 has no other layout of its colours that the engine reads, and the same file gives
    // the same bytes.
    all.extend(words(&["-pix_fmt", "yuv420p", "-fflags", "+bitexact"]));
    all.extend(words(&["-f", "webm"]));
    all.push(to.to_owned());
    all
}

/// The command that converts a file by hand.
pub fn by_hand(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    // It cannot be written over what it is made from.
    let to = match file.extension() {
        Some(extension) if extension.eq_ignore_ascii_case("webm") => {
            format!(
                "{}-vp8.webm",
                file.file_stem().unwrap_or_default().to_string_lossy()
            )
        }
        _ => {
            let to = Path::new(name.as_ref()).with_extension("webm");
            to.to_string_lossy().into_owned()
        }
    };
    format!("ffmpeg -i \"{name}\" {} \"{to}\"", CODECS.join(" "))
}

/// Where the developer's `ffmpeg` is: at the path the project gives, or in a folder of
/// `path`, the system's list of them. Why not, if it is not.
pub fn find(project: &Project, path: Option<&OsStr>) -> Result<PathBuf, String> {
    if let Some(given) = &project.ffmpeg {
        let program = project.folder().join(given);
        if program.is_file() {
            return Ok(program);
        }
        return Err(format!(
            "the ffmpeg that assets.ffmpeg of {FILE_NAME} names is not there (looked for {})",
            program.display()
        ));
    }
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(path.unwrap_or_default())
        // What is found from the folder a command is run in may be anyone's.
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .find(|program| program.is_file())
        .ok_or_else(|| "ffmpeg is not on this machine's PATH".to_owned())
}

/// What is known of the programs asked, so that each is asked once.
#[derive(Clone, Debug, Default)]
pub struct Programs(HashMap<PathBuf, Result<(), String>>);

impl Programs {
    /// The project's `ffmpeg`, if it is there and can make what is wanted.
    pub(crate) fn ready(&mut self, project: &Project) -> Result<PathBuf, String> {
        let program = find(project, std::env::var_os("PATH").as_deref())?;
        let known = self.0.entry(program.clone());
        known.or_insert_with(|| can_make(&program)).clone()?;
        Ok(program)
    }
}

/// Whether an `ffmpeg` runs and has the encoders.
fn can_make(program: &Path) -> Result<(), String> {
    let listed = run(program, &["-hide_banner".into(), "-encoders".into()])?;
    let has = |encoder: &&str| listed.split_whitespace().any(|word| word == *encoder);
    match ENCODERS.iter().find(|encoder| !has(encoder)) {
        None => Ok(()),
        Some(encoder) => Err(format!(
            "the ffmpeg at {} was built without {encoder}, which it needs for this",
            program.display()
        )),
    }
}

/// Runs a program with no window and gives what it wrote, or why it failed.
fn run(program: &Path, arguments: &[OsString]) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let ran = command
        .output()
        .map_err(|error| format!("cannot run {}: {error}", program.display()))?;
    if ran.status.success() {
        return Ok(String::from_utf8_lossy(&ran.stdout).into_owned());
    }
    // The last lines say what stopped it.
    let said = String::from_utf8_lossy(&ran.stderr);
    let lines: Vec<&str> = said.lines().map(str::trim).collect();
    let last = lines[lines.len().saturating_sub(4)..].join("; ");
    Err(format!("ffmpeg failed ({}): {last}", ran.status))
}

/// Converts a file with `program`, whole or not at all, and checks that the engine plays
/// the result.
pub(crate) fn convert(program: &Path, from: &Path, to: &Path) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("cannot write {}: {error}", to.display());
    let folder = to.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(folder).map_err(failed)?;
    let part = to.with_extension("part");
    // A whole path cannot be taken for a flag or for an address.
    let from = std::path::absolute(from).map_err(failed)?;
    let whole = std::path::absolute(&part).map_err(failed)?;
    let made = run(program, &arguments(from.as_os_str(), whole.as_os_str()))
        .and_then(|_| std::fs::read(&part).map_err(failed))
        .and_then(|bytes| {
            placewright_video::check(bytes)
                .map_err(|why| format!("ffmpeg made a file the engine does not play: {why}"))
        });
    match made {
        Ok(()) => std::fs::rename(&part, to).map_err(failed),
        Err(why) => {
            // What is left of it is of no use, and may not be there.
            let _ = std::fs::remove_file(&part);
            Err(why)
        }
    }
}

/// Why a video is not in the game, with what to do about it. `trouble` is what is wrong
/// with `ffmpeg`, or what it said.
pub(crate) fn cannot(file: &Path, conversion: &Conversion, trouble: &str) -> String {
    format!(
        "{}, so it has to be converted, and {trouble}. ffmpeg is at {SITE}; put it on the PATH, \
         or give its path as ffmpeg under [assets] in {FILE_NAME}. To convert by hand: `{}`, and \
         keep the result in this file's place",
        conversion.why,
        by_hand(file)
    )
}
