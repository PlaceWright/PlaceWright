//! Which file a script came from. The player knows a script by where it is in the tree, as
//! `ServerScriptService.Main:12`, and its developer by its file.

use std::ops::Range;
use std::path::{Path, PathBuf};

use placewright_project::{Opened, Place};

use super::typescript::{self, TypeScript};

/// What is before a script's name, where that is not the name it has in the place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Before {
    /// Nothing: it is where it was in the place.
    Nothing,
    /// A player: it is a copy in one of their containers.
    Player,
    /// A character, in Workspace.
    Character,
}

/// The containers whose contents are copied to each player, and what those are called there.
const COPIED: [(&str, Before, &str); 4] = [
    (
        "StarterPlayer.StarterPlayerScripts.",
        Before::Player,
        "PlayerScripts.",
    ),
    (
        "StarterPlayer.StarterCharacterScripts.",
        Before::Character,
        "",
    ),
    ("StarterGui.", Before::Player, "PlayerGui."),
    ("StarterPack.", Before::Player, "Backpack."),
];

#[derive(Clone, Debug)]
struct Script {
    before: Before,
    name: String,
    file: PathBuf,
    /// Whether the file is the script's text, and not a model with the script in it.
    is_text: bool,
}

/// Where a line that the player wrote says that something happened.
pub(super) struct Found {
    /// The name and the number in the line.
    pub at: Range<usize>,
    /// The file to open: the TypeScript, where its line can be told.
    pub file: PathBuf,
    pub line: Option<usize>,
    /// The file and line of the Luau, where `file` is not that.
    pub compiled: Option<(PathBuf, usize)>,
}

/// Where a script is to be stopped for a line of a file.
#[derive(Debug, PartialEq)]
pub(super) struct Stop {
    /// What its chunks are called as they run, with a `*` for a player's name.
    pub names: Vec<String>,
    /// The Luau.
    pub file: PathBuf,
    pub line: usize,
    /// The line of the TypeScript, where the file that was named is that.
    pub typescript: Option<usize>,
}

/// The scripts of a place, and the files they came from.
#[derive(Default)]
pub(super) struct Names {
    scripts: Vec<Script>,
    typescript: Vec<TypeScript>,
}

impl Names {
    /// Of a game of these places.
    pub fn of_all<'a>(places: impl Iterator<Item = &'a Names>) -> Names {
        let mut all = Names::default();
        for place in places {
            all.scripts.extend(place.scripts.iter().cloned());
            all.typescript.extend(place.typescript.iter().cloned());
        }
        all
    }

    /// Adds those of an opened place. `compiled` is the folder of the roblox-ts project it is
    /// made by.
    pub fn add_place(&mut self, opened: &Opened, compiled: Option<&Path>) {
        self.typescript.extend(compiled.map(TypeScript::of));
        for (id, source) in &opened.sources {
            let is_script = opened.model.is_a(*id, "LuaSourceContainer");
            let text = source.of("Source").filter(|_| is_script == Ok(true));
            let (Some(text), Ok(name)) = (text, opened.model.full_name(*id)) else {
                continue;
            };
            self.add(&name, &text.file, matches!(text.place, Place::File));
        }
    }

    fn add(&mut self, name: &str, file: &Path, is_text: bool) {
        let mut add = |before, name: String| {
            self.scripts.push(Script {
                before,
                name,
                file: file.to_owned(),
                is_text,
            });
        };
        add(Before::Nothing, name.to_owned());
        for (from, before, to) in COPIED {
            if let Some(rest) = name.strip_prefix(from) {
                add(before, format!("{to}{rest}"));
            }
        }
    }

    /// The line with every script and its line number in it given as a file and a line.
    pub fn in_place(&self, line: &str) -> String {
        let mut said = String::new();
        let mut from = 0;
        while let Some((at, colon, number, files)) = self.next(line, from) {
            let name = &line[at.start..colon];
            let all: Vec<String> = files
                .iter()
                .map(|script| self.position(script, name, number))
                .collect();
            said.push_str(&line[from..at.start]);
            said.push_str(&all.join(" or "));
            from = at.end;
        }
        said.push_str(&line[from..]);
        said
    }

    /// The first script in a line that is named with a line number, for a program to read.
    pub fn first(&self, line: &str) -> Option<Found> {
        let (at, _, number, scripts) = self.next(line, 0)?;
        let script = scripts.first()?;
        let luau = (script.file.clone(), number);
        // The lines of a script inside a model are not its file's.
        let (file, line, compiled) = match script.is_text {
            false => (luau.0, None, None),
            true => match self.typescript_of(script, number) {
                Some((source, Some(line))) => (source, Some(line), Some(luau)),
                _ => (luau.0, Some(number), None),
            },
        };
        Some(Found {
            at,
            file,
            line,
            compiled,
        })
    }

    /// Where the scripts of a file stop for a line of it, or why none does.
    pub fn stop(&self, file: &Path, line: usize) -> Result<Stop, &'static str> {
        let made = self.typescript.iter().find_map(|of| of.made_of(file));
        let (luau, line, typescript) = match made {
            None => (file.to_owned(), line, None),
            Some(luau) => {
                let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
                let at = typescript::made_at(&read(file), &read(&luau), line);
                let (from, line) = at.ok_or(
                    "what this line was compiled to cannot be told. Set it in the Luau instead",
                )?;
                (luau, line, Some(from))
            }
        };
        let whole = placewright_project::whole(&luau);
        // Looked up on the disk only where it may be the one.
        let last = |path: &Path| path.file_name().map(|it| it.to_ascii_lowercase());
        let its = self.scripts.iter().filter(|script| {
            script.is_text
                && last(&script.file) == last(&luau)
                && placewright_project::whole(&script.file) == whole
        });
        let mut names: Vec<String> = its
            .map(|script| match script.before {
                Before::Nothing => script.name.clone(),
                Before::Player => format!("Players.*.{}", script.name),
                Before::Character => format!("Workspace.*.{}", script.name),
            })
            .collect();
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Err("no script of this game comes from this file");
        }
        Ok(Stop {
            names,
            file: luau,
            line,
            typescript,
        })
    }

    /// Where a line of a Luau file is to be shown: the file and line of the TypeScript, where
    /// that can be told, and its own otherwise.
    pub fn shown(&self, luau: &Path, line: usize) -> (PathBuf, usize) {
        let mut all = self.typescript.iter();
        match all.find_map(|of| of.source_of(luau, line)) {
            Some((source, Some(line))) => (source, line),
            _ => (luau.to_owned(), line),
        }
    }

    /// The next script with a line number after `from`: where both are in the line, the colon
    /// between them, the number, and the scripts of that name.
    fn next(&self, line: &str, from: usize) -> Option<(Range<usize>, usize, usize, Vec<&Script>)> {
        line[from..].match_indices(':').find_map(|(colon, _)| {
            let colon = from + colon;
            let digits = line[colon + 1..].bytes().take_while(u8::is_ascii_digit);
            let end = colon + 1 + digits.count();
            let number = line[colon + 1..end].parse().ok()?;
            let (start, files) = self.before(&line[from..colon])?;
            Some((from + start..end, colon, number, files))
        })
    }

    fn typescript_of(&self, script: &Script, line: usize) -> Option<(PathBuf, Option<usize>)> {
        let mut all = self.typescript.iter();
        all.find_map(|of| of.source_of(&script.file, line))
    }

    #[cfg(test)]
    pub fn for_tests() -> Names {
        let mut names = Names::default();
        names.add(
            "ServerScriptService.Main",
            Path::new("/g/Main.server.luau"),
            true,
        );
        names
    }

    /// Where in `text` the name of a script that it ends in starts, and the scripts of that
    /// name: several, if the place has some that are called alike.
    fn before(&self, text: &str) -> Option<(usize, Vec<&Script>)> {
        let found = self.scripts.iter().filter_map(|script| {
            let start = text.strip_suffix(script.name.as_str())?.len();
            starts(&text[..start], script.before).map(|start| (start, script))
        });
        let found: Vec<(usize, &Script)> = found.collect();
        let first = found.iter().map(|(start, _)| *start).min()?;
        let found = found.into_iter().filter(|(start, _)| *start == first);
        let mut scripts: Vec<&Script> = found.map(|(_, script)| script).collect();
        scripts.sort_by(|a, b| a.file.cmp(&b.file));
        scripts.dedup_by(|a, b| a.file == b.file);
        Some((first, scripts))
    }

    fn position(&self, script: &Script, name: &str, line: usize) -> String {
        let file = short(&script.file);
        if !script.is_text {
            return format!("{name}:{line} (in {file})");
        }
        match self.typescript_of(script, line) {
            Some((source, Some(at))) => format!("{}:{at} ({file}:{line})", short(&source)),
            Some((source, None)) => format!("{} ({file}:{line})", short(&source)),
            None => format!("{file}:{line}"),
        }
    }
}

/// Where a script's whole name starts, whose own part starts at the end of `text`. None if it
/// is the end of another name.
fn starts(text: &str, before: Before) -> Option<usize> {
    let whole = |text: &str| {
        let last = text.chars().next_back();
        !last.is_some_and(|last| last.is_alphanumeric() || matches!(last, '_' | '.'))
    };
    let holder = match before {
        Before::Nothing => return whole(text).then_some(text.len()),
        Before::Player => "Players.",
        Before::Character => "Workspace.",
    };
    let start = text.rfind(holder)?;
    let player = text[start + holder.len()..].strip_suffix('.')?;
    (!player.is_empty() && !player.contains(['.', ':']) && whole(&text[..start])).then_some(start)
}

/// A path as it is said: from the folder the command is run in, where it is in that.
pub(super) fn short(path: &Path) -> String {
    let here = std::env::current_dir().unwrap_or_default();
    // Two ways to one folder may be spelled apart.
    let whole = |path: &Path| placewright_project::whole(path);
    let (here, path) = (whole(&here), whole(path));
    path.strip_prefix(here)
        .unwrap_or(&path)
        .display()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        let mut names = Names::default();
        for (name, file, is_text) in [
            ("ServerScriptService.Main", "/g/Main.server.luau", true),
            ("ReplicatedStorage.Main", "/g/shared/Main.luau", true),
            ("ServerScriptService.a b.Main", "/g/a b/Main.luau", true),
            ("Workspace.Twin", "/g/Twin.luau", true),
            ("Workspace.Twin", "/g/Twin~2.luau", true),
            ("Workspace.Bench.Seat", "/g/Bench.rbxmx", false),
            (
                "StarterPlayer.StarterPlayerScripts.Input",
                "/g/Input.client.luau",
                true,
            ),
            (
                "StarterPlayer.StarterCharacterScripts.Health",
                "/g/Health.luau",
                true,
            ),
        ] {
            names.add(name, Path::new(file), is_text);
        }
        names
    }

    /// The same with the slashes of this system.
    fn told(line: &str) -> String {
        names().in_place(line).replace('\\', "/")
    }

    /// An absolute path, with the drive it is on here.
    fn at(path: &str) -> String {
        let path = std::path::absolute(path).unwrap();
        path.display().to_string().replace('\\', "/")
    }

    #[test]
    fn an_error_names_its_file() {
        let main = at("/g/Main.server.luau");
        assert_eq!(
            told("error: ServerScriptService.Main:3: attempt to index nil: 4\n"),
            format!("error: {main}:3: attempt to index nil: 4\n")
        );
        let shared = at("/g/shared/Main.luau");
        assert_eq!(
            told("\tReplicatedStorage.Main:12 function go, ServerScriptService.Main:3\n"),
            format!("\t{shared}:12 function go, {main}:3\n")
        );
        let spaced = at("/g/a b/Main.luau");
        assert_eq!(
            told("ServerScriptService.a b.Main:3"),
            format!("{spaced}:3")
        );
    }

    #[test]
    fn a_players_copy_is_known_by_what_it_is_a_copy_of() {
        let input = at("/g/Input.client.luau");
        assert_eq!(
            told("error: Players.Player1.PlayerScripts.Input:7: no"),
            format!("error: {input}:7: no")
        );
        let health = at("/g/Health.luau");
        assert_eq!(told("Workspace.Player1.Health:2"), format!("{health}:2"));
    }

    #[test]
    fn scripts_called_alike_are_all_named_and_one_in_a_model_is_said_to_be() {
        let (one, two) = (at("/g/Twin.luau"), at("/g/Twin~2.luau"));
        assert_eq!(told("Workspace.Twin:1"), format!("{one}:1 or {two}:1"));
        let bench = at("/g/Bench.rbxmx");
        assert_eq!(
            told("Workspace.Bench.Seat:9: no"),
            format!("Workspace.Bench.Seat:9 (in {bench}): no")
        );
    }

    #[test]
    fn a_line_of_a_file_is_known_by_what_its_scripts_are_called_as_they_run() {
        let names = names();
        let stop = names.stop(Path::new("/g/Input.client.luau"), 4).unwrap();
        let called = [
            "Players.*.PlayerScripts.Input",
            "StarterPlayer.StarterPlayerScripts.Input",
        ];
        assert_eq!(
            (stop.names.as_slice(), stop.line),
            (&called.map(str::to_owned)[..], 4)
        );
        let health = names.stop(Path::new("/g/Health.luau"), 1).unwrap();
        assert!(health.names.contains(&"Workspace.*.Health".to_owned()));
        // Called alike in another folder, in a model, and none of the game's.
        for other in ["/g/other/Main.luau", "/g/Bench.rbxmx", "/g/README.md"] {
            assert!(names.stop(Path::new(other), 1).is_err(), "{other}");
        }
    }

    #[test]
    fn what_is_no_script_is_left_as_it_is() {
        for line in [
            "placewright-player: timings 12:30:05",
            "MyServerScriptService.Main:3",
            "ServerScriptService.Main: 3",
            "Workspace.Model.Other.Health:2",
            "::1:2 – :5",
            "",
        ] {
            assert_eq!(names().in_place(line), line);
        }
    }
}
