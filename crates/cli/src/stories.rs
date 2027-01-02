//! `placewright-cli stories [<placewright.toml | place | package>] [<story>] [--place <id>]
//! [--size <width>x<height>]... [--set <control>=<value>]... [--list | --screenshot <folder>]`:
//! shows the interface stories of a game in a window, or writes pictures of them. All of it is
//! `placewright-stories`: this reads the arguments and says what came of it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use placewright_script::OutputLevel;
use placewright_stories::shell::Options;
use placewright_stories::shot::{self, Shot};
use placewright_stories::{Found, Project, Size, Stories, Wanted};

use crate::test::Target;
use crate::{flags, CliError};

/// What the command line asks for.
#[derive(Default)]
struct Asked<'a> {
    from: Option<&'a str>,
    place: Option<u64>,
    wanted: Wanted,
    list: bool,
    screenshot: Option<PathBuf>,
    window: Options,
}

fn asked(args: &[String]) -> Result<Asked<'_>, CliError> {
    let mut asked = Asked::default();
    let (mut story, mut sizes) = (None, Vec::new());
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--place" => {
                let needs = "stories: --place needs the id of a place";
                let id = flags::value(&mut rest, needs)?.parse();
                asked.place = Some(id.map_err(|_| CliError::usage(needs))?);
            }
            "--size" => {
                let needs = "stories: --size needs a size in pixels, such as 1280x720";
                let size = Size::read(flags::value(&mut rest, needs)?);
                let size = size.ok_or_else(|| CliError::usage(needs))?;
                if !sizes.contains(&size) {
                    sizes.push(size);
                }
            }
            "--set" => {
                let needs = "stories: --set needs a control and its value, such as Title=Shop";
                let set = flags::value(&mut rest, needs)?.split_once('=');
                let (name, value) = set.ok_or_else(|| CliError::usage(needs))?;
                asked.wanted.set.push((name.to_owned(), value.to_owned()));
            }
            "--screenshot" => {
                let folder = flags::value(&mut rest, "stories: --screenshot needs a folder")?;
                asked.screenshot = Some(folder.into());
            }
            "--list" => asked.list = true,
            // For checks that run by themselves.
            "--hidden" => asked.window.hidden = true,
            "--picture" => {
                let file = flags::value(&mut rest, "stories: --picture needs a file")?;
                asked.window.picture = Some(file.into());
            }
            "--gpu" => match flags::value(&mut rest, "stories: --gpu needs `software`")? {
                "software" => asked.window.software = true,
                _ => return Err(CliError::usage("stories: --gpu needs `software`")),
            },
            // The one that is there is the project.
            other if asked.from.is_none() && story.is_none() && Path::new(other).exists() => {
                flags::path("stories: ", &mut asked.from, other)?;
            }
            other if asked.from.is_none() && story.is_none() && looks_like_path(other) => {
                return Err(CliError::failed(format!("there is no `{other}`")));
            }
            other => flags::path("stories: ", &mut story, other)?,
        }
    }
    asked.wanted.story = story.map(str::to_owned);
    if !sizes.is_empty() {
        asked.wanted.sizes = sizes;
    }
    Ok(asked)
}

/// Whether a name that is no file was meant for one.
fn looks_like_path(name: &str) -> bool {
    let endings = [".toml", ".json", ".rbxl", ".rbxlx"];
    name.contains(['/', '\\']) || endings.iter().any(|ending| name.ends_with(ending))
}

/// Runs `stories` with the arguments after it.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let asked = asked(args)?;
    let target = Target::find("stories", asked.from, asked.place)?;
    let project = Project {
        alone: target.alone.clone(),
        root: target.root.clone(),
    };
    if asked.list {
        return list(project);
    }
    if let Some(folder) = &asked.screenshot {
        let gpu = asked.window.gpu();
        let shots = shot::write(project, asked.wanted, folder, gpu);
        return tell(&shots.map_err(CliError::failed)?);
    }
    let stories = Stories::new(project, asked.wanted);
    placewright_stories::shell::run(stories, asked.window).map_err(CliError::failed)
}

fn list(project: Project) -> Result<(), CliError> {
    let listing = shot::list(project).map_err(CliError::failed)?;
    let mut said = String::new();
    let mut all = |title: &str, stories: &[Found]| {
        // Writing to a String cannot fail.
        let _ = writeln!(said, "{title}");
        for story in stories {
            let _ = writeln!(said, "  {}", story.key);
        }
    };
    for book in &listing.books {
        all(&book.name, &book.stories);
        if let Some(wrong) = &book.wrong {
            eprintln!("placewright: warning: {}: {wrong}", book.name);
        }
    }
    if !listing.others.is_empty() {
        all("In no storybook", &listing.others);
    }
    crate::print(&said)
}

/// Names the files, and says what is wrong with a story.
fn tell(shots: &[Shot]) -> Result<(), CliError> {
    let mut wrong = Vec::new();
    for shot in shots {
        for line in &shot.lines {
            let level = match line.level {
                OutputLevel::Error => "error: ",
                OutputLevel::Warn => "warning: ",
                _ => "",
            };
            eprintln!("{}: {level}{}", shot.story.name, line.text);
        }
        for file in &shot.files {
            crate::print(&format!("{}\n", file.display()))?;
        }
        if shot.is_wrong() {
            wrong.push(shot.story.name.as_str());
        }
    }
    match wrong.is_empty() {
        true => Ok(()),
        false => Err(CliError::failed(format!(
            "{} of {} stories went wrong: {}",
            wrong.len(),
            shots.len(),
            wrong.join(", ")
        ))),
    }
}
