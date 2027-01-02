//! `placewright-cli sourcemap [<placewright.toml | place>] [--place <id>]
//! [--output <file>] [--include-non-scripts]`: writes which file each instance came from,
//! as the Luau language server reads it. The options are called what Rojo calls them.

use std::path::{Path, PathBuf};

use placewright_packager::project::FILE_NAME;

use crate::{flags, folder, CliError};

/// Runs the command with the arguments after `sourcemap`.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let (mut from, mut id, mut output, mut everything) = (None, None, None, false);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--place" => {
                let needs = "sourcemap: --place needs the id of a place";
                let given = flags::value(&mut rest, needs)?;
                id = Some(given.parse().map_err(|_| CliError::usage(needs))?);
            }
            "--output" | "-o" => {
                output = Some(flags::value(&mut rest, "sourcemap: --output needs a file")?);
            }
            "--include-non-scripts" => everything = true,
            other => flags::path("sourcemap: ", &mut from, other)?,
        }
    }
    let mut from = PathBuf::from(from.unwrap_or("."));
    if from.join(FILE_NAME).is_file() {
        from.push(FILE_NAME);
    }
    let place = if folder::has_ending(&from, "toml") {
        folder::place_of(&from, id)?
    } else if id.is_some() {
        return Err(CliError::usage(
            "sourcemap: --place is for a placewright.toml, which has several places",
        ));
    } else {
        placewright_project::alone(&from)
    };
    let opened = crate::open_place(&place)?;
    // Paths are from the folder of the map, where what reads it looks for them.
    let output = output.map(Path::new);
    let folder = match output {
        Some(file) => file.parent().unwrap_or(Path::new("")),
        None => from.parent().filter(|_| !from.is_dir()).unwrap_or(&from),
    };
    let folder = match folder.as_os_str().is_empty() {
        true => Path::new("."),
        false => folder,
    };
    let folder = placewright_project::whole(folder);
    let map = placewright_project::sourcemap(&opened, &place, &folder, everything);
    let Some(file) = output else {
        return crate::print(&map);
    };
    // One that is the same is left alone, as whoever watches it would read it all again.
    if std::fs::read(file).is_ok_and(|was| was == map.as_bytes()) {
        return Ok(());
    }
    placewright_native::files::write(file, map.as_bytes()).map_err(CliError::failed)
}
