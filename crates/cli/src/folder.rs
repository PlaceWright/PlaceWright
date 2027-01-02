//! `placewright-cli import <place> <folder> [--group-loose-parts] [--over] [--list]`: writes
//! a place file out as a project folder.

use std::fmt::Write as _;
use std::path::Path;

use placewright_project::{Folder, Options, LOOSE_PARTS};

use crate::{flags, CliError};

/// Runs `import` with the arguments after it.
pub(crate) fn import(args: &[String]) -> Result<(), CliError> {
    let (mut place, mut folder) = (None, None);
    let (mut group, mut over, mut list) = (false, false, false);
    for arg in args {
        match arg.as_str() {
            "--group-loose-parts" => group = true,
            "--over" => over = true,
            "--list" => list = true,
            other if place.is_none() => flags::path("import: ", &mut place, other)?,
            other => flags::path("import: ", &mut folder, other)?,
        }
    }
    let (Some(place), Some(folder)) = (place, folder) else {
        return Err(CliError::usage("import: give a place file and a folder"));
    };
    let bytes = crate::read_file(place)?;
    let dom = placewright_place::read_dom(&bytes)
        .map_err(|why| CliError::failed(format!("cannot load `{place}`: {why}")))?;
    let name = Path::new(place).file_stem().unwrap_or_default();
    let options = Options {
        name: name.to_string_lossy().into_owned(),
        group_loose_parts: group,
    };
    let files = Folder::of_place(dom, &placewright_classdata::class_db(), &options);
    let to = Path::new(folder);
    let changes = files.changes(to);
    let mut said = String::new();
    // Writing to a String cannot fail.
    if list {
        for path in &changes {
            let _ = writeln!(said, "{}", path.display());
        }
    } else {
        let failed = |why: placewright_project::Problem| CliError::failed(why.to_string());
        let others = files.write(to, over).map_err(failed)?;
        let _ = writeln!(said, "wrote {} files in {folder}", changes.len());
        for path in others {
            eprintln!(
                "placewright: note: {} was there before, and is part of the project still",
                path.display()
            );
        }
    }
    crate::print(&said)?;
    for note in &files.notes {
        eprintln!("placewright: note: {note}");
    }
    if files.loose_parts > LOOSE_PARTS {
        eprintln!(
            "placewright: note: {} parts are directly in Workspace, with a file each. \
             --group-loose-parts puts them in one model, if no script looks for them \
             where they are",
            files.loose_parts
        );
    }
    Ok(())
}
