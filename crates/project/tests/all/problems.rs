//! What is wrong in a project is said with its file, its line and what to do, and never
//! hangs or panics.

use std::fs;
use std::path::{Path, PathBuf};

use placewright_core::Value;
use placewright_project::{read, Problem};
use placewright_testkit::places::classes;
use placewright_testkit::process::folder;
use placewright_testkit::text::{at, get};

use crate::samples::{fixtures, sample};

/// A project of a test's own: each file, by its path, and what is in it.
pub fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    // Each test has a folder of its own, since tests run at once and may use one name.
    let test = std::thread::current().name().unwrap().replace("::", "-");
    let dir = folder(
        env!("CARGO_TARGET_TMPDIR"),
        "projects",
        &format!("{test}/{name}"),
    );
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir
}

/// A place's project whose `ReplicatedStorage` is the folder `src`.
const SRC: &str = r#"{"name": "P", "tree": {
    "$className": "DataModel",
    "ReplicatedStorage": {"$path": "src"}}}"#;

fn failure(name: &str, files: &[(&str, &str)]) -> Problem {
    match read(&project(name, files)) {
        Ok(_) => panic!("{name} was read"),
        Err(problem) => problem,
    }
}

/// Wants an error in a file, on a line, that holds some words.
#[track_caller]
fn wants(name: &str, files: &[(&str, &str)], file: &str, line: Option<usize>, words: &str) {
    let problem = failure(name, files);
    assert!(problem.file.ends_with(file), "{problem}");
    assert_eq!(problem.line, line, "{problem}");
    assert!(problem.to_string().contains(words), "{problem}");
    assert!(!problem.fix.is_empty(), "{problem}");
}

const MAIN: &str = "default.project.json";

#[test]
fn a_cycle_of_projects_is_an_error() {
    let words = "read from within itself";
    let own = r#"{"tree": {"$path": "."}}"#;
    wants("cycle-of-one", &[(MAIN, own)], MAIN, None, words);
    let to_b = r#"{"tree": {"$path": "../b"}}"#;
    let to_a = r#"{"tree": {"$path": "../a"}}"#;
    let files = [
        (MAIN, r#"{"tree": {"$path": "a"}}"#),
        ("a/default.project.json", to_b),
        ("b/default.project.json", to_a),
    ];
    wants(
        "cycle-of-two",
        &files,
        "a/default.project.json",
        None,
        words,
    );
    // Found in a folder that the project itself is in.
    let files = [
        (MAIN, SRC),
        ("src/deep/up.project.json", r#"{"tree": {"$path": ".."}}"#),
    ];
    wants("cycle-by-a-folder", &files, "src", None, words);
}

#[test]
fn one_folder_may_be_used_twice() {
    let text = r#"{"tree": {"$className": "DataModel",
        "ReplicatedStorage": {"$path": "src"},
        "ServerStorage": {"$path": "src"}}}"#;
    let dir = project("used-twice", &[(MAIN, text), ("src/a.txt", "a")]);
    let place = read(&dir).unwrap().into_place(&classes()).unwrap();
    for path in ["ReplicatedStorage.a", "ServerStorage.a"] {
        assert_eq!(get(&place.model, path, "Value"), Value::string("a"));
    }
}

#[test]
fn what_cannot_be_read_is_an_error() {
    let nowhere = folder(env!("CARGO_TARGET_TMPDIR"), "projects", "nowhere");
    for path in [nowhere.join("none.project.json"), nowhere.clone()] {
        let problem = read(&path).err().unwrap();
        assert!(problem.file.starts_with(&nowhere), "{problem}");
    }
    let missing = "{\"tree\": {\n\"$className\": \"Folder\",\n\"A\": {\"$path\": \"gone\"}}}";
    wants("missing", &[(MAIN, missing)], MAIN, Some(3), "is not there");
    let odd = r#"{"tree": {"$className": "Folder", "A": {"$path": "a.md"}}}"#;
    let files = [(MAIN, odd), ("a.md", "")];
    wants("no-kind", &files, MAIN, Some(1), "no instance is made");

    let dir = project("not-text", &[(MAIN, SRC), ("src/a.txt", "")]);
    fs::write(dir.join("src/a.txt"), b"one\ntwo \xff").unwrap();
    let problem = read(&dir).err().unwrap();
    assert!(problem.file.ends_with("src/a.txt"), "{problem}");
    assert_eq!(problem.line, Some(2));
}

#[test]
fn an_error_in_a_file_names_its_line() {
    let src = |name: &str, file: &str, text: &str, line: Option<usize>, words: &str| {
        let path = format!("src/{file}");
        wants(name, &[(MAIN, SRC), (&path, text)], &path, line, words);
    };
    src("json", "a.json", "{\n\"a\": 1\n\"b\": 2}", Some(3), "`,`");
    src("toml", "a.toml", "a = 1\nb =\n", Some(2), "TOML");
    src("csv", "a.csv", "Key,Source\na,b\na\n", Some(3), "CSV");
    src(
        "damaged",
        "a.rbxmx",
        "<roblox version=\"4\"><Item",
        None,
        "damaged",
    );
    src("junk", "a.rbxm", "junk", None, "neither");
    src(
        "nothing",
        "a.rbxmx",
        "<roblox version=\"4\"></roblox>",
        None,
        "0 instances",
    );
    src("empty-meta", "a/init.meta.json", "", None, "empty");
    let part = |rest: &str| format!("{{\n\"className\": \"Part\",\n\"properties\": {{\n{rest}}}}}");
    for (name, rest, words) in [
        (
            "no-property",
            "\"Wibble\": 1",
            "not a property that is known",
        ),
        ("wrong-type", "\"Anchored\": \"yes\"", "Give true or false"),
        ("wrong-item", "\"Material\": \"Goo\"", "Asphalt"),
        ("wrong-count", "\"Size\": [1, 2]", "3 numbers"),
        ("needs-type", "\"BrickColor\": 21", "\"BrickColor\": ..."),
        (
            "wrong-explicit",
            "\"Size\": {\"Vector3\": [1]}",
            "does not fit",
        ),
        ("null", "\"Anchored\": null", "null is not one"),
    ] {
        src(name, "a.model.json", &part(rest), Some(4), words);
    }
    let value = "{\"className\": \"ObjectValue\", \"properties\": {\"Value\": \"x\"}}";
    src(
        "reference",
        "a.model.json",
        value,
        Some(1),
        "Rojo_Target_Value",
    );
    let attribute = "{\"className\": \"Folder\",\n\"attributes\": {\"a\": [1, 2, 3]}}";
    src("attribute", "a.model.json", attribute, Some(2), "State it");
    src("no-class", "a.model.json", "{}", Some(1), "no `className`");
}

#[test]
fn an_error_in_a_project_file_names_its_line() {
    for (name, text, line, words) in [
        ("empty", "", None, "empty"),
        ("no-tree", "{\"name\": \"a\"}", Some(1), "no `tree`"),
        (
            "no-class",
            "{\"tree\": {\n\"A\": {}}}",
            Some(1),
            "what class",
        ),
        (
            "no-service",
            "{\"tree\": {\"$className\": \"DataModel\",\n\"A\": {}}}",
            Some(2),
            "\"A\"",
        ),
        (
            "odd-field",
            "{\"tree\": {\n\"$classname\": \"Folder\"}}",
            Some(2),
            "$classname",
        ),
        (
            "odd-glob",
            "{\"globIgnorePaths\": [\n\"a[\"], \"tree\": {}}",
            Some(2),
            "pattern",
        ),
        (
            "odd-use",
            "{\"syncRules\": [\n{\"pattern\": \"*\", \"use\": \"x\"}]}",
            Some(2),
            "`use`",
        ),
        (
            "half-rule",
            "{\"syncRules\": [\n{\"pattern\": \"*\"}]}",
            Some(2),
            "no `use`",
        ),
        (
            "nothing-at-top",
            "{\"tree\": {\"$path\": {\"optional\": \"x\"}}}",
            Some(1),
            "is nothing",
        ),
    ] {
        wants(name, &[(MAIN, text)], MAIN, line, words);
    }
    let both = r#"{"tree": {"$className": "Model", "$path": "a.luau"}}"#;
    let files = [(MAIN, both), ("a.luau", "")];
    wants(
        "two-classes",
        &files,
        MAIN,
        Some(1),
        "Remove the `$className`",
    );
}

#[test]
fn a_model_is_not_a_place() {
    let dir = project(
        "model",
        &[(MAIN, r#"{"tree": {"$path": "src"}}"#), ("src/a.txt", "a")],
    );
    let problem = read(&dir).unwrap().into_place(&classes()).err().unwrap();
    assert!(problem.what.contains("not a place"), "{problem}");
    let model = read(&dir).unwrap().into_model(&classes()).unwrap();
    let root = model.root.unwrap();
    assert_eq!(model.model.name(root).unwrap().as_ref(), "model");
    assert_eq!(model.model.children(root).unwrap().len(), 1);
}

#[test]
fn what_may_not_be_as_meant_is_a_warning() {
    let warnings = |name: &str| {
        let warnings = sample(name).warnings.into_iter();
        warnings
            .map(|warning| warning.to_string())
            .collect::<Vec<_>>()
    };
    let found = warnings("references");
    for words in [
        "nothing has the id \"no such id\"",
        "nothing has the id \"not this\"",
        "the id \"twice\" is also that of",
        "Rojo reads an `id` only at the top of a model",
        "is not text",
        "does not read a meta file beside a model",
    ] {
        let count = found
            .iter()
            .filter(|warning| warning.contains(words))
            .count();
        assert_eq!(count, 1, "{words}: {found:#?}");
    }
    for name in ["files", "nested", "rules", "terrain", "values"] {
        assert_eq!(warnings(name), [""; 0], "{name}");
    }

    let files = [
        (
            MAIN,
            r#"{"odd": 1, "tree": {"$className": "DataModel",
            "Workspace": {"$properties": {"Name": "x"}},
            "Loose": {"$className": "Folder"},
            "ServerStorage": {"A": {"$className": "Wibble"}},
            "ReplicatedStorage": {"$path": "src"}}}"#,
        ),
        ("src/a.yaml", "a: 1"),
        (
            "src/b.model.json",
            r#"{"className": "Folder", "name": "c", "wibble": 1}"#,
        ),
    ];
    let loaded = read(&project("warnings", &files)).unwrap();
    let loaded = loaded.into_place(&classes()).unwrap();
    for words in [
        "\"odd\" is not known",
        "name cannot be set",
        "\"Loose\" is left out",
        "no class is called Wibble",
        "YAML",
        "is called \"b\"",
        "\"wibble\" is not known",
    ] {
        let found = loaded.warnings.iter();
        let found = found.filter(|warning| warning.to_string().contains(words));
        assert_eq!(found.count(), 1, "{words}: {:#?}", loaded.warnings);
    }
}

/// The repo holds no binary file of Roblox's, so the test makes one of the XML model.
#[test]
fn a_binary_model_is_read_as_an_xml_one() {
    let from = fixtures().join("terrain");
    let xml = fs::read(from.join("Terrain.rbxmx")).unwrap();
    let dom = placewright_place::read_dom(&xml).unwrap();
    let text = fs::read_to_string(from.join(MAIN)).unwrap();
    let text = text.replace("Terrain.rbxmx", "Terrain.rbxm");
    let dir = project("binary", &[(MAIN, &text)]);
    let mut binary = Vec::new();
    rbx_binary::to_writer(&mut binary, &dom, dom.root().children()).unwrap();
    fs::write(dir.join("Terrain.rbxm"), binary).unwrap();

    let place = read(&dir).unwrap().into_place(&classes()).unwrap();
    let other = sample("terrain");
    for property in ["SmoothGrid", "WaterTransparency", "WaterWaveSize"] {
        let of = |model| get(model, "Workspace.Terrain", property);
        assert_eq!(of(&place.model), of(&other.model), "{property}");
    }
    let id = at(&place.model, "Workspace.Terrain");
    let origin = place.sources[&id].of("SmoothGrid").unwrap();
    assert!(Path::new(&*origin.file).ends_with("Terrain.rbxm"));
}

#[test]
fn a_later_file_wins_over_a_newer_property_of_an_earlier_one() {
    let text = r#"{"tree": {"$className": "DataModel", "Workspace": {
        "Sign": {"$path": "Sign.model.json", "$properties": {"Texture": "rbxassetid://2"}}}}}"#;
    let sign = r#"{"className": "Decal", "properties": {"TextureContent": "rbxassetid://1"}}"#;
    let dir = project("newer", &[(MAIN, text), ("Sign.model.json", sign)]);
    let place = read(&dir).unwrap().into_place(&classes()).unwrap();
    let texture = get(&place.model, "Workspace.Sign", "Texture");
    assert_eq!(texture, Value::string("rbxassetid://2"));
}
