//! Who owns what is in a place, and playing it: what is changed goes to the file of who owns
//! it and nowhere else, and what is done to a running game goes nowhere but where it is kept.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use placewright_core::{InstanceId, Value};
use placewright_editor::document::Document;
use placewright_editor::owners::Owner;
use placewright_editor::playing::Made;
use placewright_editor::state::Ask;
use placewright_editor::{Editor, State};
use placewright_testkit::places;
use placewright_testkit::process::{self, REQUIRE_VARIABLE, SOFTWARE_VARIABLE};

use crate::building::{press, select};
use crate::making::Outside;
use crate::saving::{contents, differences};
use crate::support::{keep, Screen};
use crate::worlds::{get, named as find, whole};

const GAME: &str = "[game]\nname = \"Yard\"\n\n[[places]]\nname = \"Main\"\nfile = \"main\"\n";

const PLACE: &str = r#"{
  "name": "Main",
  "tree": {
    "$className": "DataModel",
    "ServerScriptService": { "Code": { "$path": "code" } },
    "Workspace": {
      "$path": "world",
      "Ground": {
        "$className": "Part",
        "$properties": { "Anchored": true, "Position": [0, -1, 0], "Size": [60, 2, 60] }
      }
    }
  }
}
"#;

const BLOCK: &str = r#"{
  "className": "Part",
  "properties": { "Anchored": true, "Position": [0, 2, 0], "Size": [4, 4, 4] }
}
"#;

/// The third line makes a part.
const SCRIPT: &str = "\
print('played', workspace.Block.Size.X)

local made = Instance.new('Part')
made.Name = 'Made'
made.Anchored = true
made.Position = Vector3.new(8, 2, 0)
made.Parent = workspace
";

fn project() -> Outside {
    let outside = Outside::new();
    outside.write("placewright.toml", GAME);
    outside.write("main/default.project.json", PLACE);
    outside.write("main/world/Block.model.json", BLOCK);
    outside.write("main/code/Main.server.luau", SCRIPT);
    outside.write("main/code/Greeting.txt", "hello");
    outside
}

fn editor(folder: &Path, auto: bool) -> Editor {
    let mut editor = Editor::new(None);
    editor.state.preferences.auto_save = auto;
    let mut options: Vec<String> = ["--quality", "1", "--size", "640x360"]
        .map(str::to_owned)
        .into();
    let gpu = process::gpu(std::env::var_os(SOFTWARE_VARIABLE));
    options.extend(gpu.iter().map(|word| (*word).to_owned()));
    let program = format!("placewright-cli{}", std::env::consts::EXE_SUFFIX);
    editor.state.plays.program = Some(process::build_folder().join(program));
    editor.state.plays.options = options;
    editor.state.plays.hidden = true;
    editor.state.open(folder);
    editor
}

fn screen(folder: &Path, auto: bool) -> Option<Screen> {
    let mut screen = Screen::new(editor(folder, auto), [1400, 860], 1.0)?;
    screen.rest();
    Some(screen)
}

fn place(state: &State) -> &Document {
    state.edited().unwrap()
}

fn owner(state: &State, name: &str) -> (Owner, String) {
    let place = place(state);
    let owner = place.owner(find(state, name));
    let file = match &owner {
        Owner::Editor(file) | Owner::Code(file) => file.clone(),
        Owner::PlaceFile(file) => Some(file.clone()),
    };
    let file = file.map_or_else(String::new, |file| place.file_name(&file));
    (owner, file)
}

#[test]
fn a_change_goes_to_the_file_of_who_owns_it_and_nowhere_else() {
    let outside = project();
    let Some(mut screen) = screen(&outside.0, true) else {
        return;
    };
    let before = contents(&outside.0);
    let state = &mut screen.editor.state;
    let of = |state: &State, name: &str| match owner(state, name) {
        (Owner::Editor(_), file) => format!("here: {file}"),
        (Owner::Code(_), file) => format!("code: {file}"),
        (Owner::PlaceFile(_), file) => format!("Studio: {file}"),
    };
    assert_eq!(of(state, "Block"), "here: main/world/Block.model.json");
    assert_eq!(of(state, "Ground"), "here: main/default.project.json");
    assert_eq!(of(state, "Main"), "code: main/code/Main.server.luau");
    assert_eq!(of(state, "Greeting"), "code: main/code/Greeting.txt");
    assert_eq!(of(state, "Code"), "code: main/code");

    // Code is not changed here, and no file is another for having tried.
    let tries: [(&str, &str, Value); 3] = [
        ("Main", "Source", "print('no')".into()),
        ("Main", "Enabled", Value::Bool(false)),
        ("Greeting", "Value", "bye".into()),
    ];
    for (name, property, value) in tries {
        let id = find(state, name);
        let was = get(state, name, property);
        let done = state.edit("Change", |edit| edit.set(id, property, value));
        assert!(done.is_none(), "{name} was changed");
        assert_eq!(get(state, name, property), was);
    }
    let id = find(state, "Main");
    let tagged = state.edit("Tag", |edit| edit.add_tag(id, "no"));
    assert!(tagged.is_none());
    screen.wait();
    let troubles = screen.troubles();
    // The same said twice in a row is one line.
    assert_eq!(troubles.len(), 3, "{troubles:?}");
    let said = "Change: Main is code, which is changed in main/code/Main.server.luau";
    assert!(troubles.contains(&said.to_owned()), "{troubles:?}");
    assert!(differences(&before, &contents(&outside.0)).is_empty());

    // What the editor writes is in that one file.
    for (name, file) in [
        ("Block", "main/world/Block.model.json"),
        ("Ground", "main/default.project.json"),
    ] {
        let before = contents(&outside.0);
        let state = &mut screen.editor.state;
        let id = find(state, name);
        state.edit("Change", |edit| {
            edit.set(id, "Transparency", Value::Number(0.25))
        });
        screen.wait();
        let after = contents(&outside.0);
        let changed: Vec<_> = after
            .iter()
            .filter(|(path, bytes)| before.get(*path) != Some(*bytes))
            .map(|(path, _)| path.to_string_lossy().replace('\\', "/"))
            .collect();
        assert!(
            matches!(&changed[..], [one] if one.ends_with(file)),
            "{name}: {changed:?}"
        );
        assert_eq!(before.len(), after.len());
    }
}

#[test]
fn a_script_is_opened_in_vs_code_and_its_properties_are_not_changed_here() {
    let outside = project();
    let Some(mut screen) = screen(&outside.0, true) else {
        return;
    };
    select(&mut screen, "Main");
    screen.editor.state.reveal_selected();
    screen.rest();
    assert!(screen
        .find(Role::Label, "Code, in main/code/Main.server.luau")
        .is_some());
    assert!(screen.find(Role::TextInput, "New tag").is_none());
    for (theme, name) in [
        (egui::Theme::Dark, "code-dark.png"),
        (egui::Theme::Light, "code-light.png"),
    ] {
        screen.theme = theme;
        screen.rest();
        keep(&screen.picture(), name);
    }
    screen.press(Role::Button, "Open in VS Code");
    let Some(Ask::ShowCode(file, None)) = screen.editor.state.take_ask() else {
        panic!("it is not opened");
    };
    assert!(file.ends_with("main/code/Main.server.luau"), "{file:?}");
    select(&mut screen, "Block");
    screen.rest();
    assert!(screen
        .find(Role::Label, "In main/world/Block.model.json")
        .is_some());
    assert!(screen.find(Role::Button, "Open in VS Code").is_none());
    assert!(screen.find(Role::TextInput, "New tag").is_some());
}

#[test]
fn the_world_of_a_place_file_is_changed_in_studio() {
    let outside = project();
    let world = fs::read(places::path(places::BASEPLATE)).unwrap();
    outside.write("World.rbxlx", world);
    outside.write(
        "placewright.toml",
        GAME.to_owned() + "world = \"World.rbxlx\"\n",
    );
    let code = PLACE.replace("\"$path\": \"world\",", "");
    outside.write("main/default.project.json", code);
    let Some(mut screen) = screen(&outside.0, true) else {
        return;
    };
    let before = contents(&outside.0);
    let state = &mut screen.editor.state;
    let (of, file) = owner(state, "Baseplate");
    assert!(matches!(of, Owner::PlaceFile(_)), "{of:?}");
    assert_eq!(file, "World.rbxlx");
    assert!(matches!(owner(state, "Main").0, Owner::Code(_)));
    let id = find(state, "Baseplate");
    let done = state.edit("Change", |edit| {
        edit.set(id, "Transparency", Value::Number(0.5))
    });
    assert!(done.is_none());
    state.selection.set([id]);
    screen.wait();
    assert!(screen
        .find(Role::Label, "In World.rbxlx, which is changed in Studio")
        .is_some());
    assert!(differences(&before, &contents(&outside.0)).is_empty());
}

/// Waits until something is so, as the editor goes on. Gives whether there was a window for
/// the game to be played in.
#[track_caller]
fn wait_for(screen: &mut Screen, what: &str, is: impl Fn(&Screen) -> bool) -> bool {
    let began = Instant::now();
    loop {
        screen.step(Vec::new());
        if is(screen) {
            return true;
        }
        let said = said(screen);
        if process::says_no_graphics(&said) {
            process::no_graphics(std::env::var_os(REQUIRE_VARIABLE), &said);
            return false;
        }
        assert!(
            screen.editor.state.is_playing() && began.elapsed() < Duration::from_secs(90),
            "{what} did not come:\n{said}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn said(screen: &Screen) -> String {
    let lines = screen.editor.state.output.lines().iter();
    lines
        .map(|line| line.words.clone() + "\n")
        .collect::<String>()
}

fn has(screen: &Screen, name: &str) -> bool {
    let document = screen.editor.state.document.as_ref().unwrap();
    let model = document.model();
    let all = model.descendants(model.root()).unwrap();
    all.iter().any(|id| &*model.name(*id).unwrap() == name)
}

/// What the place as it is edited has, whatever is shown.
fn edited(screen: &Screen, id: InstanceId, property: &str) -> Value {
    let place = place(&screen.editor.state);
    place.model().get(id, property).unwrap()
}

fn change(screen: &mut Screen, name: &str, property: &str, value: Value) {
    let state = &mut screen.editor.state;
    let id = find(state, name);
    let done = state.edit("Change", |edit| edit.set(id, property, value));
    assert!(done.is_some(), "{:?}", screen.troubles());
}

#[test]
fn what_is_changed_in_a_running_game_is_gone_with_it_unless_it_is_kept() {
    let outside = project();
    let Some(mut screen) = screen(&outside.0, false) else {
        return;
    };
    let before = contents(&outside.0);
    // Not saved, and played all the same.
    change(
        &mut screen,
        "Block",
        "Size",
        Value::Vector3([8.0, 4.0, 4.0]),
    );
    select(&mut screen, "Block");
    let (block, ground) = {
        let state = &screen.editor.state;
        (find(state, "Block"), find(state, "Ground"))
    };
    let camera = screen.editor.state.camera.camera();
    let serial = place(&screen.editor.state).serial();
    let was = whole(place(&screen.editor.state).model());
    press(&mut screen, Key::F5, Modifiers::NONE);
    assert!(screen.editor.state.is_playing());
    if !wait_for(&mut screen, "the game", |screen| {
        screen.editor.state.shows_game() && said(screen).contains("played 8") && has(screen, "Made")
    }) {
        return;
    }
    assert!(screen.find(Role::Label, "playing").is_some());
    // The same is selected, in the running game's tree.
    let played = find(&screen.editor.state, "Block");
    assert_eq!(screen.editor.state.selection.ids(), [played]);
    assert_eq!(screen.editor.state.made(played), Some(Made::Place(block)));

    // What a script made names the line.
    select(&mut screen, "Made");
    screen.rest();
    let made = "Made by main/code/Main.server.luau, line 3";
    assert!(screen.find(Role::Label, made).is_some());
    let why = screen.editor.state.cannot_keep().unwrap();
    assert!(why.contains("has no file to be kept in"), "{why}");
    screen.press(Role::Button, "Open in VS Code");
    let ask = screen.editor.state.take_ask();
    assert!(matches!(ask, Some(Ask::ShowCode(_, Some(3)))), "{ask:?}");

    // What is changed is in the game alone, and is not saved with the place.
    change(&mut screen, "Ground", "Transparency", Value::Number(0.5));
    change(&mut screen, "Block", "Transparency", Value::Number(0.25));
    change(&mut screen, "Made", "Transparency", Value::Number(0.25));
    screen.wait();
    for id in [block, ground] {
        assert_eq!(edited(&screen, id, "Transparency"), Value::Number(0.0));
    }
    screen.editor.state.save();
    let saved = contents(&outside.0);
    let size = fs::read_to_string(outside.0.join("main/world/Block.model.json")).unwrap();
    assert!(
        size.contains('8') && !size.contains("Transparency"),
        "{size}"
    );

    // Kept, it is one step of the place's.
    select(&mut screen, "Block");
    screen.rest();
    for (theme, name) in [
        (egui::Theme::Dark, "playing-dark.png"),
        (egui::Theme::Light, "playing-light.png"),
    ] {
        screen.theme = theme;
        screen.rest();
        keep(&screen.picture(), name);
    }
    screen.press(Role::Button, "Keep in project");
    screen.rest();
    let kept = |screen: &Screen| edited(screen, block, "Transparency");
    assert_eq!(kept(&screen), Value::Number(0.25));
    assert_eq!(edited(&screen, ground, "Transparency"), Value::Number(0.0));
    assert_eq!(
        screen.editor.state.cannot_keep().unwrap(),
        "Nothing in it was changed here as the game ran"
    );
    press(&mut screen, Key::Z, Modifiers::COMMAND);
    assert_eq!(kept(&screen), Value::Number(0.0));
    // It is in the running game still.
    assert_eq!(
        get(&screen.editor.state, "Block", "Transparency"),
        Value::Number(0.25)
    );
    press(&mut screen, Key::Y, Modifiers::COMMAND);
    assert_eq!(kept(&screen), Value::Number(0.25));
    assert!(differences(&saved, &contents(&outside.0)).is_empty());

    // A script that is saved starts the game again, and what was done to it is gone.
    let script = SCRIPT.replace("'played'", "'again'");
    outside.write("main/code/Main.server.luau", &script);
    wait_for(&mut screen, "the game again", |screen| {
        said(screen).contains("again 8")
            && has(screen, "Made")
            && get(&screen.editor.state, "Ground", "Transparency") == Value::Number(0.0)
    });
    assert!(screen.editor.state.shows_game());

    // And the place is as it was.
    screen.key(Key::F5, true, Modifiers::SHIFT);
    screen.key(Key::F5, false, Modifiers::SHIFT);
    screen.rest();
    let state = &screen.editor.state;
    assert!(!state.is_playing());
    let now = state.document.as_ref().unwrap();
    assert_eq!(now.serial(), serial);
    assert_eq!(state.selection.ids(), [block]);
    assert_eq!(state.camera.camera(), camera);
    assert!(!has(&screen, "Made"));
    assert_eq!(
        get(&screen.editor.state, "Ground", "Transparency"),
        Value::Number(0.0)
    );
    assert_eq!(kept(&screen), Value::Number(0.25));
    let troubles = screen.troubles();
    assert!(troubles.is_empty(), "{troubles:?}");

    // The steps are as they were, with what was kept the last.
    press(&mut screen, Key::Z, Modifiers::COMMAND);
    assert_eq!(whole(place(&screen.editor.state).model()), was);
    press(&mut screen, Key::Z, Modifiers::COMMAND);
    screen.editor.state.save();
    outside.write("main/code/Main.server.luau", SCRIPT);
    let wrong = differences(&before, &contents(&outside.0));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_program_out_of_a_folder_that_is_not_trusted_is_asked_about() {
    let outside = project();
    outside.write(
        "package.json",
        "{\"devDependencies\": {\"roblox-ts\": \"3\"}}",
    );
    outside.write("tsconfig.json", "{}");
    let Some(mut screen) = screen(&outside.0, true) else {
        return;
    };
    screen.press(Role::Button, "Play");
    screen.rest();
    assert!(!screen.editor.state.is_playing());
    assert!(screen
        .find(Role::Label, "Do you trust this folder?")
        .is_some());
    screen.press(Role::Button, "Cancel");
    screen.rest();
    assert!(!screen.editor.state.is_playing());
    // Nothing of the folder is run, and the game is.
    screen.press(Role::Button, "Play");
    screen.rest();
    screen.press(Role::Button, "Play as last compiled");
    if !wait_for(&mut screen, "the game", |screen| {
        said(screen).contains("played 4")
    }) {
        return;
    }
    assert!(!said(&screen).contains("compiling"), "{}", said(&screen));
    screen.press(Role::Button, "Stop");
    screen.rest();
    assert!(!screen.editor.state.is_playing());
}

#[test]
fn a_game_that_cannot_be_started_says_so() {
    let outside = project();
    let Some(mut screen) = screen(&outside.0, true) else {
        return;
    };
    screen.editor.state.plays.program = Some(outside.0.join("none"));
    press(&mut screen, Key::F5, Modifiers::NONE);
    let began = Instant::now();
    while screen.editor.state.is_playing() && began.elapsed() < Duration::from_secs(30) {
        screen.step(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    let troubles = screen.troubles();
    assert!(
        matches!(&troubles[..], [one] if one.contains("cannot be started")),
        "{troubles:?}"
    );
    // The place is there to go on with.
    change(&mut screen, "Block", "Transparency", Value::Number(0.5));
}
