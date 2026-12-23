//! The files the command line names, and those beside the place, read before anything
//! runs.

use std::path::Path;

use placewright_rig::{bundled, Clip};

use super::options::Options;
use crate::dev::replay::Replay;

/// The text of a file.
fn text(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("cannot read `{path}`: {error}"))
}

/// The scripts in these files: each file's name and its source.
pub fn scripts(paths: &[String]) -> Result<Vec<(String, String)>, String> {
    paths
        .iter()
        .map(|path| Ok((path.clone(), text(path)?)))
        .collect()
}

/// The animations in these files, each with the id it answers to.
pub fn animations(files: &[(String, String)]) -> Result<Vec<(String, Clip)>, String> {
    let mut clips = Vec::new();
    for (id, path) in files {
        let bytes =
            std::fs::read(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
        let clip = placewright_place::read_animation(&bytes)
            .map_err(|error| format!("cannot read the animation `{path}`: {error}"))?;
        clips.push((id.clone(), clip));
    }
    Ok(clips)
}

/// The default animations a developer has put beside the place to play in place of
/// the bundled ones: `animations/idle.rbxm`, `walk`, `jump`, `fall`, `swim` and
/// `swimidle`, each made in Studio and saved as `.rbxm` or `.rbxmx`. One that is absent keeps the bundled clip.
pub fn own_default_animations(place: &str) -> Result<Vec<(String, Clip)>, String> {
    let folder = Path::new(place).with_file_name("animations");
    let mut clips = Vec::new();
    for (name, id) in [
        ("idle", bundled::IDLE),
        ("walk", bundled::WALK),
        ("jump", bundled::JUMP),
        ("fall", bundled::FALL),
        ("swim", bundled::SWIM),
        ("swimidle", bundled::SWIM_IDLE),
    ] {
        for extension in ["rbxm", "rbxmx"] {
            let file = folder.join(name).with_extension(extension);
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            let clip = placewright_place::read_animation(&bytes).map_err(|error| {
                format!("cannot read the animation `{}`: {error}", file.display())
            })?;
            println!("playing `{}` as the default {name}", file.display());
            clips.push((id.to_owned(), clip));
            break;
        }
    }
    Ok(clips)
}

/// The recorded input to deliver, if a file of it was given.
pub fn replay(options: &Options) -> Result<Option<Replay>, String> {
    match &options.input {
        Some(path) => {
            let text = text(path)?;
            let replay = Replay::parse(&text).map_err(|error| format!("`{path}`, {error}"))?;
            if options.screenshot.is_some() && options.frames.is_none() && !replay.closes() {
                return Err(format!(
                    "`--screenshot` needs `--frames`, or a `close` in `{path}`"
                ));
            }
            Ok(Some(replay))
        }
        None => Ok(None),
    }
}
