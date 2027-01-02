//! The project's assets in the window: dropped on it, looked through, used, and given other
//! names with all that names them.

use std::fs;
use std::path::{Path, PathBuf};

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use placewright_editor::assets::Shows;
use placewright_editor::state::Ask;
use placewright_editor::Editor;
use placewright_pack::image::{encode_png, Effort};
use placewright_packager::project;

use crate::building::select;
use crate::making::Outside;
use crate::support::{keep, Screen};
use crate::worlds::get;

pub const RED: [u8; 4] = [220, 20, 20, 255];
const GREEN: [u8; 4] = [20, 200, 20, 255];

const GAME: &str = "[game]\nname = \"Yard\"\n\n[[places]]\nname = \"Main\"\nfile = \"main\"\n";

const PLACE: &str = r#"{
  "name": "Main",
  "tree": {
    "$className": "DataModel",
    "Lighting": {},
    "ServerScriptService": { "$path": "server" },
    "Workspace": { "$path": "world" }
  }
}
"#;

const PART: &str = r#"{
  "className": "Part",
  "properties": {
    "Anchored": true,
    "Position": [0, 4, 0],
    "Size": [16, 12, 1]
  },
  "children": [
    {
      "className": "Decal",
      "name": "Sign",
      "properties": { "Face": "Back" }
    }
  ]
}
"#;

/// A project of one place, with a part that can show an image and a script.
pub fn project() -> Outside {
    let outside = Outside::new();
    outside.write("placewright.toml", GAME);
    outside.write("main/default.project.json", PLACE);
    outside.write("main/world/Board.model.json", PART);
    outside.write("main/server/Ring.server.luau", "print('no sound yet')\n");
    outside
}

pub fn png(colour: [u8; 4], side: u32) -> Vec<u8> {
    encode_png(side, side, &colour.repeat((side * side) as usize)).unwrap()
}

/// A tenth of a second of silence.
pub fn wav() -> Vec<u8> {
    let (rate, bytes) = (8000u32, 1600u32);
    let mut all = b"RIFF".to_vec();
    all.extend((36 + bytes).to_le_bytes());
    all.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    all.extend(rate.to_le_bytes());
    all.extend((rate * 2).to_le_bytes());
    all.extend(b"\x02\0\x10\0data");
    all.extend(bytes.to_le_bytes());
    all.resize(all.len() + bytes as usize, 0);
    all
}

pub fn open(folder: &Path) -> Option<Screen> {
    let mut editor = Editor::new(None);
    editor.state.preferences.auto_save = true;
    let mut screen = Screen::new(editor, [1400, 860], 1.0)?;
    screen.editor.state.open(folder);
    screen.rest();
    Some(screen)
}

fn press(screen: &mut Screen, name: &str) {
    screen.press(Role::Button, name);
    screen.rest();
}

/// Waits until the panel has all there is to tell of the assets.
pub fn settle(screen: &mut Screen) {
    screen.until("looked at", |screen| {
        let assets = &screen.editor.state.assets;
        assets.looked.with_uses && !assets.waits() && !screen.editor.state.is_opening()
    });
    screen.rest();
}

fn show_panel(screen: &mut Screen) {
    screen.press(Role::Tab, "Assets");
    settle(screen);
}

fn names(screen: &mut Screen) -> Vec<String> {
    let assets = &mut screen.editor.state.assets;
    let listed = assets.listed();
    let rows = listed.iter().map(|at| assets.looked.rows[*at].name.clone());
    rows.collect()
}

/// How many pixels of the world are nearest to this one of the two.
fn pixels(screen: &mut Screen, colour: [u8; 4]) -> usize {
    let [left, top, width, height] = screen.world();
    let picture = screen.picture();
    let (main, other) = if colour == RED { (0, 1) } else { (1, 0) };
    let mut count = 0;
    for y in top..top + height {
        for x in left..left + width {
            let at = ((y * picture.width() + x) * 4) as usize;
            let pixel = &picture.rgba()[at..at + 4];
            let is =
                pixel[main] > 90 && pixel[other] < pixel[main] / 2 && pixel[2] < pixel[main] / 2;
            count += usize::from(is);
        }
    }
    count
}

fn type_in(screen: &mut Screen, role: Role, name: &str, text: &str) {
    screen.press(role, name);
    screen.step(Vec::new());
    crate::building::press(screen, Key::A, Modifiers::COMMAND);
    screen.step(vec![Event::Text(text.to_owned())]);
}

/// Every file under a folder that holds these words.
pub fn holding(folder: &Path, words: &str) -> Vec<PathBuf> {
    let all = placewright_native::files::under(folder).into_iter();
    let holds = |path: &PathBuf| {
        let bytes = fs::read(path).unwrap();
        bytes
            .windows(words.len())
            .any(|some| some == words.as_bytes())
    };
    all.map(|(_, path)| path).filter(holds).collect()
}

#[test]
fn an_image_and_a_sound_that_are_dropped_are_used_and_are_in_the_built_game() {
    let (outside, elsewhere) = (project(), Outside::new());
    let Some(mut screen) = open(&outside.0) else {
        return;
    };
    let image = elsewhere.write("Door.png", png(RED, 300));
    let sound = elsewhere.write("bell.wav", wav());
    screen.drop_files(&[image.clone(), sound]);
    screen.until("added", |screen| {
        screen.editor.state.assets.row("sounds/bell.wav").is_some()
    });
    settle(&mut screen);
    assert!(image.is_file(), "what was dropped stays where it is");
    assert!(outside.0.join("assets/images/Door.png").is_file());
    assert_eq!(names(&mut screen), ["images/Door.png", "sounds/bell.wav"]);
    assert!(screen.troubles().is_empty(), "{:?}", screen.troubles());

    // The image is given to the part from the panel.
    select(&mut screen, "Sign");
    "Texture".clone_into(&mut screen.editor.state.property_filter);
    screen.rest();
    press(&mut screen, "Pick Texture");
    assert_eq!(names(&mut screen), ["images/Door.png"], "only images fit");
    keep(&screen.picture(), "assets-giving.png");
    press(&mut screen, "images/Door.png");
    let given = format!("{:?}", get(&screen.editor.state, "Sign", "Texture"));
    assert!(given.contains("asset://images/Door.png"), "{given}");
    assert!(pixels(&mut screen, RED) > 5000, "the world shows it");

    // The sound is named by a script, by what the panel gives the clipboard.
    screen.editor.state.assets.shows = Shows::All;
    screen.rest();
    press(&mut screen, "sounds/bell.wav");
    let ring = "main/server/Ring.server.luau";
    outside.write(ring, "workspace.Bell.SoundId = 'asset://sounds/bell.wav'\n");
    screen.until("seen to be used", |screen| {
        let row = screen.editor.state.assets.row("sounds/bell.wav");
        row.is_some_and(|row| !row.is_unused())
    });
    settle(&mut screen);
    keep(&screen.picture(), "assets-dark.png");
    screen.theme = egui::Theme::Light;
    screen.rest();
    keep(&screen.picture(), "assets-light.png");
    screen.wait();
    assert!(screen.editor.state.document.as_ref().unwrap().is_saved());
    assert!(screen.troubles().is_empty(), "{:?}", screen.troubles());

    // An image that is changed by another program is shown as it is now.
    fs::write(outside.0.join("assets/images/Door.png"), png(GREEN, 300)).unwrap();
    screen.until("looked at again", |screen| {
        screen
            .editor
            .state
            .assets
            .row("images/Door.png")
            .and_then(|row| row.file.as_ref())
            .is_some_and(|(path, size, _)| fs::metadata(path).unwrap().len() == *size)
    });
    settle(&mut screen);
    let green = (0..200).any(|_| {
        screen.rest();
        pixels(&mut screen, GREEN) > 5000
    });
    assert!(green, "the world shows what it is now");

    // The game is built with both, with no account and no key.
    let project = project::read(&outside.0.join("placewright.toml")).unwrap();
    let build = placewright_packager::build_with(&project, "test", Effort::Bare, &mut |_| {});
    let built = build.unwrap();
    for name in ["asset://images/Door.png", "asset://sounds/bell.wav"] {
        let has = built
            .assets
            .iter()
            .any(|asset| asset.key.to_string() == name && matches!(asset.packed(), Some(Ok(_))));
        assert!(has, "{name} is not in the game");
    }
    assert!(!outside.0.join("assets.lock.toml").exists());
}

#[test]
fn what_is_used_nowhere_is_shown_and_an_asset_is_found_by_its_name() {
    let outside = project();
    for name in ["images/door.png", "images/window.png"] {
        outside.write(&format!("assets/{name}"), png(RED, 4));
    }
    outside.write("assets/sounds/bell.wav", wav());
    outside.write(
        "main/server/Ring.server.luau",
        "print('asset://images/door.png', 'asset://images/gone.png')\n",
    );
    let Some(mut screen) = open(&outside.0) else {
        return;
    };
    // Nobody looks at them yet, so no place was read for them.
    screen.wait();
    assert!(screen.editor.state.assets.looked.rows.is_empty());
    show_panel(&mut screen);
    assert_eq!(names(&mut screen).len(), 4);
    screen.editor.act("unused-assets");
    screen.rest();
    assert_eq!(names(&mut screen), ["images/window.png", "sounds/bell.wav"]);
    screen.editor.act("missing-assets");
    screen.rest();
    assert_eq!(names(&mut screen), ["asset://images/gone.png"]);
    screen.editor.state.assets.shows = Shows::All;
    type_in(&mut screen, Role::TextInput, "Find an asset", "DOOR");
    screen.rest();
    assert_eq!(names(&mut screen), ["images/door.png"]);
    press(&mut screen, "images/door.png");
    assert!(screen.find(Role::Button, "Copy path").is_some());
}

#[test]
fn a_rename_shows_what_it_changes_first_and_changes_all_that_names_the_asset() {
    let outside = project();
    let board = "main/world/Board.model.json";
    let named = PART.replace(
        "\"Face\": \"Back\"",
        "\"Face\": \"Back\", \"Texture\": \"asset://images/door.png\"",
    );
    outside.write("assets/images/door.png", png(RED, 64));
    outside.write(board, &named);
    let ring = "main/server/Ring.server.luau";
    let script = "print('asset://images/door.png')\nprint('asset://images/' .. 'door.png')\n";
    outside.write(ring, script);
    let read = |file: &str| fs::read_to_string(outside.0.join(file)).unwrap();
    let Some(mut screen) = open(&outside.0) else {
        return;
    };
    show_panel(&mut screen);
    select(&mut screen, "Sign");
    press(&mut screen, "images/door.png");
    let rename = |screen: &mut Screen, to: &str| {
        type_in(screen, Role::TextInput, "Path of the asset", to);
        screen.tap(Key::Enter);
        screen.until("asked", |screen| screen.editor.state.question.is_some());
        screen.rest();
    };
    rename(&mut screen, "signs/gate");
    let list = screen
        .editor
        .state
        .question
        .as_ref()
        .unwrap()
        .list
        .join("\n");
    for line in [
        "assets/images/door.png becomes assets/signs/gate.png",
        "main/world/Board.model.json names it in 1 place",
        "main/server/Ring.server.luau names it in 1 place",
        "Ring.server.luau:2",
    ] {
        assert!(list.contains(line), "{line} is not in\n{list}");
    }
    keep(&screen.picture(), "assets-rename.png");
    // Nothing is changed before the person says so, and nothing if they do not.
    assert_eq!(
        (read(board), read(ring)),
        (named.clone(), script.to_owned())
    );
    press(&mut screen, "Cancel");
    assert_eq!(
        (read(board), read(ring)),
        (named.clone(), script.to_owned())
    );
    assert!(outside.0.join("assets/images/door.png").is_file());

    rename(&mut screen, "signs/gate");
    let camera = screen.editor.state.camera.camera();
    press(&mut screen, "Rename");
    screen.until("renamed", |screen| {
        screen.editor.state.assets.row("signs/gate.png").is_some()
    });
    settle(&mut screen);
    assert!(read(board).contains("asset://signs/gate.png"));
    assert!(read(ring).starts_with("print('asset://signs/gate.png')\n"));
    assert!(!outside.0.join("assets/images/door.png").exists());
    let texture = format!("{:?}", get(&screen.editor.state, "Sign", "Texture"));
    assert!(texture.contains("asset://signs/gate.png"), "{texture}");
    let sign = crate::worlds::named(&screen.editor.state, "Sign");
    assert_eq!(
        screen.editor.state.selection.ids(),
        [sign],
        "it is selected still"
    );
    assert_eq!(screen.editor.state.camera.camera(), camera);
    assert!(pixels(&mut screen, RED) > 5000, "the world shows it still");
    assert!(screen.troubles().is_empty(), "{:?}", screen.troubles());

    // The place goes on being saved after it.
    screen.editor.state.undo();
    press(&mut screen, "signs/gate.png");
    // One that cannot be done says why, and changes nothing.
    outside.write("assets/images/other.png", png(GREEN, 4));
    settle(&mut screen);
    rename(&mut screen, "images/other.png");
    let question = screen.editor.state.question.as_ref().unwrap();
    assert!(question.answers.is_empty(), "{}", question.words);
    press(&mut screen, "Cancel");
    assert!(outside.0.join("assets/signs/gate.png").is_file());
    assert_eq!(
        fs::read(outside.0.join("assets/images/other.png")).unwrap(),
        png(GREEN, 4)
    );
}

#[test]
fn a_rename_that_was_cut_short_is_asked_about_and_finished() {
    let outside = project();
    outside.write("assets/images/door.png", png(RED, 4));
    let ring = "main/server/Ring.server.luau";
    outside.write(ring, "print('asset://images/door.png')\n");
    // As it stands where the computer went off before any file was changed.
    outside.write(
        ".placewright/renaming",
        r#"[["images/door.png","images/gate.png"]]"#,
    );
    let Some(mut screen) = open(&outside.0) else {
        return;
    };
    screen.until("asked", |screen| screen.editor.state.question.is_some());
    screen.rest();
    press(&mut screen, "Finish it");
    screen.until("finished", |_| {
        !outside.0.join(".placewright/renaming").exists()
    });
    screen.until("free", |screen| !screen.editor.state.assets.waits());
    assert!(outside.0.join("assets/images/gate.png").is_file());
    let script = fs::read_to_string(outside.0.join(ring)).unwrap();
    assert_eq!(script, "print('asset://images/gate.png')\n");
    screen.wait();
    assert!(screen.editor.state.question.is_none(), "it is asked once");
}

#[test]
fn a_place_that_is_dropped_is_opened_and_esc_stops_the_picking() {
    let outside = project();
    outside.write("assets/images/door.png", png(RED, 4));
    let Some(mut screen) = open(&outside.0) else {
        return;
    };
    select(&mut screen, "Sign");
    "Texture".clone_into(&mut screen.editor.state.property_filter);
    screen.rest();
    press(&mut screen, "Pick Texture");
    settle(&mut screen);
    screen.tap(Key::Escape);
    screen.rest();
    assert!(screen.editor.state.assets.giving.is_none());
    press(&mut screen, "images/door.png");
    let texture = format!("{:?}", get(&screen.editor.state, "Sign", "Texture"));
    assert!(!texture.contains("door"), "{texture}");
    // The system's dialog is the window's to open.
    while screen.editor.state.take_ask().is_some() {}
    press(&mut screen, "Add\u{2026}");
    assert_eq!(screen.editor.state.take_ask(), Some(Ask::ChooseAssets));
    let other = project();
    screen.drop_files(std::slice::from_ref(&other.0));
    screen.rest();
    let document = screen.editor.state.document.as_ref().unwrap();
    assert!(document.game().unwrap().starts_with(&other.0));
}
