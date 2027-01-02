//! `placewright-cli import <place> <folder> [--group-loose-parts] [--over] [--list]`: writes
//! a place file out as a project folder.
//!
//! `placewright-cli export <placewright.toml | .project.json> [--place <id>]
//! [--user <id> | --group <id>] <file>`: writes a project folder as a place file, with the
//! ids that the game's own assets have on Roblox in place of their paths.

use std::fmt::Write as _;
use std::path::Path;

use placewright_packager::project;
use placewright_project::{Alone, Folder, Options, LOOSE_PARTS};

use crate::{assets, flags, CliError};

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

/// Runs `export` with the arguments after it.
pub(crate) fn export(args: &[String]) -> Result<(), CliError> {
    let (mut from, mut file, mut id, mut to) = (None, None, None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if assets::owner("export: ", arg, &mut rest, &mut to)? {
            continue;
        }
        match arg.as_str() {
            "--place" => {
                let needs = "export: --place needs the id of a place";
                let given = flags::value(&mut rest, needs)?;
                id = Some(given.parse().map_err(|_| CliError::usage(needs))?);
            }
            other if from.is_none() => flags::path("export: ", &mut from, other)?,
            other => flags::path("export: ", &mut file, other)?,
        }
    }
    let (Some(from), Some(file)) = (from, file) else {
        return Err(CliError::usage(
            "export: give a project file and the place file to write",
        ));
    };
    let from = Path::new(from);
    let is_game = has_ending(from, "toml");
    let alone = if is_game {
        place_of(from, id)?
    } else if to.is_some() {
        return Err(CliError::usage(
            "export: --user and --group are for a placewright.toml, which has assets",
        ));
    } else if id.is_some() {
        return Err(CliError::usage(
            "export: --place is for a placewright.toml, which has several places",
        ));
    } else {
        placewright_project::alone(from)
    };
    let place = &alone.place;
    if has_ending(place, "rbxl") || has_ending(place, "rbxlx") {
        let place = place.display();
        return Err(CliError::failed(format!(
            "`{place}` is a place file already, and no project folder"
        )));
    }
    let whole = |path: &Path| path.canonicalize().ok();
    let world = alone.world.as_deref().and_then(whole);
    if world.is_some() && world == whole(Path::new(file)) {
        return Err(CliError::failed(format!(
            "`{file}` is the place file that the place takes its world from, and would be \
             written over. Give another name"
        )));
    }
    let failed = |why: placewright_project::Problem| CliError::failed(why.to_string());
    let classes = placewright_classdata::class_db();
    let mut project = alone.read(&classes).map_err(failed)?;
    if is_game {
        assets::put_ids(from, to, &mut project)?;
    }
    let written = project.write_place(&classes, Path::new(file));
    for warning in &project.warnings {
        eprintln!("placewright: warning: {warning}");
    }
    written.map_err(failed)?;
    crate::print(&format!("wrote {} to {file}\n", place.display()))
}

pub(crate) fn has_ending(path: &Path, ending: &str) -> bool {
    path.extension()
        .is_some_and(|its| its.eq_ignore_ascii_case(ending))
}

/// A game's place of this id, or its start place.
pub(crate) fn place_of(game: &Path, id: Option<u64>) -> Result<Alone, CliError> {
    places_of(game, id).map(|(mut places, this)| places.swap_remove(this))
}

/// All of a game's places, and which of them is the one in this file or folder.
pub(crate) fn places_with(game: &Path, place: &Path) -> Result<(Vec<Alone>, usize), CliError> {
    let game = project::read_unfinished(game).map_err(|why| CliError::failed(why.to_string()))?;
    let places = alone_of(&game);
    let is = |it: &Alone| placewright_project::is_same(&it.place, place);
    let this = places.iter().position(is);
    let this = this.ok_or_else(|| {
        CliError::failed(format!("`{}` is no place of the game", place.display()))
    })?;
    Ok((places, this))
}

/// All of a game's places, and which of them is the one of this id, or the start place.
pub(crate) fn places_of(game: &Path, id: Option<u64>) -> Result<(Vec<Alone>, usize), CliError> {
    let game = project::read_unfinished(game).map_err(|why| CliError::failed(why.to_string()))?;
    let is = |place: &project::PlaceEntry| id.map_or(place.start, |id| place.id == id);
    let this = game.places.iter().position(is).ok_or_else(|| {
        let ids: Vec<String> = game.places.iter().map(|it| it.id.to_string()).collect();
        let ids = ids.join(", ");
        CliError::failed(match id {
            Some(id) => format!("the game has no place {id}. Its places are {ids}"),
            None => format!("the game has no start place. Give --place one of {ids}"),
        })
    })?;
    Ok((alone_of(&game), this))
}

fn alone_of(game: &project::Project) -> Vec<Alone> {
    let places = game.places.iter().map(|entry| {
        let mut alone = placewright_project::alone(&game.place_path(entry));
        // Another place of the game may be of the same folder.
        alone.world = game.world_path(entry);
        alone
    });
    places.collect()
}
