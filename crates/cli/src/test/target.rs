//! What is tested: a place of a game, a place alone, or a roblox-ts package, which has none
//! and is put in one made for it.

use std::path::{Path, PathBuf};

use placewright_project::{Alone, Opened};
use serde_json::{json, Map, Value};

use crate::folder::{has_ending, place_of};
use crate::CliError;

const GAME: &str = "placewright.toml";
const PACKAGE: &str = "package.json";
const MODULES: &str = "node_modules";

/// The scopes whose packages roblox-ts games use, whatever `tsconfig.json` says.
const SCOPES: [&str; 2] = ["@rbxts", "@rbxts-js"];

pub(crate) struct Target {
    pub alone: Alone,
    /// The names that lead from the game to the instance whose tests are run.
    pub root: Vec<String>,
    /// Kept for as long as the place may be opened.
    _project: Option<Made>,
}

/// A file that goes when this does.
struct Made(PathBuf);

impl Drop for Made {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Target {
    /// What a path names: a `placewright.toml`, a place, a `package.json`, or a folder with
    /// one of them. With none, the current folder.
    /// `command` is the one that asks.
    pub(crate) fn find(
        command: &str,
        path: Option<&str>,
        place: Option<u64>,
    ) -> Result<Target, CliError> {
        let given = PathBuf::from(path.unwrap_or("."));
        let path = if given.is_dir() {
            in_folder(command, &given)?
        } else {
            given
        };
        if has_ending(&path, "toml") {
            return Ok(Target::of_place(place_of(&path, place)?));
        }
        if place.is_some() {
            return Err(CliError::usage(format!(
                "{command}: --place is for a placewright.toml, which has several places"
            )));
        }
        if path.file_name().is_some_and(|name| name == PACKAGE) {
            return Target::of_package(&path);
        }
        Ok(Target::of_place(placewright_project::alone(&path)))
    }

    fn of_place(alone: Alone) -> Target {
        Target {
            alone,
            root: Vec::new(),
            _project: None,
        }
    }

    /// A package is given the place its own users would have: the compiler's `include`, the
    /// packages it uses, and itself among them.
    fn of_package(file: &Path) -> Result<Target, CliError> {
        let file = std::path::absolute(file).unwrap_or_else(|_| file.to_owned());
        let folder = file.parent().unwrap_or(Path::new("")).to_owned();
        let package = json_file(&file)?;
        let name = package["name"].as_str().unwrap_or_default();
        let (scope, name) = name.split_once('/').unwrap_or((SCOPES[0], name));
        if name.is_empty() {
            let why = format!("{}: the package has no name", file.display());
            return Err(CliError::failed(why));
        }
        let main = package["main"].as_str().unwrap_or_default();
        let main = Path::new(main.trim_start_matches("./"));
        let out = main.iter().next().and_then(|first| first.to_str());
        let out = out.filter(|out| !out.contains('.')).unwrap_or("out");
        if !folder.join(out).is_dir() {
            return Err(CliError::failed(format!(
                "{} is not there. Compile the package first, with `npx rbxtsc`",
                folder.join(out).display()
            )));
        }
        // In a repository of several packages, what they share is in a folder above.
        let above = |path: &str| {
            let mut above = folder.ancestors().map(|folder| folder.join(path));
            above.find(|path| path.is_dir())
        };
        let include = ["include", "node_modules/roblox-ts/include"]
            .iter()
            .filter_map(|path| above(path))
            .find(|folder| {
                let has = |name: &str| folder.join(name).is_file();
                has("RuntimeLib.lua") || has("RuntimeLib.luau")
            });
        let include = include.ok_or_else(|| {
            CliError::failed(format!(
                "{}: no RuntimeLib of roblox-ts is installed. Run `npm install` first",
                folder.display()
            ))
        })?;

        let mut scopes = Map::new();
        for wanted in scopes_of(&folder) {
            if let Some(path) = above(&format!("{MODULES}/{wanted}")) {
                scopes.insert(wanted, json!({ "$path": path }));
            }
        }
        let own = scopes
            .entry(scope)
            .or_insert_with(|| json!({ "$className": "Folder" }));
        own[name] = json!({
            "$className": "Folder",
            out: { "$path": folder.join(out) },
        });
        scopes.insert("$className".to_owned(), json!("Folder"));
        let project = json!({
            "name": name,
            "globIgnorePaths": ["**/package.json", "**/tsconfig.json"],
            "tree": {
                "$className": "DataModel",
                "ReplicatedStorage": {
                    "rbxts_include": { "$path": include, MODULES: scopes },
                },
            },
        });
        let made = format!("placewright-test-{}.project.json", std::process::id());
        let made = Made(std::env::temp_dir().join(made));
        placewright_assets::disk::write(&made.0, project.to_string().as_bytes())
            .map_err(CliError::failed)?;
        let mut alone = placewright_project::alone(&made.0);
        alone.name = name.to_owned();
        alone.assets = folder.join("assets");
        alone.folder = folder;
        let root = ["ReplicatedStorage", "rbxts_include", MODULES, scope, name];
        Ok(Target {
            alone,
            root: root.map(str::to_owned).to_vec(),
            _project: Some(made),
        })
    }

    /// Opens the place anew. `first` is whether to say what there is to be warned of.
    pub(super) fn open(&self, first: bool) -> Result<Opened, CliError> {
        if first {
            return crate::open_place(&self.alone);
        }
        let classes = std::rc::Rc::new(placewright_classdata::class_db());
        let opened = self.alone.open(&classes);
        opened.map_err(|why| CliError::failed(why.to_string()))
    }
}

fn in_folder(command: &str, folder: &Path) -> Result<PathBuf, CliError> {
    let game = folder.join(GAME);
    if game.is_file() {
        return Ok(game);
    }
    let package = folder.join(PACKAGE);
    let project = placewright_project::project_file(folder);
    if project.is_file() {
        // A package often has a project too, of itself as a model.
        let is_place = || {
            let class = &json_file(&project).ok()?["tree"]["$className"];
            Some(class == "DataModel")
        };
        if !package.is_file() || is_place() != Some(false) {
            return Ok(project);
        }
    }
    if package.is_file() {
        return Ok(package);
    }
    Err(CliError::usage(format!(
        "{command}: `{}` has no {GAME}, default.project.json or {PACKAGE}",
        folder.display()
    )))
}

fn json_file(path: &Path) -> Result<Value, CliError> {
    let text = placewright_assets::disk::read_text(path).map_err(CliError::failed)?;
    placewright_project::read_json(&text)
        .map_err(|(line, why)| CliError::failed(format!("{}:{line}: {why}", path.display())))
}

/// The scopes that a package's code may use: where its compiler looks for types.
fn scopes_of(folder: &Path) -> Vec<String> {
    let mut scopes: Vec<String> = SCOPES.map(str::to_owned).to_vec();
    let config = folder.join("tsconfig.json");
    let config = if config.is_file() {
        json_file(&config).unwrap_or_default()
    } else {
        Value::Null
    };
    let roots = config["compilerOptions"]["typeRoots"].as_array();
    for root in roots.into_iter().flatten().filter_map(Value::as_str) {
        let scope = root.trim_end_matches('/').rsplit('/').next();
        let scope = scope.filter(|scope| scope.starts_with('@'));
        if let Some(scope) = scope.filter(|scope| !scopes.iter().any(|known| known == scope)) {
            scopes.push(scope.to_owned());
        }
    }
    scopes
}
