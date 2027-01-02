//! Opening what is no project yet: the question, and the project that is made.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use egui::accesskit::Role;
use placewright_editor::making::Making;
use placewright_editor::state::Ask;
use placewright_editor::Editor;
use placewright_testkit::places;

use crate::support::{keep, Screen};
use crate::worlds::{find, named};

const PLACE: &str = r#"{"name": "Yard", "tree": {"$className": "DataModel", "Workspace": {"Lamp": {"$className": "Part"}}}}"#;

/// A folder of a test's own that no git repository is round, gone when it is over.
pub struct Outside(pub PathBuf);

impl Outside {
    pub fn new() -> Outside {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("placewright-editor-{}-{n}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        Outside(folder)
    }

    pub fn write(&self, file: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Outside {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn screen() -> Option<Screen> {
    let mut screen = Screen::new(Editor::new(None), [1400, 860], 1.0)?;
    screen.rest();
    Some(screen)
}

fn give(screen: &mut Screen, path: &Path) {
    screen.editor.state.open(path);
    screen.rest();
}

fn press(screen: &mut Screen, name: &str) {
    screen.press(Role::Button, name);
    screen.rest();
}

/// The project's file of the place that is open.
fn game(screen: &Screen) -> PathBuf {
    let document = screen.editor.state.document.as_ref();
    let document = document.unwrap_or_else(|| panic!("{:?}", screen.troubles()));
    document.game().unwrap().to_owned()
}

#[test]
fn a_place_file_is_made_a_project_where_the_person_says() {
    let Some(mut screen) = screen() else {
        return;
    };
    let outside = Outside::new();
    let bytes = fs::read(places::path(places::BASEPLATE)).unwrap();
    let file = outside.write("Lobby.rbxlx", &bytes);
    outside.write("assets/7.txt", "seven");
    outside.write("games/other.txt", "other");
    give(&mut screen, &file);
    assert!(screen.editor.state.document.is_none(), "it is asked first");
    keep(&screen.picture(), "import-dark.png");
    press(&mut screen, "Choose\u{2026}");
    assert_eq!(screen.editor.state.take_ask(), Some(Ask::ChooseFolder));
    let making = screen.editor.state.making.as_mut().unwrap();
    making.choose_folder(outside.0.join("games"));
    screen.rest();
    press(&mut screen, "Make the project");
    let project = outside.0.join("games/Lobby");
    assert_eq!(game(&screen), project.join("placewright.toml"));
    assert!(screen.editor.state.can_change());
    assert!(find(&screen.editor.state, "Baseplate").is_some());
    assert!(project.join("assets/7.txt").is_file());
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(screen.editor.state.preferences.recent, [project]);
}

#[test]
fn a_question_is_called_off_and_nothing_is_written() {
    let Some(mut screen) = screen() else {
        return;
    };
    let outside = Outside::new();
    let yard = outside.write("yard/default.project.json", PLACE);
    give(&mut screen, &yard);
    press(&mut screen, "Cancel");
    assert!(screen.editor.state.making.is_none());
    assert!(screen.editor.state.document.is_none());
    assert!(!outside.0.join("placewright.toml").exists());
    give(&mut screen, &yard);
    screen.tap(egui::Key::Escape);
    screen.rest();
    assert!(screen.editor.state.making.is_none());
}

#[test]
fn a_project_is_made_round_a_rojo_folder_the_way_that_is_chosen() {
    let Some(mut screen) = screen() else {
        return;
    };
    let outside = Outside::new();
    outside.write("letter.txt", "dear");
    outside.write("yard/default.project.json", PLACE);
    outside.write("yard/src/Main.server.luau", "print(1)");
    let yard = outside.0.join("yard");
    give(&mut screen, &yard);
    let making = screen.editor.state.making.clone();
    assert!(matches!(making, Some(Making::Round { chosen: 0, .. })));
    keep(&screen.picture(), "round-dark.png");
    screen.theme = egui::Theme::Light;
    screen.rest();
    keep(&screen.picture(), "round-light.png");
    screen.press(Role::RadioButton, "Beside its files, in yard");
    screen.rest();
    press(&mut screen, "Make the project");
    assert_eq!(game(&screen), yard.join("placewright.toml"));
    assert!(yard.join("default.project.json").is_file(), "nothing moved");
    named(&screen.editor.state, "Lamp");
}

#[test]
fn a_rojo_folder_in_a_project_that_does_not_list_it_is_added() {
    let Some(mut screen) = screen() else {
        return;
    };
    let outside = Outside::new();
    let game_file = outside.write(
        "placewright.toml",
        "[game]\nname = \"Two\"\n\n[[places]]\nfile = \"places/a\"\nstart = true\n",
    );
    outside.write("places/a/default.project.json", PLACE);
    outside.write("places/b/default.project.json", PLACE);
    let b = outside.0.join("places/b");
    give(&mut screen, &b);
    keep(&screen.picture(), "add-dark.png");
    press(&mut screen, "Add the place");
    for path in [&b, &outside.0] {
        assert_eq!(game(&screen), game_file);
        let open = if path == &b { "Two: b" } else { "Two: a" };
        let document = screen.editor.state.document.as_ref().unwrap();
        // At the place that was given, and by the project's folder at its start place.
        if path == &b {
            assert_eq!(document.title(), open);
            give(&mut screen, &outside.0);
        } else {
            assert_eq!(document.title(), open);
        }
    }
}

#[test]
fn a_place_file_in_a_project_is_looked_at_until_it_is_brought_in() {
    let Some(mut screen) = screen() else {
        return;
    };
    let outside = Outside::new();
    let bytes = fs::read(places::path(places::BASEPLATE)).unwrap();
    let file = outside.write("lobby.rbxlx", &bytes);
    outside.write(
        "placewright.toml",
        "[game]\nname = \"One\"\n\n[[places]]\nfile = \"lobby.rbxlx\"\nstart = true\n",
    );
    give(&mut screen, &file);
    assert!(!screen.editor.state.can_change());
    keep(&screen.picture(), "file-in-project-dark.png");
    press(&mut screen, "Bring into the project");
    assert!(screen.editor.state.can_change());
    let document = screen.editor.state.document.as_ref().unwrap();
    let place = outside.0.join("places/lobby/default.project.json");
    assert_eq!(document.path(), place);
    assert_eq!(fs::read(&file).unwrap(), bytes);
}

#[test]
fn a_new_project_begins_with_ground() {
    let Some(mut screen) = screen() else {
        return;
    };
    let outside = Outside::new();
    press(&mut screen, "New project\u{2026}");
    keep(&screen.picture(), "new-dark.png");
    let folder = outside.0.join("harbour");
    fs::create_dir(&folder).unwrap();
    let making = screen.editor.state.making.as_mut().unwrap();
    assert!(!making.is_ready());
    making.choose_folder(folder.clone());
    screen.rest();
    press(&mut screen, "Make the project");
    assert_eq!(game(&screen), folder.join("placewright.toml"));
    named(&screen.editor.state, "Ground");
    screen.rest();
    keep(&screen.picture(), "new-made-dark.png");
}
