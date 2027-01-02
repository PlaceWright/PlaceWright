//! Places that are project folders: M13 slices 2 and 3. The sample game of two places with shared
//! code is built from its folders into every output, as a game of place files is.

use std::path::{Path, PathBuf};

use placewright_packager::{inspect, inspect_entry, outputs, project, Project};
use placewright_testkit::places;

use crate::common::{self, bake};
use crate::outputs::{runtimes, ALL};

fn game(name: &str) -> PathBuf {
    let dir = common::folder("folders", name);
    places::copy_of_project("two-places", &dir);
    dir
}

fn read(dir: &Path) -> Result<Project, String> {
    project::read(&dir.join(project::FILE_NAME)).map_err(|error| error.to_string())
}

#[test]
fn a_game_of_two_folders_is_built_into_every_output() {
    let dir = game("outputs");
    let project = read(&dir).unwrap();
    let built = bake(&project);
    let index = &built.game.index;
    assert_eq!(
        index
            .places
            .iter()
            .map(|p| (p.id, p.start))
            .collect::<Vec<_>>(),
        [(101, true), (102, false)]
    );
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    for place in &built.places {
        let names: Vec<&str> = place.scripts.iter().map(|(name, _)| &**name).collect();
        assert!(
            names.contains(&"ReplicatedStorage.Shared.Travel"),
            "{names:?}"
        );
    }

    let out = dir.join("build");
    let written = outputs::write(&project, &built, &runtimes(&dir, &ALL, true), &out).unwrap();
    assert!(written.skipped.is_empty(), "{:?}", written.skipped);
    for file in [
        "single-player/windows/Two-Places.pwpack",
        "single-player/linux",
        "client/Two-Places.pwpack",
        "client/join.toml",
        "server/server-pack/index",
        "server/web/pack/index",
    ] {
        assert!(out.join(file).exists(), "{file} is missing");
    }
}

#[test]
fn a_script_that_does_not_compile_is_named_by_its_file() {
    let dir = game("broken-script");
    let script = dir.join("shared").join("modules").join("Travel.luau");
    std::fs::write(&script, "return {\n\tLobby = = 1,\n}\n").unwrap();
    let project = read(&dir).unwrap();
    let error = placewright_packager::build(&project, common::BUILD, &mut |_| {}).unwrap_err();
    assert!(error.contains("ReplicatedStorage.Shared.Travel"), "{error}");
    assert!(error.contains("error: 2:"), "{error}");
    let fix = format!("Fix it in {}", script.display());
    assert!(error.contains(&fix), "{error}");
}

#[test]
fn a_folder_with_no_project_is_an_error_at_its_line() {
    let dir = game("no-project");
    std::fs::remove_file(dir.join("places/arena/default.project.json")).unwrap();
    let error = read(&dir).unwrap_err();
    assert!(
        error.contains("placewright.toml:13: the place `places/arena`"),
        "{error}"
    );
    assert!(error.contains("default.project.json"), "{error}");
}

#[test]
fn a_project_that_is_a_model_is_no_place() {
    let dir = game("model");
    let file = dir.join("places/lobby/default.project.json");
    std::fs::write(&file, r#"{"tree": {"$className": "Folder"}}"#).unwrap();
    let error = inspect(&file).unwrap_err();
    assert!(error.contains("is a model and not a place"), "{error}");
}

/// The sample game whose code is in a folder and whose world is in a place file.
fn code_only() -> Project {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects");
    read(&fixtures.join("code-only")).unwrap()
}

#[test]
fn a_game_of_code_over_a_place_file_has_the_world_and_the_code() {
    let mut project = code_only();
    let (_, report) = inspect_entry(&project, &project.places[0]).unwrap();
    let said = report.to_string();
    assert!(said.contains("over the world in"), "{said}");
    assert!(said.contains("Baseplate (Part)"), "{said}");
    assert!(said.contains("ServerScriptService.Code.Main"), "{said}");

    // The key is made where the project says, and not among the fixtures.
    project.key = common::folder("folders", "code-only-key");
    let built = bake(&project);
    assert_eq!(built.places[0].instances, report.instances);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

#[test]
fn a_script_of_the_world_is_to_be_fixed_in_studio() {
    let dir = game("world-script");
    let world = r#"<roblox version="4"><Item class="ServerStorage" referent="A"><Properties>
        <string name="Name">ServerStorage</string></Properties>
        <Item class="Script" referent="B"><Properties><string name="Name">Bad</string>
        <string name="Source">local = 1</string></Properties></Item></Item></roblox>"#;
    std::fs::write(dir.join("World.rbxlx"), world).unwrap();
    let mut project = read(&dir).unwrap();
    project.places[0].world = Some("World.rbxlx".into());
    let error = placewright_packager::build(&project, common::BUILD, &mut |_| {}).unwrap_err();
    assert!(error.contains("ServerStorage.Bad"), "{error}");
    assert!(error.contains("Fix it in Studio and save"), "{error}");
    assert!(error.contains("World.rbxlx again"), "{error}");
}

#[test]
fn a_world_is_written_back_and_what_it_may_not_be_is_named_at_its_line() {
    let project = code_only();
    let text = project.to_toml();
    let world = "world = \"../../places/01-baseplate/Baseplate.rbxlx\"";
    assert!(text.contains(world), "{text}");
    let mut without = project.clone();
    without.places[0].world = None;
    assert!(!without.to_toml().contains("world ="));

    let dir = game("worlds");
    let file = dir.join(project::FILE_NAME);
    std::fs::write(dir.join("Old.rbxlx"), "").unwrap();
    for (place, world, words) in [
        (
            "places/arena",
            "None.rbxl",
            "the world `None.rbxl` is not there",
        ),
        (
            "places/arena",
            "places/lobby",
            "`places/lobby` is a project",
        ),
        ("Old.rbxlx", "Old.rbxlx", "which holds its own"),
    ] {
        let text = format!(
            "[game]\nname = \"G\"\n\n[[places]]\nfile = \"{place}\"\nworld = \"{world}\"\n"
        );
        std::fs::write(&file, text).unwrap();
        let error = read(&dir).unwrap_err();
        assert!(error.contains("placewright.toml:6: "), "{error}");
        assert!(error.contains(words), "{error}");
    }
}
