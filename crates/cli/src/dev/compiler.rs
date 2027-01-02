//! The compiler of a roblox-ts project, which `dev` runs beside the game: the project's own,
//! from its `node_modules`, watching its TypeScript.
//!
//! It is a program out of the game's folder, so the person is asked once whether they trust
//! that folder. Its words are handed on as they come, and read for when it starts and ends
//! its work, as a game is not started on half of what it writes.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::Sender;

use placewright_native::leash::{self, Leashed};
use placewright_native::trust::Trusted;
use placewright_project::Alone;

use super::link::{By, Link};
use super::player::hand_on;
use super::{say, Event};
use crate::CliError;

const PACKAGE: &str = "roblox-ts";
const COMMAND: &str = "rbxtsc";

/// What the compiler is heard to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Heard {
    Working,
    Done { errors: usize },
}

pub(super) struct Compiler {
    program: Leashed,
}

impl Compiler {
    pub fn has_ended(&mut self) -> bool {
        !matches!(self.program.child().try_wait(), Ok(None))
    }
}

/// Starts the compiler of a place's game, if it has one and the person trusts its folder.
pub(super) fn of(
    alone: &Alone,
    trusts: bool,
    events: &Sender<Event>,
    link: &Link,
) -> Result<Option<Compiler>, CliError> {
    let Some(folder) = project_of(alone) else {
        return Ok(None);
    };
    let program = program_of(&folder)?;
    if !is_trusted(&alone.folder, trusts)? {
        say("the folder is not trusted, so the game runs as it was last compiled");
        return Ok(None);
    }
    let mut command = leash::command("node");
    command.arg(&program).arg("-w").current_dir(&folder);
    let place = placewright_project::project_file(&alone.place);
    if placewright_project::is_project(&place) {
        let place = std::path::absolute(&place).unwrap_or(place);
        command.arg("--rojo").arg(place);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut program = leash::start(&mut command).map_err(|why| {
        CliError::failed(match why.kind() {
            io::ErrorKind::NotFound => {
                "this is a roblox-ts project, whose compiler needs Node.js. Install it from \
                 https://nodejs.org"
                    .to_owned()
            }
            _ => format!("the roblox-ts compiler cannot be started: {why}"),
        })
    })?;
    say("compiling with roblox-ts");
    let coloured = placewright_native::stderr::shows_colour();
    let child = program.child();
    if let Some(out) = child.stdout.take() {
        let (events, link, folder) = (events.clone(), link.clone(), folder.clone());
        hand_on(out, move |line| {
            let line = String::from_utf8_lossy(line);
            let plain = without_colour(&line);
            pass_on(if coloured { &line } else { &plain });
            link.compiler(&folder, &plain);
            if let Some(heard) = heard(&plain) {
                if heard == Heard::Working {
                    link.clear(By::Compiler);
                }
                let _ = events.send(Event::Compiler(heard));
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        hand_on(err, |line| pass_on(&String::from_utf8_lossy(line)));
    }
    Ok(Some(Compiler { program }))
}

/// Hands a line on to standard error, where the game's errors are too.
fn pass_on(line: &str) {
    let _ = io::stderr().write_all(line.as_bytes());
}

/// The folder of the roblox-ts project that a place is made by: the nearest with a
/// `tsconfig.json` and a `package.json` that wants roblox-ts, from the place's folder up to
/// its game's.
pub(super) fn project_of(alone: &Alone) -> Option<PathBuf> {
    let file = placewright_project::project_file(&alone.place);
    let file = std::path::absolute(file).ok()?;
    let inside = file.ancestors().skip(1);
    let inside = inside.take_while(|folder| folder.starts_with(&alone.folder));
    let mut folders = inside.chain([alone.folder.as_path()]);
    folders.find(|folder| wants_it(folder)).map(Path::to_owned)
}

fn wants_it(folder: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(folder.join("package.json")) else {
        return false;
    };
    let package: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let mut lists = ["devDependencies", "dependencies", "peerDependencies"].into_iter();
    let wants = lists.any(|list| package[list].get(PACKAGE).is_some());
    wants && folder.join("tsconfig.json").is_file()
}

/// The compiler's own file, as installed for the project in `folder` or above it.
fn program_of(folder: &Path) -> Result<PathBuf, CliError> {
    let installed = folder.ancestors().find_map(|folder| {
        let package = folder.join("node_modules").join(PACKAGE);
        let text = std::fs::read_to_string(package.join("package.json")).ok()?;
        let says: serde_json::Value = serde_json::from_str(&text).ok()?;
        let program = says["bin"][COMMAND].as_str().or(says["bin"].as_str())?;
        Some(package.join(program)).filter(|program| program.is_file())
    });
    installed.ok_or_else(|| {
        CliError::failed(format!(
            "this is a roblox-ts project, and its compiler is not installed. Run `npm install` \
             in {}",
            folder.display()
        ))
    })
}

/// Whether programs of the game in `folder` may be run, asking if that is not known.
fn is_trusted(folder: &Path, trusts: bool) -> Result<bool, CliError> {
    let trusted = Trusted::of_user();
    if trusted.as_ref().is_some_and(|known| known.has(folder)) {
        return Ok(true);
    }
    let shown = folder.display();
    if !trusts {
        if !io::stdin().is_terminal() {
            return Err(CliError::failed(format!(
                "{shown} has a compiler of its own, a program that can do anything on this \
                 computer, and you have not said that you trust the folder. Give --trust if you do"
            )));
        }
        let _ = write!(
            io::stderr(),
            "This game is made with roblox-ts. To compile it, a program out of its own folder is \
             run,\nwhich can do anything on this computer:\n  {shown}\nDo you trust what is in \
             that folder? [y/N] "
        );
        let mut answer = String::new();
        let _ = io::stdin().lock().read_line(&mut answer);
        if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
            return Ok(false);
        }
    }
    // Trusted now, and if it cannot be remembered, asked about again the next time.
    if let Some(Err(why)) = trusted.map(|known| known.add(folder)) {
        say(&format!("warning: {why}"));
    }
    Ok(true)
}

/// What a line of the compiler's, with no colours, tells of its work.
fn heard(line: &str) -> Option<Heard> {
    if line.contains("Starting compilation in watch mode")
        || line.contains("Starting incremental compilation")
    {
        return Some(Heard::Working);
    }
    let (before, _) = line.split_once(". Watching for file changes")?;
    let (_, found) = before.split_once("Found ")?;
    let errors = found.split(' ').next()?.parse().ok()?;
    Some(Heard::Done { errors })
}

/// A line without the codes that colour it on a terminal.
fn without_colour(line: &str) -> String {
    let mut plain = String::new();
    let mut parts = line.split("\u{1b}[");
    plain.push_str(parts.next().unwrap_or_default());
    for part in parts {
        let end = part.find(|c: char| c.is_ascii_alphabetic());
        plain.push_str(end.map_or("", |end| &part[end + 1..]));
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines as roblox-ts 3.0.0 writes them to a pipe.
    #[test]
    fn the_compiler_is_heard_to_start_and_to_end() {
        let of = |line: &str| heard(&without_colour(line));
        let begins = "[\u{1b}[90m2:04:17 PM\u{1b}[0m] Starting compilation in watch mode...\r\n";
        assert_eq!(of(begins), Some(Heard::Working));
        let again = "[\u{1b}[90m2:04:24 PM\u{1b}[0m] File change detected. Starting incremental \
                     compilation...\r\n";
        assert_eq!(of(again), Some(Heard::Working));
        for (said, errors) in [("0 errors", 0), ("1 error", 1), ("12 errors", 12)] {
            let line = format!(
                "[\u{1b}[90m2:04:25 PM\u{1b}[0m] Found {said}. Watching for file changes.\r\n"
            );
            assert_eq!(of(&line), Some(Heard::Done { errors }));
        }
        let error = "\u{1b}[96msrc/a.ts\u{1b}[0m:\u{1b}[93m16\u{1b}[0m:\u{1b}[93m7\u{1b}[0m - \
                     \u{1b}[91merror\u{1b}[0m\u{1b}[90m TS2322: \u{1b}[0mType 'string'\r\n";
        assert_eq!(
            without_colour(error),
            "src/a.ts:16:7 - error TS2322: Type 'string'\r\n"
        );
        assert_eq!(of(error), None);
    }
}
