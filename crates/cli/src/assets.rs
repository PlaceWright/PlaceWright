//! `placewright-cli assets <placewright.toml>`: a project's assets, what uses each, and
//! which are used nowhere.
//!
//! `placewright-cli assets rename <placewright.toml> <path> <new path>`: gives a file of the
//! assets folder another name, in all that names it too.
//!
//! [`upload`] has `assets upload` and `assets write-ids`.

mod upload;

use std::fmt::Write as _;
use std::path::Path;

use placewright_packager::assets::{self, Asset, Files, Seen};
use placewright_packager::{naming, project, MadeId, PlaceReport, Project};

pub(crate) use upload::{owner, put_ids};

use crate::{flags, CliError};

pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    match args.split_first() {
        Some((first, rest)) if first == "rename" => rename(rest),
        Some((first, rest)) if first == "upload" => upload::upload(rest),
        Some((first, rest)) if first == "write-ids" => upload::write_ids(rest),
        _ => list(args),
    }
}

/// Reads a project whose places may have no ids yet.
fn read(path: &str) -> Result<Project, CliError> {
    project::read_unfinished(Path::new(path)).map_err(|why| CliError::failed(why.to_string()))
}

/// What a project's places name and its assets folder holds, with the lines that make names
/// only as the game runs.
fn look(project: &Project) -> Result<(Vec<Asset>, Files, Vec<MadeId>), CliError> {
    let reports: Result<Vec<PlaceReport>, String> = (project.places.iter())
        .map(|place| Ok(placewright_packager::inspect_entry(project, place)?.1))
        .collect();
    let reports = reports.map_err(CliError::failed)?;
    let (list, files) =
        assets::of_project(project, &reports, &mut Seen::default()).map_err(CliError::failed)?;
    let mut made = assets::made(project, &reports);
    made.extend(files.made());
    Ok((list, files, made))
}

fn list(args: &[String]) -> Result<(), CliError> {
    let mut path = None;
    for arg in args {
        flags::path("assets: ", &mut path, arg)?;
    }
    let path =
        path.ok_or_else(|| CliError::usage(format!("assets: give a {}", project::FILE_NAME)))?;
    let project = read(path)?;
    let (list, files, made) = look(&project)?;
    let (used, unused): (Vec<_>, Vec<_>) = list
        .iter()
        .partition(|asset| !asset.uses.is_empty() || asset.added);
    let mut text = String::new();
    // Writing to a String cannot fail.
    let _ = writeln!(text, "assets that are used: {}", used.len());
    for asset in used {
        let _ = writeln!(text, "  {asset}");
    }
    let _ = writeln!(text, "used nowhere: {}", unused.len() + files.unnamed.len());
    for asset in unused {
        let _ = writeln!(text, "  {asset}");
    }
    for name in &files.unnamed {
        let _ = writeln!(text, "  {name}: not a file an asset can be");
    }
    for made in &made {
        let _ = writeln!(text, "{}: {made}", made.what());
    }
    for note in files.notes() {
        let _ = writeln!(text, "warning: {note}");
    }
    upload::stands(&project, &files, &mut text)?;
    crate::print(&text)
}

/// A file's path, given as it is written in the game or as the folder has it.
fn plain(path: &str) -> String {
    let path = placewright_core::value::asset::project_path(path).unwrap_or(path);
    path.to_owned()
}

fn rename(args: &[String]) -> Result<(), CliError> {
    let [path, from, to] = args else {
        return Err(CliError::usage(format!(
            "assets rename: give a {}, the file's path in the assets folder and its new one",
            project::FILE_NAME
        )));
    };
    let project = read(path)?;
    let plan = naming::rename(&project, &plain(from), &plain(to)).map_err(CliError::failed)?;
    plan.apply().map_err(CliError::failed)?;
    let mut text = String::new();
    for (from, to) in &plan.moves {
        let _ = writeln!(text, "{} is now {}", from.display(), to.display());
    }
    for edit in &plan.edits.files {
        let _ = writeln!(
            text,
            "changed {} in {}",
            times(edit.turned),
            edit.path.display()
        );
    }
    for left in &plan.edits.left {
        let _ = writeln!(text, "look at {left}");
    }
    crate::print(&text)
}

fn times(count: usize) -> String {
    match count {
        1 => "1 name".to_owned(),
        count => format!("{count} names"),
    }
}
