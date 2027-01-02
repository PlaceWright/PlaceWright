//! Where in the TypeScript a line of Luau came from. The roblox-ts compiler keeps no record of
//! it, so the file is told by its place in the output's folder, and the line only where a
//! single one of that file has all the words the Luau has of it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// A roblox-ts project's folders.
#[derive(Clone)]
pub(super) struct TypeScript {
    /// Of the TypeScript, and of what is made of it.
    from: PathBuf,
    to: PathBuf,
}

impl TypeScript {
    /// As the `tsconfig.json` in `folder` says, and where it does not, as roblox-ts's own
    /// templates have them.
    pub fn of(folder: &Path) -> TypeScript {
        let text = std::fs::read_to_string(folder.join("tsconfig.json"));
        let config = text
            .ok()
            .and_then(|text| placewright_project::read_json(&text).ok())
            .unwrap_or_default();
        let named = |name: &str, usual: &str| {
            let named = config["compilerOptions"][name].as_str().unwrap_or(usual);
            placewright_project::whole(&folder.join(named))
        };
        TypeScript {
            from: named("rootDir", "src"),
            to: named("outDir", "out"),
        }
    }

    /// The file that a line of a Luau file came from, and its line there where that can be
    /// told.
    pub fn source_of(&self, luau: &Path, line: usize) -> Option<(PathBuf, Option<usize>)> {
        let made = placewright_project::whole(luau);
        let inside = made.strip_prefix(&self.to).ok()?;
        let name = inside.file_name()?.to_str()?;
        let name = name
            .strip_suffix(".luau")
            .or_else(|| name.strip_suffix(".lua"))?;
        // `index` is to TypeScript what `init` is to Rojo.
        let index = match name.strip_prefix("init") {
            Some(rest) if rest.is_empty() || rest.starts_with('.') => Some(format!("index{rest}")),
            _ => None,
        };
        let names = [index, Some(name.to_owned())].into_iter().flatten();
        let files = names.flat_map(|name| [format!("{name}.ts"), format!("{name}.tsx")]);
        let source = files
            .map(|name| self.from.join(inside).with_file_name(name))
            .find(|file| file.is_file())?;
        let of = std::fs::read_to_string(&source).ok();
        let to = std::fs::read_to_string(luau).ok();
        let at = of.zip(to).and_then(|(of, to)| line_of(&of, &to, line));
        Some((source, at))
    }
}

impl TypeScript {
    /// The Luau file that a TypeScript file is compiled to, where that is there.
    pub fn made_of(&self, typescript: &Path) -> Option<PathBuf> {
        let source = placewright_project::whole(typescript);
        let inside = source.strip_prefix(&self.from).ok()?;
        let name = inside.file_name()?.to_str()?;
        let name = name
            .strip_suffix(".ts")
            .or_else(|| name.strip_suffix(".tsx"))?;
        let init = match name.strip_prefix("index") {
            Some(rest) if rest.is_empty() || rest.starts_with('.') => Some(format!("init{rest}")),
            _ => None,
        };
        let names = [init, Some(name.to_owned())].into_iter().flatten();
        let mut files = names.flat_map(|name| [format!("{name}.luau"), format!("{name}.lua")]);
        files.find_map(|name| {
            let file = self.to.join(inside).with_file_name(name);
            file.is_file().then_some(file)
        })
    }
}

/// The first line of `luau` that was made of a line of `typescript`: of that one, or of the
/// nearest after it that can be told. Gives both, the TypeScript's first.
pub(super) fn made_at(typescript: &str, luau: &str, line: usize) -> Option<(usize, usize)> {
    let lines = Lines::of(typescript);
    let made = (1..=luau.lines().count()).filter_map(|at| Some((lines.line_of(luau, at)?, at)));
    let near = made.filter(|(from, _)| (line..line + NEAR).contains(from));
    near.min()
}

/// How many lines on a breakpoint is put at most, from one that cannot be told.
const NEAR: usize = 10;

/// The names and words in a piece of code. What the compiler makes up starts with `_`.
fn words(code: &str) -> HashSet<&str> {
    let parts = code.split(|c: char| !(c.is_alphanumeric() || c == '_'));
    let named = |word: &&str| word.starts_with(|c: char| c.is_alphabetic());
    parts.filter(named).collect()
}

/// The line of `typescript` that line `line` of `luau` was made of, if only one can be.
fn line_of(typescript: &str, luau: &str, line: usize) -> Option<usize> {
    Lines::of(typescript).line_of(luau, line)
}

/// The words of a TypeScript file: all, and those of each line with code.
struct Lines<'t> {
    all: HashSet<&'t str>,
    lines: Vec<(usize, HashSet<&'t str>)>,
}

impl<'t> Lines<'t> {
    fn of(typescript: &'t str) -> Lines<'t> {
        let lines = typescript.lines().enumerate().filter(|(_, text)| {
            let start = text.trim_start();
            let other = ["import ", "//", "/*", "*"];
            !other.iter().any(|it| start.starts_with(it))
        });
        Lines {
            all: words(typescript),
            lines: lines.map(|(at, text)| (at + 1, words(text))).collect(),
        }
    }

    fn line_of(&self, luau: &str, line: usize) -> Option<usize> {
        let made = luau.lines().nth(line.checked_sub(1)?)?;
        if made.trim_start().starts_with("--") {
            return None;
        }
        let mut looked = words(made);
        // What one language has and the other writes otherwise tells nothing.
        looked.retain(|word| self.all.contains(word));
        if looked.is_empty() {
            return None;
        }
        let mut lines = self.lines.iter().filter(|(_, its)| looked.is_subset(its));
        let (only, _) = lines.next()?;
        lines.next().is_none().then_some(*only)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TYPESCRIPT: &str = r#"import { start } from "shared/start";

interface Options {
    who: string;
}
// start the game
export function greet({ who }: Options, times = 1) {
    print(`Hello from ${who}`);
    const length = who!.size();
    start(
        length,
        times,
    );
}
start();
"#;

    /// As the compiler writes it.
    const LUAU: &str = r#"-- start, as it was compiled
local start = TS.import(script, "start").start
local function greet(_param, times)
    local who = _param.who
    if times == nil then
        times = 1
    end
    print(`Hello from {who}`)
    local length = #who
    start(length, times)
end
start()
"#;

    #[test]
    fn a_line_is_told_only_where_one_alone_can_be_it() {
        let of = |line| line_of(TYPESCRIPT, LUAU, line);
        assert_eq!(of(3), Some(7));
        assert_eq!(of(8), Some(8));
        assert_eq!(of(9), Some(9));
        // Several lines have `who`, several `times`, and no one line has all of the call's.
        assert_eq!(of(4), None);
        assert_eq!(of(6), None);
        assert_eq!(of(10), None);
        // A comment, an end, nothing, and beyond the last.
        assert_eq!(of(1), None);
        assert_eq!(of(7), None);
        assert_eq!(of(0), None);
        assert_eq!(of(99), None);
    }

    #[test]
    fn a_breakpoint_goes_to_the_luau_of_its_line_or_of_one_soon_after() {
        let at = |line| made_at(TYPESCRIPT, LUAU, line);
        assert_eq!(at(8), Some((8, 8)));
        assert_eq!(at(9), Some((9, 9)));
        // The function's own line is made at line 3, and a comment is no code.
        assert_eq!(at(6), Some((7, 3)));
        // The call is of no one line, and nothing that can be told comes after it.
        assert_eq!(at(10), None);
        assert_eq!(made_at("", LUAU, 1), None);
    }

    #[test]
    fn a_file_is_found_by_where_it_was_compiled_to() {
        let game = std::env::temp_dir().join(format!("placewright-ts-{}", std::process::id()));
        for folder in ["code/shared", "made/shared"] {
            std::fs::create_dir_all(game.join(folder)).unwrap();
        }
        let config =
            "{ // ours\n \"compilerOptions\": { \"rootDir\": \"code\", \"outDir\": \"made\", } }";
        std::fs::write(game.join("tsconfig.json"), config).unwrap();
        for file in ["index.ts", "View.tsx", "main.server.ts"] {
            std::fs::write(game.join("code/shared").join(file), "go();\n").unwrap();
        }
        let of = TypeScript::of(&game);
        let found = |name: &str| {
            let luau = game.join("made/shared").join(name);
            std::fs::write(&luau, "-- made\ngo()\n").unwrap();
            let (file, line) = of.source_of(&luau, 2)?;
            Some((file.file_name()?.to_str()?.to_owned(), line))
        };
        assert_eq!(found("init.luau"), Some(("index.ts".into(), Some(1))));
        assert_eq!(found("View.luau"), Some(("View.tsx".into(), Some(1))));
        let server = Some(("main.server.ts".into(), Some(1)));
        assert_eq!(found("main.server.luau"), server);
        assert_eq!(found("Other.luau"), None);
        assert_eq!(of.source_of(&game.join("include/Promise.lua"), 1), None);
        std::fs::remove_dir_all(game).unwrap();
    }
}
