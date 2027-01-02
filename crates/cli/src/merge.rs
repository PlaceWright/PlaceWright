//! `placewright-cli merge-file [--path <name>] <common> <ours> <theirs>`: joins three
//! versions of a world file and writes the result over ours, as git asks of a merge driver.

use std::fmt::Write as _;
use std::path::Path;

use placewright_project::merge::merge;

use crate::{flags, CliError};

/// More than this many clashes are only counted.
const MOST: usize = 50;

/// Runs the command with the arguments after it.
pub(crate) fn command(args: &[String]) -> Result<(), CliError> {
    let mut named = None;
    let (mut common, mut ours, mut theirs) = (None, None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--path" => {
                let needs = "merge-file: --path needs the name of the file";
                named = Some(flags::value(&mut rest, needs)?);
            }
            other if common.is_none() => flags::path("merge-file: ", &mut common, other)?,
            other if ours.is_none() => flags::path("merge-file: ", &mut ours, other)?,
            other => flags::path("merge-file: ", &mut theirs, other)?,
        }
    }
    let (Some(common), Some(ours), Some(theirs)) = (common, ours, theirs) else {
        return Err(CliError::usage(
            "merge-file: give the common version, ours and theirs",
        ));
    };
    let name = named.unwrap_or(ours);
    let versions = [
        crate::read_file(common)?,
        crate::read_file(ours)?,
        crate::read_file(theirs)?,
    ];
    let classes = placewright_classdata::class_db();
    let failed = |why: placewright_project::Problem| CliError::failed(why.to_string());
    let versions = versions.each_ref().map(Vec::as_slice);
    let merge = merge(Path::new(name), versions, &classes).map_err(failed)?;
    if merge.open() > 0 {
        let clashes = merge.questions();
        let mut said = format!("`{name}` is not joined, and ours is as it was. Both changed:");
        for clash in clashes.iter().take(MOST) {
            // Writing to a String cannot fail.
            let _ = write!(said, "\n  {clash}");
        }
        if clashes.len() > MOST {
            let _ = write!(said, "\n  and {} more", clashes.len() - MOST);
        }
        return Err(CliError::failed(said));
    }
    merge.write(Path::new(ours)).map_err(failed)?;
    for moved in merge.moved_slots() {
        eprintln!(
            "placewright: note: material slot {} of theirs is now {} in `{name}`, since ours has \
             another material there. Change any script that names it by its number",
            moved.from, moved.to
        );
    }
    let borders = merge.borders();
    if let Some(first) = borders.first() {
        let [x, y, z] = first.low().map(|at| at * 4);
        let more = match borders.len() {
            1 => String::new(),
            count => format!(", and at {} other places", count - 1),
        };
        eprintln!(
            "placewright: note: the ground of both sides meets in `{name}` at {x}, {y}, \
             {z}{more}. Look whether it has a step there"
        );
    }
    Ok(())
}
