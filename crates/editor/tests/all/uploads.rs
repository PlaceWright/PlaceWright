//! Uploading the project's assets from the window, against a stand-in for the service on this
//! computer. Nothing here reaches Roblox, and the key is made up.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Theme};
use placewright_download::keys::{self, KeyStore};
use placewright_download::OpenCloud as Client;
use placewright_editor::assets::uploading::Means;
use placewright_editor::state::Ask;
use placewright_testkit::open_cloud::{Instead, OpenCloud, KEY, USER};
use placewright_upload::Pace;

use crate::assets::{holding, open, png, project, settle, wav, RED};
use crate::making::Outside;
use crate::support::{keep, Screen};

/// The editor on a project, with the stand-in for the service and a store of keys in a folder
/// of its own.
fn screen(project: &Path, service: &OpenCloud, store: &Path) -> Option<Screen> {
    let mut screen = open(project)?;
    let file = store.join("api-keys");
    screen.editor.state.assets.uploading.set_means(Means {
        keys: Arc::new(move || Box::new(keys::File::at(file.clone())) as Box<dyn KeyStore>),
        service: Arc::new(Client::at(&service.address)),
        pace: Pace {
            first: Duration::from_millis(1),
            longest: Duration::from_millis(20),
            rounds: 40,
        },
    });
    assert!(screen.editor.act("upload-assets"));
    settle(&mut screen);
    Some(screen)
}

fn press(screen: &mut Screen, name: &str) {
    screen.press(Role::Button, name);
    screen.rest();
}

fn type_in(screen: &mut Screen, role: Role, name: &str, text: &str) {
    screen.press(role, name);
    screen.step(vec![Event::Text(text.to_owned())]);
    screen.rest();
}

fn wait_for_end(screen: &mut Screen) {
    screen.until("ended", |screen| {
        !screen.editor.state.assets.uploading.is_going()
    });
    settle(screen);
}

fn output(screen: &Screen) -> String {
    let lines = screen.editor.state.output.lines().iter();
    lines.map(|line| format!("{}\n", line.words)).collect()
}

/// A project that uses two images and a sound, and has an image that nothing uses.
fn with_assets() -> Outside {
    let outside = project();
    outside.write("assets/images/door.png", png(RED, 64));
    outside.write("assets/images/wall.png", png([1, 2, 200, 255], 64));
    outside.write("assets/images/spare.png", png([9, 9, 9, 255], 64));
    outside.write("assets/sounds/bell.wav", wav());
    outside.write(
        "main/server/Ring.server.luau",
        "print('asset://images/door.png', 'asset://images/wall.png', 'asset://sounds/bell.wav')\n",
    );
    outside
}

/// A copy of a project, as another person of the team has it.
fn clone_of(project: &Path) -> Outside {
    let clone = Outside::new();
    for (name, path) in placewright_native::files::under(project) {
        // What git leaves alone is not in it.
        if !name.starts_with(".placewright") {
            clone.write(&name, fs::read(path).unwrap());
        }
    }
    clone
}

#[test]
fn a_second_upload_sends_what_changed_and_a_clone_nothing_and_no_key_is_anywhere() {
    let (outside, store) = (with_assets(), Outside::new());
    let service = OpenCloud::start();
    let Some(mut screen) = screen(&outside.0, &service, &store.0) else {
        return;
    };
    keep(&screen.picture(), "upload-empty-dark.png");
    assert!(screen
        .find(Role::Button, "Upload 3 files to user 7")
        .is_none());
    type_in(
        &mut screen,
        Role::TextInput,
        "The owner's id",
        &USER.to_string(),
    );
    settle(&mut screen);
    type_in(&mut screen, Role::PasswordInput, "Paste the key", KEY);
    let mut told = screen.told();
    let picture = screen.picture();
    keep(&picture, "upload-key-dark.png");
    press(&mut screen, "Keep the key");
    settle(&mut screen);
    told.push_str(&screen.told());
    // All that will be sent is in the window, and nothing was sent.
    for file in ["images/door.png", "images/wall.png", "sounds/bell.wav"] {
        let ticked = screen.find(Role::CheckBox, file);
        let ticked = ticked
            .unwrap_or_else(|| panic!("{file} is not shown"))
            .toggled();
        assert_eq!(ticked, Some(egui::accesskit::Toggled::True), "{file}");
    }
    let spare = screen.find(Role::CheckBox, "images/spare.png").unwrap();
    assert_eq!(spare.toggled(), Some(egui::accesskit::Toggled::False));
    assert!(
        service.state().requests.is_empty(),
        "it asked before it was told to"
    );
    keep(&screen.picture(), "upload-dark.png");
    screen.theme = Theme::Light;
    screen.rest();
    keep(&screen.picture(), "upload-light.png");
    press(&mut screen, "Upload 3 files to user 7");
    wait_for_end(&mut screen);
    told.push_str(&screen.told());
    keep(&screen.picture(), "upload-done-light.png");
    assert_eq!(service.take_names(), ["door", "wall", "bell"]);
    assert!(output(&screen).contains("images/door.png is rbxassetid://"));

    // The second sends what changed.
    outside.write("assets/images/wall.png", png([200, 200, 0, 255], 64));
    screen.until("seen", |screen| {
        screen
            .find(Role::Button, "Upload 1 file to user 7")
            .is_some()
    });
    // The window is as large as what is in it, and stays in the middle.
    screen.rest();
    press(&mut screen, "Upload 1 file to user 7");
    wait_for_end(&mut screen);
    assert_eq!(service.take_names(), ["wall"]);
    assert!(screen.find(Role::Button, "Nothing to upload").is_some());
    assert!(screen.troubles().is_empty(), "{:?}", screen.troubles());
    told.push_str(&screen.told());

    // A teammate has nothing to send, and the service is not asked.
    let clone = clone_of(&outside.0);
    let asked = service.state().requests.len();
    let mut theirs = self::screen(&clone.0, &service, &store.0).unwrap();
    assert!(theirs.find(Role::Button, "Nothing to upload").is_some());
    assert_eq!(
        theirs
            .editor
            .state
            .assets
            .uploading
            .to()
            .map(|to| to.to_string()),
        Some("user 7".into())
    );

    // The place they export has an id for each path.
    let file = clone.0.join("Main.rbxlx");
    press(&mut theirs, "Export the place\u{2026}");
    assert_eq!(
        theirs.editor.state.take_ask(),
        Some(Ask::ChooseExport("main".to_owned()))
    );
    theirs.editor.state.export(file.clone());
    theirs.until("exported", |screen| {
        output(screen).contains("wrote Main.rbxlx")
    });
    let place = fs::read_to_string(&file).unwrap();
    assert!(!place.contains("asset://images") && !place.contains("asset://sounds"));
    assert_eq!(place.matches("rbxassetid://").count(), 3, "{place}");
    let script = fs::read_to_string(clone.0.join("main/server/Ring.server.luau")).unwrap();
    assert!(
        script.contains("asset://images/door.png"),
        "the source keeps its paths"
    );
    assert_eq!(
        service.state().requests.len(),
        asked,
        "a clone asked the service"
    );
    assert!(theirs.troubles().is_empty(), "{:?}", theirs.troubles());

    // The key is in the store it was given to, and nowhere else.
    for folder in [&outside.0, &clone.0] {
        assert!(
            holding(folder, KEY).is_empty(),
            "{:?}",
            holding(folder, KEY)
        );
    }
    assert_eq!(holding(&store.0, KEY).len(), 1);
    told.push_str(&theirs.told());
    told.push_str(&output(&screen));
    told.push_str(&output(&theirs));
    told.push_str(&format!(
        "{:?}",
        screen
            .editor
            .state
            .assets
            .uploading
            .run
            .as_ref()
            .map(|run| &run.ended)
    ));
    assert!(!told.contains(KEY));
    assert!(
        told.contains("My account"),
        "what is told was not looked at"
    );
}

#[test]
fn a_refusal_and_a_lost_connection_are_shown_and_what_may_be_there_waits_for_a_word() {
    let (outside, store) = (with_assets(), Outside::new());
    let service = OpenCloud::start();
    service
        .state()
        .instead
        .extend([Instead::Become("It is not allowed"), Instead::TakeAndCut]);
    let Some(mut screen) = screen(&outside.0, &service, &store.0) else {
        return;
    };
    type_in(
        &mut screen,
        Role::TextInput,
        "The owner's id",
        &USER.to_string(),
    );
    type_in(&mut screen, Role::PasswordInput, "Paste the key", KEY);
    press(&mut screen, "Keep the key");
    settle(&mut screen);
    press(&mut screen, "Upload 3 files to user 7");
    wait_for_end(&mut screen);
    keep(&screen.picture(), "upload-failed-dark.png");
    let told = screen.told();
    for words in [
        "It is not allowed",
        "images/wall.png may be there or not",
        "sounds/bell.wav was not sent",
    ] {
        assert!(told.contains(words), "{words} is not told");
    }
    assert!(!told.contains(KEY));
    // The sound alone is sent without another word.
    let sent = service.take_names();
    press(&mut screen, "Upload 1 file to user 7");
    wait_for_end(&mut screen);
    assert_eq!(service.take_names(), ["bell"], "after {sent:?}");
    // The one in doubt is sent again once the person says so.
    screen.press(Role::CheckBox, "images/wall.png");
    screen.rest();
    press(&mut screen, "Upload 1 file to user 7");
    wait_for_end(&mut screen);
    assert_eq!(service.take_names(), ["wall"]);
}

#[test]
fn an_upload_is_stopped_and_closing_the_editor_waits_for_that() {
    let (outside, store) = (with_assets(), Outside::new());
    let service = OpenCloud::start();
    // It takes its time with each, so that one is stopped before the next.
    service.state().slow = Duration::from_secs(2);
    let Some(mut screen) = screen(&outside.0, &service, &store.0) else {
        return;
    };
    type_in(
        &mut screen,
        Role::TextInput,
        "The owner's id",
        &USER.to_string(),
    );
    type_in(&mut screen, Role::PasswordInput, "Paste the key", KEY);
    press(&mut screen, "Keep the key");
    settle(&mut screen);
    // The first picture takes a while, and the next is soon there.
    screen.picture();
    screen.press(Role::Button, "Upload 3 files to user 7");
    screen.step(Vec::new());
    screen.step(Vec::new());
    assert!(screen.editor.state.assets.uploading.is_going());
    keep(&screen.picture(), "upload-going-dark.png");
    while screen.editor.state.take_ask().is_some() {}
    screen.editor.state.quit();
    assert!(screen.editor.state.take_ask().is_none(), "it did not wait");
    wait_for_end(&mut screen);
    let mut asks = Vec::new();
    while let Some(ask) = screen.editor.state.take_ask() {
        asks.push(ask);
    }
    assert_eq!(asks, [Ask::Quit]);
    // What was on its way arrived, and is in the record. The others are still to be sent.
    assert_eq!(service.take_names(), ["door"]);
    let lock = fs::read_to_string(outside.0.join("assets.lock.toml")).unwrap();
    assert!(
        lock.contains("images/door.png") && !lock.contains("wall"),
        "{lock}"
    );
    service.state().slow = Duration::ZERO;
    screen.press(Role::Button, "Upload 2 files to user 7");
    wait_for_end(&mut screen);
    assert_eq!(service.take_names(), ["wall", "bell"]);
}

#[test]
fn a_key_that_is_none_is_not_kept_and_one_that_is_kept_can_be_forgotten() {
    let (outside, store) = (with_assets(), Outside::new());
    let service = OpenCloud::start();
    let Some(mut screen) = screen(&outside.0, &service, &store.0) else {
        return;
    };
    type_in(
        &mut screen,
        Role::PasswordInput,
        "Paste the key",
        "two words",
    );
    press(&mut screen, "Keep the key");
    assert!(screen.told().contains("has no spaces"));
    assert!(holding(&store.0, "two").is_empty());
    for _ in 0..9 {
        screen.press(Role::PasswordInput, "Paste the key");
        crate::building::press(&mut screen, Key::A, Modifiers::COMMAND);
        crate::building::press(&mut screen, Key::Delete, Modifiers::NONE);
    }
    type_in(&mut screen, Role::PasswordInput, "Paste the key", KEY);
    press(&mut screen, "Keep the key");
    settle(&mut screen);
    assert_eq!(holding(&store.0, KEY).len(), 1);
    press(&mut screen, "Forget My account");
    settle(&mut screen);
    assert!(holding(&store.0, KEY).is_empty());
    assert!(service.state().requests.is_empty());
}
