//! What is done in the window is kept: in the project's files once it is done, and where it is
//! not saved, for the next time.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use placewright_core::Value;
use placewright_editor::state::Ask;
use placewright_editor::Editor;

use crate::building::{press, pull_and, select, vector};
use crate::course;
use crate::making::Outside;
use crate::saving::{contents, differences};
use crate::support::{keep, Screen};
use crate::worlds::{find, get, named};

const GAME: &str = "[game]\nname = \"Yard\"\n\n[[places]]\nname = \"Main\"\nfile = \"main\"\n";

const PLACE: &str = r#"{
  "name": "Main",
  "tree": {
    "$className": "DataModel",
    "Lighting": {},
    "ReplicatedStorage": {},
    "Workspace": {
      "$path": "world",
      "Ground": {
        "$className": "Part",
        "$properties": {
          "Anchored": true,
          "Locked": true,
          "Position": [0, -1, 0],
          "Size": [200, 2, 200]
        }
      }
    }
  }
}
"#;

const PART: &str = r#"{
  "className": "Part",
  "properties": {
    "Anchored": true,
    "Position": [0, 2, 0],
    "Size": [4, 4, 4]
  }
}
"#;

fn project() -> Outside {
    let outside = Outside::new();
    outside.write("placewright.toml", GAME);
    outside.write("main/default.project.json", PLACE);
    outside.write("main/world/Block.model.json", PART);
    outside
}

fn open(folder: &Path, auto: bool) -> Option<Screen> {
    let mut editor = Editor::new(None);
    editor.state.preferences.auto_save = auto;
    let mut screen = Screen::new(editor, [1400, 860], 1.0)?;
    screen.editor.state.open(folder);
    screen.rest();
    Some(screen)
}

fn is_saved(screen: &Screen) -> bool {
    screen.editor.state.document.as_ref().unwrap().is_saved()
}

#[test]
fn a_course_built_in_a_project_is_in_its_files_and_taken_back_leaves_none() {
    let outside = project();
    let before = contents(&outside.0);
    let Some(mut screen) = open(&outside.0, true) else {
        return;
    };
    course::build(&mut screen);
    screen.wait();
    assert!(is_saved(&screen));
    assert!(screen.troubles().is_empty(), "{:?}", screen.troubles());
    let again = open(&outside.0, true).unwrap();
    course::check(&again);
    assert!(again.troubles().is_empty(), "{:?}", again.troubles());
    let steps = |screen: &Screen| {
        screen
            .editor
            .state
            .document
            .as_ref()
            .unwrap()
            .history()
            .len()
    };
    while steps(&screen) > 0 {
        press(&mut screen, Key::Z, Modifiers::COMMAND);
    }
    screen.wait();
    let wrong = differences(&before, &contents(&outside.0));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn one_drag_writes_one_file_once_it_is_let_go() {
    let outside = project();
    let Some(mut screen) = open(&outside.0, true) else {
        return;
    };
    let file = outside.0.join("main/world/Block.model.json");
    let written = || {
        let about = fs::metadata(&file).unwrap();
        (
            about.modified().unwrap(),
            fs::read_to_string(&file).unwrap(),
        )
    };
    let (first, before) = (written(), contents(&outside.0));
    select(&mut screen, "Block");
    press(&mut screen, Key::Num2, Modifiers::COMMAND);
    screen.rest();
    pull_and(
        &mut screen,
        "Move along +X",
        [6.0, 0.0, 0.0],
        Modifiers::NONE,
        |screen| {
            // Held still for longer than a save waits.
            screen.wait();
            assert_ne!(vector(&screen.editor.state, "Block", "Position")[0], 0.0);
            assert_eq!(written(), first, "it was saved while it was dragged");
        },
    );
    let mut all = BTreeSet::from([first]);
    for _ in 0..120 {
        screen.step(Vec::new());
        all.insert(written());
    }
    assert_eq!(all.len(), 2, "the file was not written just once");
    assert_eq!(differences(&before, &contents(&outside.0)).len(), 1);
    let (_, text) = written();
    assert!(text.contains("\"CFrame\": [6, 2, 0, "), "{text}");
    assert!(!text.contains("Position"), "{text}");
}

#[test]
fn the_window_says_that_one_to_choose_in_is_coming() {
    let Some(mut screen) = Screen::new(Editor::new(None), [1100, 720], 1.0) else {
        return;
    };
    let words = "Opening a window to choose in\u{2026}";
    screen.rest();
    assert!(screen.find(Role::Label, words).is_none());
    screen.editor.state.choosing = true;
    screen.rest();
    assert!(screen.find(Role::Label, words).is_some());
    keep(&screen.picture(), "choosing-dark.png");
    screen.theme = egui::Theme::Light;
    screen.rest();
    keep(&screen.picture(), "choosing-light.png");
}

#[test]
fn changes_that_were_never_saved_are_offered_the_next_time() {
    let outside = project();
    let Some(mut screen) = open(&outside.0, false) else {
        return;
    };
    let before = contents(&outside.0);
    let block = named(&screen.editor.state, "Block");
    let edit = |screen: &mut Screen, height: f32| {
        let at = Value::Vector3([0.0, height, 0.0]);
        screen
            .editor
            .state
            .edit("Move", |edit| edit.set(block, "Position", at));
        screen.rest();
    };
    edit(&mut screen, 9.0);
    screen.editor.state.edit("Insert", |edit| {
        let new = edit.create("Folder")?;
        edit.set(new, "Name", "Shed".into())?;
        edit.set_parent(new, block)
    });
    screen.rest();
    assert!(differences(&before, &contents(&outside.0)).is_empty());
    assert!(!is_saved(&screen));
    // The program is ended with nothing more done.
    drop(screen);

    let mut screen = open(&outside.0, false).unwrap();
    assert!(screen.editor.state.document.is_none());
    keep(&screen.picture(), "recover-dark.png");
    screen.press(Role::Button, "Put them back");
    screen.rest();
    assert_eq!(vector(&screen.editor.state, "Block", "Position")[1], 9.0);
    let block = Value::Instance(Some(named(&screen.editor.state, "Block")));
    assert_eq!(get(&screen.editor.state, "Shed", "Parent"), block);
    drop(screen);
    // They are in the files now, and nothing is asked again.
    let screen = open(&outside.0, false).unwrap();
    assert!(find(&screen.editor.state, "Shed").is_some());
}

#[test]
fn changes_are_asked_about_before_the_place_is_let_go_of() {
    let outside = project();
    let Some(mut screen) = open(&outside.0, false) else {
        return;
    };
    let before = contents(&outside.0);
    let block = named(&screen.editor.state, "Block");
    let change = |screen: &mut Screen, name: &str| {
        screen
            .editor
            .state
            .edit("Rename", |edit| edit.set(block, "Name", name.into()));
        screen.rest();
    };
    change(&mut screen, "Crate");
    screen.editor.state.quit();
    screen.theme = egui::Theme::Light;
    screen.rest();
    keep(&screen.picture(), "leave-light.png");
    assert_eq!(screen.editor.state.take_ask(), None);
    screen.press(Role::Button, "Cancel");
    screen.rest();
    assert!(screen.editor.state.question.is_none());
    press(&mut screen, Key::S, Modifiers::COMMAND);
    screen.rest();
    assert!(is_saved(&screen));
    let moved: PathBuf = outside.0.join("main/world/Crate.model.json");
    assert_eq!(fs::read_to_string(moved).unwrap(), PART);
    change(&mut screen, "Box");
    screen.editor.state.quit();
    screen.rest();
    screen.press(Role::Button, "Do not save");
    screen.rest();
    assert_eq!(screen.editor.state.take_ask(), Some(Ask::Quit));
    assert_eq!(differences(&before, &contents(&outside.0)).len(), 2);
    // What was not wanted is not offered.
    let screen = open(&outside.0, false).unwrap();
    assert!(find(&screen.editor.state, "Crate").is_some());
}
