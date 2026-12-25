//! `placewright-cli check <placewright.toml | place>`: reads a project file, or a place
//! file alone, and says what it found.
//!
//! `placewright-cli build <placewright.toml> [--out <folder>] [--runtimes <folder>]`: bakes
//! the project's packs and makes its outputs from them and the prebuilt runtimes.
//!
//! Both are faces on `placewright-packager`, which does the work.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use placewright_packager::assets::{self, Seen};
use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::project::{PlaceEntry, Saves};
use placewright_packager::{project, Hosting, Project};
use placewright_roles::BUILD_ID;

use crate::{flags, CliError};

/// Whether a path names a project file rather than a place.
fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
}

/// The folders `build` is given.
#[derive(Default)]
struct Folders {
    out: Option<PathBuf>,
    runtimes: Option<PathBuf>,
}

/// Takes the one path a command needs, and `--out` and `--runtimes` where the
/// command allows them.
fn arguments(
    command: &str,
    args: &[String],
    allow_out: bool,
) -> Result<(PathBuf, Folders), CliError> {
    let mut path = None;
    let mut folders = Folders::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" | "--runtimes" if allow_out => {
                let needs = format!("{command}: `{arg}` needs a folder");
                let folder = Some(PathBuf::from(flags::value(&mut rest, &needs)?));
                if arg == "--out" {
                    folders.out = folder;
                } else {
                    folders.runtimes = folder;
                }
            }
            other => flags::path(&format!("{command}: "), &mut path, other)?,
        }
    }
    let path =
        path.ok_or_else(|| CliError::usage(format!("{command}: give a {}", project::FILE_NAME)))?;
    Ok((PathBuf::from(path), folders))
}

fn read_project(path: &Path) -> Result<Project, CliError> {
    project::read(path).map_err(|error| CliError::failed(error.to_string()))
}

/// Runs `check`.
pub(crate) fn check(args: &[String]) -> Result<(), CliError> {
    let (path, _) = arguments("check", args, false)?;
    if !is_project(&path) {
        let (_, report) = placewright_packager::inspect(&path).map_err(CliError::failed)?;
        return crate::print(&report.to_string());
    }
    // Places whose ids are not known yet are what `check` helps with.
    let project =
        project::read_unfinished(&path).map_err(|error| CliError::failed(error.to_string()))?;
    let mut text = describe(&project);
    if let Some(path) = project.translations_path() {
        placewright_packager::translations::read(&path).map_err(CliError::failed)?;
    }
    let mut reports = Vec::new();
    for place in &project.places {
        let (_, report) =
            placewright_packager::inspect(&project.place_path(place)).map_err(CliError::failed)?;
        let _ = write!(text, "\n{}: {report}", named(place));
        reports.push(report);
    }
    let ids = placewright_packager::place_ids::report(&project, &reports);
    if !ids.is_empty() {
        let _ = write!(text, "\n{ids}");
    }
    let (list, files) =
        assets::of_project(&project, &reports, &mut Seen::default()).map_err(CliError::failed)?;
    let _ = writeln!(
        text,
        "\nassets: {}, their files in {}",
        list.len(),
        project.assets_folder().display()
    );
    for asset in &list {
        let _ = writeln!(text, "  {asset}");
    }
    for name in &files.unnamed {
        let _ = writeln!(text, "  {name}: not named for an asset, so not used");
    }
    for made in files.made() {
        let _ = writeln!(text, "asset id made as the script runs: {made}");
    }
    for number in files.refused() {
        let _ = writeln!(text, "not taken as an asset id: {number}");
    }
    crate::print(&text)
}

/// A place by its id, or as one that has none yet.
fn named(place: &PlaceEntry) -> String {
    match place.id {
        project::NO_ID => "place with no id".to_owned(),
        id => format!("place {id}"),
    }
}

/// What a project file says, a line a field.
fn describe(project: &Project) -> String {
    let mut text = format!(
        "{}: the game `{}`, id {}\n",
        project.path.display(),
        project.name,
        project.game_id
    );
    let key = project.key_folder();
    let made = key.join("game-key.pem").is_file();
    let _ = writeln!(
        text,
        "game key: {} ({})",
        key.display(),
        if made {
            "made"
        } else {
            "not made yet: the first build of a hosted output makes it"
        }
    );
    for place in &project.places {
        let _ = writeln!(
            text,
            "{}: {}{}, at most {} players a server",
            named(place),
            place.file.display(),
            if place.start { ", the start place" } else { "" },
            place.max_players
        );
    }
    let o = project.outputs;
    let mut outputs = Vec::new();
    if o.standalone {
        outputs.push(if o.attach {
            "single player (pack attached)"
        } else {
            "single player"
        });
    }
    for (on, name) in [
        (o.client, "client"),
        (o.server, "server"),
        (o.browser, "browser"),
    ] {
        if on {
            outputs.push(name);
        }
    }
    let _ = writeln!(text, "outputs: {}", outputs.join(", "));
    for (ids, what) in [
        (&project.extra_ids, "asset ids added by hand"),
        (&project.skipped_ids, "possible asset ids left out"),
    ] {
        if !ids.is_empty() {
            let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
            let _ = writeln!(text, "{what}: {}", ids.join(", "));
        }
    }
    if o.client || o.server {
        let joined = project.coordinator.as_deref().unwrap_or("not given");
        let _ = writeln!(text, "players join at: {joined}");
        match project.hosting {
            Hosting::Run => {
                let _ = writeln!(text, "hosting: one machine (`placewright-server run`)");
            }
            Hosting::Agents => {
                let _ = writeln!(
                    text,
                    "hosting: many machines (`placewright-server coordinator` on one, `agent` \
                     on each host machine), the hosts joining at {}",
                    project.hosts_join().unwrap_or("not given")
                );
            }
        }
        let _ = writeln!(
            text,
            "server saves: {} in the server's folder",
            project.saves_folder()
        );
    }
    let _ = writeln!(
        text,
        "icon: {}",
        project
            .icon
            .as_ref()
            .map_or_else(|| "none".to_owned(), |icon| icon.display().to_string())
    );
    if let Some(file) = &project.translations {
        let _ = writeln!(text, "translations: {}", file.display());
    }
    let _ = writeln!(text, "version: {}", project.version());
    let player_saves = match &project.player_saves {
        None => format!(
            "in the player's application data, in a folder named `{}`",
            project.name
        ),
        Some(Saves::Data(folder)) => {
            format!("in the player's application data, in `{folder}`")
        }
        Some(Saves::Beside(folder)) => format!("beside the game's exe, in `{folder}`"),
    };
    let _ = writeln!(text, "player saves: {player_saves}");
    let _ = writeln!(
        text,
        "core menu: {}",
        if project.options.hide_core_menu {
            "hidden"
        } else {
            "shown"
        }
    );
    let _ = writeln!(
        text,
        "starts: {}",
        if project.options.fullscreen {
            "fullscreen"
        } else {
            "in a window"
        }
    );
    let has = |on: bool| if on { "yes" } else { "no" };
    let _ = writeln!(text, "chat: {}", has(project.options.chat));
    let _ = writeln!(text, "player list: {}", has(project.options.player_list));
    for note in &project.notes {
        let why = if note.later {
            "kept for a later version, not acted on yet"
        } else {
            "not a field this version knows; kept as written. Check its spelling"
        };
        let _ = writeln!(text, "note: line {}: `{}` is {why}", note.line, note.field);
    }
    text
}

/// Runs `build`.
pub(crate) fn build(args: &[String]) -> Result<(), CliError> {
    let (path, folders) = arguments("build", args, true)?;
    if !is_project(&path) {
        return Err(CliError::usage(format!(
            "build: `{}` is not a project file; give a {}",
            path.display(),
            project::FILE_NAME
        )));
    }
    let project = read_project(&path)?;
    let out = folders.out.unwrap_or_else(|| project.out_folder());
    let runtimes = match folders.runtimes {
        Some(folder) => Runtimes { folder },
        None => Runtimes::beside_this_program(),
    };
    runtimes.check(BUILD_ID).map_err(CliError::failed)?;
    let built = placewright_packager::build(&project, BUILD_ID, &mut |progress| {
        eprintln!("{progress}");
    })
    .map_err(CliError::failed)?;
    let written = outputs::write(&project, &built, &runtimes, &out).map_err(CliError::failed)?;
    let mut text = String::new();
    for line in outputs::report(&built, &written) {
        let _ = writeln!(text, "{line}");
    }
    crate::print(&text)
}
