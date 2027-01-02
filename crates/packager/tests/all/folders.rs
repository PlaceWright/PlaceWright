//! Places that are project folders: M13 slice 2. The sample game of two places with shared
//! code is built from its folders into every output, as a game of place files is.

use std::path::{Path, PathBuf};

use placewright_packager::{inspect, outputs, project, Project};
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
