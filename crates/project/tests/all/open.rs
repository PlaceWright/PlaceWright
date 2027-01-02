//! A place is opened the same way from a place file and from a folder, and finds the game
//! it is of.

use std::fs;
use std::path::{Path, PathBuf};

use placewright_project::{alone, name_of, open, Form};
use placewright_testkit::places::{self, classes};
use placewright_testkit::process::folder;
use placewright_testkit::text::at;

const PLACE: &str = r#"<roblox version="4"><Item class="Workspace" referent="A">
    <Properties><string name="Name">Workspace</string></Properties></Item></roblox>"#;

fn game(name: &str) -> PathBuf {
    let dir = folder(env!("CARGO_TARGET_TMPDIR"), "open", name);
    places::copy_of_project("two-places", &dir);
    dir
}

#[test]
fn a_place_is_opened_from_a_file_and_from_a_folder() {
    let dir = game("kinds");
    let file = dir.join("Old.rbxlx");
    fs::write(&file, PLACE).unwrap();
    let opened = open(&file, &classes()).unwrap();
    assert_eq!(opened.form, Form::Xml);
    assert!(opened.sources.is_empty() && opened.stated_id.is_none());

    for path in ["places/lobby", "places/lobby/default.project.json"] {
        let opened = open(&dir.join(path), &classes()).unwrap();
        assert_eq!(opened.form, Form::Project);
        let travel = at(&opened.model, "ReplicatedStorage.Shared.Travel");
        let from = opened.sources[&travel].of("Source").unwrap();
        assert!(from.file.ends_with("shared/modules/Travel.luau"));
        let stated = opened.stated_id.unwrap();
        assert_eq!((stated.id, stated.line), (101, 3));
        assert!(stated.file.ends_with("places/lobby/default.project.json"));
        assert!(opened.warnings.is_empty(), "{:?}", opened.warnings);
    }
}

#[test]
fn what_cannot_be_opened_says_what_to_give() {
    let dir = game("refused");
    fs::write(dir.join("notes.json"), "{}").unwrap();
    for (path, words) in [
        ("none.rbxl", "the place file cannot be read"),
        ("notes.json", "a Rojo project's .project.json"),
        ("places", "the folder has no project file"),
        ("none.project.json", "it cannot be read"),
    ] {
        let Err(problem) = open(&dir.join(path), &classes()) else {
            panic!("{path} was opened");
        };
        assert!(problem.to_string().contains(words), "{problem}");
        assert!(problem.file.ends_with(path), "{problem}");
    }
}

#[test]
fn a_place_is_called_after_its_file_or_its_folder() {
    let dir = game("names");
    for (path, name) in [
        ("My Game.rbxl", "My Game"),
        ("places/lobby", "lobby"),
        ("places/lobby/default.project.json", "lobby"),
        ("arena.project.json", "arena"),
        ("server-pack", "server-pack"),
    ] {
        assert_eq!(name_of(&dir.join(path)), name);
    }
    assert_eq!(name_of(Path::new("default.project.json")), "project");
}

#[test]
fn a_place_played_by_itself_finds_the_game_that_lists_it() {
    let dir = game("alone");
    let lobby = alone(&dir.join("places/lobby/default.project.json"));
    assert_eq!(lobby.folder, dir);
    assert_eq!(lobby.assets, dir.join("assets"));
    assert_eq!(lobby.game, Some(dir.join("placewright.toml")));
    // The arena is listed by its folder.
    assert_eq!(alone(&dir.join("places/arena")).folder, dir);

    // A place no game lists has what is beside it.
    let other = dir.join("places/other/Other.rbxlx");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, PLACE).unwrap();
    let found = alone(&other);
    assert_eq!(found.assets, dir.join("places/other/assets"));
    assert_eq!(found.game, None);

    // A game's file with a mistake in it is said to be of no use, with its line.
    let file = dir.join("placewright.toml");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("id = 5", "id = = 5")).unwrap();
    let opened = alone(&dir.join("places/lobby")).open(&classes()).unwrap();
    let [warning] = opened.warnings.as_slice() else {
        panic!("{:?}", opened.warnings);
    };
    assert_eq!(
        (warning.file.as_path(), warning.line),
        (file.as_path(), Some(4))
    );
}
