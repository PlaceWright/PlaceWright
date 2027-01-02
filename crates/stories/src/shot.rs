//! Pictures of stories, written to files with no window, and their names.

use std::path::{Path, PathBuf};
use std::time::Duration;

use placewright_render::{Gpu, Graphics, Image, Instance, WgpuRenderer};
use placewright_script::OutputLevel;

use crate::play::{Found, Line, Listing};
use crate::project::Project;
use crate::stories::{Stands, Stories, Wanted};

/// How long a picture's time is, in seconds.
const STEP: f64 = 1.0 / 60.0;

/// How long a story may take to be there, in its own time.
const PATIENCE: f64 = 30.0;

/// How long a story is let run before its picture is made, in its own time: what comes in
/// with a movement is in. **Proposed.**
const RUNS: f64 = 1.0;

/// A story whose pictures were asked for.
#[derive(Clone, Debug)]
pub struct Shot {
    pub story: Found,
    /// The files that were written.
    pub files: Vec<PathBuf>,
    /// What the story wrote.
    pub lines: Vec<Line>,
}

impl Shot {
    /// Whether the story could not be shown, or wrote an error.
    pub fn is_wrong(&self) -> bool {
        self.lines
            .iter()
            .any(|line| line.level == OutputLevel::Error)
    }
}

/// Runs the stories on as if in front of somebody, with no time passing outside.
fn step(stories: &mut Stories, now: &mut f64) {
    if stories.reads() {
        std::thread::sleep(Duration::from_millis(1));
    }
    *now += STEP;
    stories.tick(*now);
}

/// The stories of a project.
pub fn list(project: Project) -> Result<Listing, String> {
    let wanted = Wanted {
        sizes: Vec::new(),
        ..Wanted::default()
    };
    let mut now = 0.0;
    let mut stories = Stories::new(project, wanted);
    find(&mut stories, &mut now)?;
    Ok(stories.listing.take().unwrap_or_default())
}

fn find(stories: &mut Stories, now: &mut f64) -> Result<(), String> {
    while stories.listing.is_none() && *now < PATIENCE {
        step(stories, now);
        if let Some(why) = &stories.trouble {
            return Err(why.clone());
        }
    }
    match stories.listing {
        Some(_) => Ok(()),
        None => Err("the storybooks are not done loading after 30 seconds".to_owned()),
    }
}

/// Writes a picture of each size that is wanted of the story that is, or of every story
/// where none is named, into a folder. Each is a PNG file named for the story and the size.
pub fn write(
    project: Project,
    wanted: Wanted,
    folder: &Path,
    gpu: Gpu,
) -> Result<Vec<Shot>, String> {
    let is_named = wanted.story.is_some();
    let set = wanted.set.clone();
    let mut now = 0.0;
    let mut stories = Stories::new(project, wanted);
    find(&mut stories, &mut now)?;
    let listing = stories.listing.clone().unwrap_or_default();
    let all: Vec<Found> = match stories.chosen() {
        Some(story) if is_named => vec![story.clone()],
        _ => listing.stories().into_iter().cloned().collect(),
    };
    if all.is_empty() {
        return Err("there are no stories: one is a module whose name ends in .story".to_owned());
    }
    let graphics = pollster::block_on(Graphics::request(&Instance::new(), gpu));
    let graphics = graphics.map_err(|why| why.to_string())?;
    let base = WgpuRenderer::attached(graphics.off_screen(1, 1, true));
    std::fs::create_dir_all(folder)
        .map_err(|why| format!("cannot make {}: {why}", folder.display()))?;
    let mut shots: Vec<Shot> = Vec::new();
    for story in all {
        if stories.chosen() != Some(&story) {
            stories.choose(story.clone(), set.clone());
        }
        let name = name(&story, &listing);
        let files = one(&mut stories, &mut now, &base, folder, &name)?;
        shots.push(Shot {
            story,
            files,
            lines: stories.lines().cloned().collect(),
        });
    }
    Ok(shots)
}

fn one(
    stories: &mut Stories,
    now: &mut f64,
    base: &WgpuRenderer,
    folder: &Path,
    name: &str,
) -> Result<Vec<PathBuf>, String> {
    let until = *now + PATIENCE;
    let loads = |stories: &Stories| {
        let mut panes = stories.panes.iter();
        stories.reads() || panes.any(|pane| pane.stands == Stands::Loading)
    };
    while loads(stories) && (*now < until || stories.reads()) {
        step(stories, now);
        if let Some(why) = &stories.trouble {
            return Err(why.clone());
        }
    }
    stories.give_up("it is not mounted after 30 seconds");
    let until = *now + RUNS;
    while *now < until {
        step(stories, now);
    }
    let mut files = Vec::new();
    for at in 0..stories.panes.len() {
        if stories.panes[at].stands != Stands::Mounted {
            continue;
        }
        let picture = stories.capture(at, base)?;
        let [width, height] = stories.panes[at].size.pixels;
        let file = folder.join(format!("{name}-{width}x{height}.png"));
        save(&picture, &file)?;
        files.push(file);
    }
    Ok(files)
}

/// What a story's pictures are called: its name, or its full one where others have it too.
fn name(story: &Found, listing: &Listing) -> String {
    let all = listing.stories();
    let same = |other: &&&Found| other.name.eq_ignore_ascii_case(&story.name);
    let name = match all.iter().filter(same).count() {
        0 | 1 => &story.name,
        _ => &story.key,
    };
    let fits = |letter: char| match letter {
        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
        letter if letter.is_control() => '_',
        letter => letter,
    };
    name.chars().map(fits).collect()
}

/// Writes a picture as a PNG file.
pub(crate) fn save(picture: &Image, path: &Path) -> Result<(), String> {
    let (width, height) = (picture.width(), picture.height());
    let png = placewright_pack::image::encode_png(width, height, picture.rgba())?;
    std::fs::write(path, png).map_err(|error| format!("cannot write {}: {error}", path.display()))
}
