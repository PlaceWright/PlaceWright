//! Which file a module of the game is, which TypeScript it was compiled from, and where in
//! them a message says that something went wrong.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use placewright_project::Opened;
use serde_json::Value;

/// How long a chain of `extends` in `tsconfig.json` is followed.
const MOST_EXTENDS: usize = 8;

/// Where something went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct At {
    /// The script's full name in the game.
    pub script: String,
    /// A line of the compiled Luau: the compiler writes nothing that tells the line of the
    /// TypeScript.
    pub line: usize,
}

/// What a project's `tsconfig.json` says of its folders.
#[derive(Clone)]
struct Compiled {
    roots: Vec<PathBuf>,
    out: PathBuf,
}

/// The scripts of a game by their full names, each with its file where it is of a folder.
#[derive(Default)]
pub(super) struct Files {
    by_name: HashMap<String, Option<PathBuf>>,
    /// How many bytes the longest of the names has. No more of a message is looked at for
    /// one: a message may be long.
    longest: usize,
    configs: RefCell<HashMap<PathBuf, Option<Compiled>>>,
    /// The full name of what is tested, or nothing for a whole game.
    root: String,
}

impl Files {
    pub(super) fn of(opened: &Opened, root: &[String]) -> Files {
        let model = &opened.model;
        let mut by_name = HashMap::new();
        for id in model.descendants(model.root()).unwrap_or_default() {
            let is_script = ["ModuleScript", "Script", "LocalScript"]
                .iter()
                .any(|class| model.class_name(id).is_ok_and(|its| &*its == *class));
            let Some(name) = is_script.then(|| model.full_name(id).ok()).flatten() else {
                continue;
            };
            let source = opened.sources.get(&id).and_then(|it| it.of("Source"));
            let file = source.map(|origin| origin.file.to_path_buf());
            // Two of one name cannot be told apart by it.
            by_name
                .entry(name)
                .and_modify(|known| *known = None)
                .or_insert(file);
        }
        Files {
            longest: by_name.keys().map(String::len).max().unwrap_or(0),
            by_name,
            configs: RefCell::default(),
            root: root.join("."),
        }
    }

    /// The file a script is in, where the game is of a folder.
    pub(super) fn file(&self, script: &str) -> Option<&Path> {
        self.by_name.get(script)?.as_deref()
    }

    /// The TypeScript file that a script was compiled from.
    pub(super) fn source(&self, script: &str) -> Option<PathBuf> {
        let file = self.file(script)?;
        let compiled = file
            .ancestors()
            .skip(1)
            .find_map(|folder| self.config(folder))?;
        let inside = file.strip_prefix(&compiled.out).ok()?;
        let name = inside.file_name()?.to_str()?;
        let stem = name
            .strip_suffix(".luau")
            .or_else(|| name.strip_suffix(".lua"))?;
        let stem = match stem.strip_prefix("init") {
            Some(rest) if rest.is_empty() || rest.starts_with('.') => format!("index{rest}"),
            _ => stem.to_owned(),
        };
        compiled.roots.iter().find_map(|root| {
            let beside = |ending| root.join(inside).with_file_name(format!("{stem}{ending}"));
            [".ts", ".tsx"]
                .map(beside)
                .into_iter()
                .find(|path| path.is_file())
        })
    }

    fn config(&self, folder: &Path) -> Option<Compiled> {
        if let Some(known) = self.configs.borrow().get(folder) {
            return known.clone();
        }
        let found = read_config(&folder.join("tsconfig.json"));
        self.configs
            .borrow_mut()
            .insert(folder.to_owned(), found.clone());
        found
    }

    /// Takes from a message where it happened: the first line it names of the game's own,
    /// and not of a library. The lines the message starts with are taken off it.
    pub(super) fn read(&self, message: &str) -> (String, Option<At>) {
        let mut rest = message;
        let mut found: Vec<At> = Vec::new();
        // Each `error` that passes a message on puts its own position before it, so the last
        // of them is where it began.
        while let Some((at, after)) = self.leading(rest) {
            found.push(at);
            rest = after;
        }
        found.reverse();
        found.extend(rest.lines().flat_map(|line| self.within(line)));
        let at = found.into_iter().find(|at| !self.is_library(&at.script));
        (rest.to_owned(), at)
    }

    fn leading<'m>(&self, text: &'m str) -> Option<(At, &'m str)> {
        let line = text.lines().next()?;
        for (colon, _) in line.match_indices(':') {
            if colon > self.longest {
                return None;
            }
            if !self.by_name.contains_key(&line[..colon]) {
                continue;
            }
            let (number, after) = text[colon + 1..].split_once(':')?;
            let at = At {
                script: line[..colon].to_owned(),
                line: number.parse().ok()?,
            };
            return Some((at, after.trim_start_matches(' ')));
        }
        None
    }

    /// The positions in one line of a message.
    fn within<'m>(&'m self, line: &'m str) -> impl Iterator<Item = At> + 'm {
        line.match_indices(':').filter_map(move |(colon, _)| {
            let after = &line[colon + 1..];
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let number = after[..digits].parse().ok()?;
            let before = &line[..colon];
            let mut starts = colon.saturating_sub(self.longest)..colon;
            let script = starts.find_map(|start| {
                let name = before.get(start..)?;
                self.by_name.contains_key(name).then(|| name.to_owned())
            })?;
            Some(At {
                script,
                line: number,
            })
        })
    }

    fn is_library(&self, script: &str) -> bool {
        // What the compiler gives every game.
        const GIVEN: [&str; 2] = [".rbxts_include.RuntimeLib", ".rbxts_include.Promise"];
        // A package that is tested is itself among the packages.
        let inside = script.strip_prefix(self.root.as_str()).unwrap_or(script);
        inside.contains(".node_modules.") || GIVEN.iter().any(|given| script.ends_with(given))
    }
}

fn read_config(path: &Path) -> Option<Compiled> {
    let mut path = path.to_owned();
    let (mut roots, mut out) = (None, None);
    for _ in 0..MOST_EXTENDS {
        let text = std::fs::read_to_string(&path).ok()?;
        let config = placewright_project::read_json(&text).ok()?;
        let folder = path.parent()?.to_owned();
        // A path is from the file that states it.
        let whole = |value: &Value| Some(clean(&folder.join(value.as_str()?)));
        let options = &config["compilerOptions"];
        out = out.or_else(|| whole(&options["outDir"]));
        roots = roots
            .or_else(|| Some(vec![whole(&options["rootDir"])?]))
            .or_else(|| {
                let roots = options["rootDirs"].as_array()?;
                Some(roots.iter().filter_map(whole).collect())
            });
        if let (Some(roots), Some(out)) = (&roots, &out) {
            return Some(Compiled {
                roots: roots.clone(),
                out: out.clone(),
            });
        }
        let mut next = folder.join(config["extends"].as_str()?);
        if next.extension().is_none() {
            next.set_extension("json");
        }
        path = next;
    }
    None
}

/// A path without its `.` and `..`, as one given by the project reader has none.
fn clean(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                clean.pop();
            }
            part => clean.push(part),
        }
    }
    clean
}

/// A path for a person to read: from the current folder, if it is in it.
pub(super) fn shown(path: &Path) -> String {
    let here = std::env::current_dir().unwrap_or_default();
    let path = path.strip_prefix(here).unwrap_or(path);
    path.display().to_string()
}

impl Files {
    /// Where something went wrong, for a person to read.
    pub(super) fn place(&self, at: &At) -> String {
        let place = match self.file(&at.script) {
            Some(file) => format!("{}:{}", shown(file), at.line),
            None => format!("{}:{}", at.script, at.line),
        };
        match self.source(&at.script) {
            Some(source) => format!("{place} (from {})", shown(&source)),
            None => place,
        }
    }

    /// The file a person knows a script by: its TypeScript, or itself, or its name alone.
    pub(super) fn best(&self, script: &str) -> String {
        let source = self.source(script);
        let file = source.as_deref().or_else(|| self.file(script));
        file.map_or_else(|| script.to_owned(), shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Files {
        let file = |name: &str, path: &str| (name.to_owned(), Some(PathBuf::from(path)));
        Files {
            by_name: [
                file("ReplicatedStorage.TS.car.test", "/g/out/car.test.luau"),
                file("ReplicatedStorage.TS.my car", "/g/out/my car.luau"),
                file(
                    "ReplicatedStorage.rbxts_include.node_modules.@rbxts.lunit.out",
                    "/g/node_modules/@rbxts/lunit/out/init.luau",
                ),
            ]
            .into(),
            longest: 100,
            configs: RefCell::default(),
            root: String::new(),
        }
    }

    fn at(script: &str, line: usize) -> Option<At> {
        Some(At {
            script: script.to_owned(),
            line,
        })
    }

    #[test]
    fn what_a_message_starts_with_is_taken_off_and_the_librarys_line_passed_over() {
        let message = "ReplicatedStorage.rbxts_include.node_modules.@rbxts.lunit.out:570: \
                       ReplicatedStorage.TS.car.test:12: Expected 3 to equal 2";
        let (text, place) = files().read(message);
        assert_eq!(text, "Expected 3 to equal 2");
        assert_eq!(place, at("ReplicatedStorage.TS.car.test", 12));
    }

    #[test]
    fn a_position_is_found_inside_a_message_and_in_a_name_with_a_space() {
        let message =
            "it failed: at 12:30\nstack traceback:\n\tReplicatedStorage.TS.my car:7 in go";
        let (text, place) = files().read(message);
        assert_eq!(text, message);
        assert_eq!(place, at("ReplicatedStorage.TS.my car", 7));
    }

    #[test]
    fn a_message_with_no_position_is_left_as_it_is() {
        for message in [
            "",
            "no",
            "a:b: c",
            "ReplicatedStorage.TS.car.test: no line",
            ":::",
        ] {
            assert_eq!(files().read(message), (message.to_owned(), None));
        }
    }
}
