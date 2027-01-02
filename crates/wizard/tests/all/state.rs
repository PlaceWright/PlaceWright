//! The wizard's logic, with no window: steps, places, saving and opening.

use crate::common;

use placewright_packager::{inspect, project};
use placewright_testkit::places;
use placewright_wizard::{Notice, Step, Wizard};

#[test]
fn the_steps_go_on_only_when_nothing_stops_them() {
    let folder = common::folder("steps");
    let mut wizard = Wizard::new();
    assert_eq!(wizard.step(), Step::Start);
    assert!(!wizard.can_back());
    wizard.start_new();
    assert_eq!(wizard.step(), Step::Places);
    assert!(wizard.problem(Step::Places).is_some());
    assert!(!wizard.can_next());
    wizard.next();
    assert_eq!(wizard.step(), Step::Places);
    wizard.go(Step::Build);
    assert_eq!(
        wizard.step(),
        Step::Places,
        "a later step cannot be reached yet"
    );

    wizard
        .add_place(&common::small_place(&folder, "Lobby.rbxlx"))
        .unwrap();
    assert_eq!(
        wizard.project().name,
        "Lobby",
        "the first place names the game"
    );
    assert!(wizard.can_next());
    wizard.next();
    assert_eq!(wizard.step(), Step::Assets);
    wizard.next();
    assert_eq!(wizard.step(), Step::Outputs);
    wizard.next();
    assert_eq!(wizard.step(), Step::Game);
    wizard.set_name("a/b");
    assert!(wizard
        .problem(Step::Game)
        .unwrap()
        .starts_with("The game's name"));
    assert!(!wizard.can_next());
    assert!(!wizard.can_reach(Step::Build));
    wizard.set_name("Two Rooms");
    wizard.next();
    assert_eq!(wizard.step(), Step::Build);
    assert!(!wizard.can_next());
    wizard.back();
    assert_eq!(wizard.step(), Step::Game);
    wizard.go(Step::Start);
    assert_eq!(wizard.step(), Step::Start);
}

#[test]
fn a_file_that_is_not_a_place_is_refused_with_the_packagers_message() {
    let folder = common::folder("not-a-place");
    let path = folder.join("notes.rbxl");
    std::fs::write(&path, "not a place").unwrap();
    let expected = inspect(&path).unwrap_err();

    let mut wizard = Wizard::new();
    wizard.start_new();
    assert_eq!(wizard.add_place(&path).unwrap_err(), expected);
    assert_eq!(wizard.notice, Some(Notice::Refused(expected)));
    assert!(wizard.project().places.is_empty());

    let missing = folder.join("missing.rbxl");
    let expected = inspect(&missing).unwrap_err();
    assert_eq!(wizard.add_place(&missing).unwrap_err(), expected);
}

/// A place that is a project folder is added by its folder or its file, is called after its
/// folder, and says what is wrong in its files.
#[test]
fn a_project_folder_is_added_as_a_place() {
    let folder = common::folder("project-folders");
    places::copy_of_project("two-places", &folder);
    std::fs::remove_file(folder.join(project::FILE_NAME)).unwrap();
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard.add_place(&folder.join("places/arena")).unwrap();
    let file = folder.join("places/lobby/default.project.json");
    wizard.add_place(&file).unwrap();
    let again = wizard.add_place(&folder.join("places/lobby"));
    assert!(again.unwrap_err().contains("already one of"));
    assert_eq!(wizard.project().name, "arena");
    assert_eq!(wizard.place_title(1), "lobby");
    assert!(
        wizard.project().places[1].start,
        "it is named as a lobby is"
    );
    wizard.type_place_id(0, "102");
    wizard.type_place_id(1, "103");
    assert!(wizard.place_warnings(0).is_empty());
    let said = wizard.place_warnings(1);
    assert!(said[0].contains("`placeId` is 101"), "{said:?}");

    let saved = folder.join(project::FILE_NAME);
    wizard.save_as(&saved).unwrap();
    let back = project::read(&saved).unwrap();
    let written = back.places[1].file.to_string_lossy().replace('\\', "/");
    assert_eq!(written, "places/lobby/default.project.json");
}

/// A project folder's world may be a place file's: it is chosen and taken out, one that
/// cannot be read changes nothing, and it is saved from the folder the project is in.
#[test]
fn a_project_folder_takes_its_world_from_a_place_file() {
    let folder = common::folder("worlds");
    places::copy_of_project("code-only", &folder);
    std::fs::remove_file(folder.join(project::FILE_NAME)).unwrap();
    std::fs::copy(places::path(places::BASEPLATE), folder.join("World.rbxlx")).unwrap();
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard.add_place(&folder).unwrap();
    assert!(wizard.is_folder(0));
    let alone = wizard.summaries()[0].instances;

    wizard
        .set_world(0, Some(&folder.join("World.rbxlx")))
        .unwrap();
    let with_world = wizard.summaries()[0].instances;
    assert!(with_world > alone, "{with_world} and {alone}");
    let refused = wizard.set_world(0, Some(&folder.join("None.rbxl")));
    assert!(refused.unwrap_err().contains("cannot be read"));
    assert!(wizard.project().places[0].world.is_some());

    let saved = folder.join(project::FILE_NAME);
    wizard.save_as(&saved).unwrap();
    let back = project::read(&saved).unwrap();
    assert_eq!(back.places[0].world, Some("World.rbxlx".into()));
    let mut again = Wizard::new();
    again.open(&saved).unwrap();
    assert_eq!(again.summaries()[0].instances, with_world);

    again.set_world(0, None).unwrap();
    assert_eq!(again.summaries()[0].instances, alone);
    assert!(again.changed() && again.project().places[0].world.is_none());
}

#[test]
fn places_have_their_own_ids_and_one_start() {
    let folder = common::folder("places");
    let mut wizard = Wizard::new();
    wizard.start_new();
    let lobby = common::small_place(&folder, "Lobby.rbxlx");
    wizard.add_place(&lobby).unwrap();
    wizard
        .add_place(&common::small_place(&folder, "Arena.rbxlx"))
        .unwrap();
    assert!(wizard.add_place(&lobby).is_err(), "a place is added once");
    let places = &wizard.project().places;
    assert_eq!((places[0].id, places[1].id), (1, 2));
    assert!(places[0].start && !places[1].start);
    let summary = &wizard.summaries()[0];
    assert_eq!((summary.scripts, summary.unresolved), (0, 0));
    assert!(summary.instances >= 2);

    wizard.type_place_id(1, "1");
    let places = &wizard.project().places;
    assert_eq!(
        (places[0].id, places[1].id),
        (2, 1),
        "one not typed moves away"
    );
    wizard.type_place_id(0, "1");
    assert!(!wizard.can_next(), "ids are each the place's own");
    wizard.type_place_id(1, "7");
    assert!(wizard.can_next());
    wizard.set_start(1);
    wizard.set_max_players(1, 9000);
    let places = &wizard.project().places;
    assert!(!places[0].start && places[1].start);
    assert_eq!(
        (places[1].id, places[1].max_players),
        (7, project::MOST_PLAYERS)
    );

    wizard.remove_place(1);
    assert!(
        wizard.project().places[0].start,
        "the first place left is the start"
    );
    assert_eq!(wizard.summaries().len(), 1);
}

#[test]
fn a_project_saved_from_the_wizard_reads_back_the_same() {
    let folder = common::folder("save");
    let place = places::baseplate_file(std::env::var_os(places::BASEPLATE_VARIABLE));
    let inner = common::small_place(&folder, "Arena.rbxlx");
    let mut wizard = Wizard::new();
    wizard.start_new();
    wizard.add_place(&place).unwrap();
    wizard.add_place(&inner).unwrap();
    wizard.set_start(0);
    wizard.set_name("Baseplate Game");
    wizard.set_max_players(1, 8);
    assert!(wizard.changed());

    let path = folder.join(project::FILE_NAME);
    wizard.save_as(&path).unwrap();
    assert!(!wizard.changed());
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(text, wizard.to_toml());
    let back = project::read(&path).unwrap();
    assert_eq!(back.name, "Baseplate Game");
    assert_eq!(back.places, wizard.project().places);
    assert_eq!(
        back.places[1].file,
        std::path::PathBuf::from("Arena.rbxlx"),
        "a place in the project's folder is written from it"
    );
    assert_eq!(
        back.place_path(&back.places[0]),
        std::path::absolute(&place).unwrap()
    );
    assert_eq!(back.to_toml(), text, "it reads back the same");
}

/// The wizard has no screen for Android yet, and a project that is made for it stays so.
#[test]
fn a_projects_android_fields_are_kept() {
    let folder = common::folder("android");
    common::small_place(&folder, "Lobby.rbxlx");
    let path = folder.join(project::FILE_NAME);
    let text = "[game]\nname = \"Lobby\"\n\n[[places]]\nfile = \"Lobby.rbxlx\"\n\n\
                [outputs]\nstandalone-android = true # phones too\n\n\
                [android]\nstandalone-app-id = \"com.studio.lobby\" # for good\n\
                build-number = 4\nkey = \"keys\"\n";
    std::fs::write(&path, text).unwrap();
    let mut wizard = Wizard::new();
    wizard.open(&path).unwrap();
    wizard.set_name("Two Rooms");
    wizard.save().unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(saved, text.replace("Lobby\"\n\n", "Two Rooms\"\n\n"));

    // Made for no computer, the game is still made for Android.
    wizard.set_standalone_platforms(false, false);
    assert!(wizard.project().outputs.standalone);
    assert_eq!(wizard.standalone_platforms(), (false, false));
    assert_eq!(wizard.problem(Step::Outputs), None);
    wizard.save().unwrap();
    assert_eq!(
        project::read(&path).unwrap().outputs.for_android(),
        (true, false)
    );
}

#[test]
fn a_field_the_wizard_does_not_know_is_kept_when_it_saves() {
    let folder = common::folder("edit");
    common::small_place(&folder, "Lobby.rbxlx");
    let arena = common::small_place(&folder, "Arena.rbxlx");
    let path = folder.join(project::FILE_NAME);
    let by_hand = r#"# Made by hand.
[game]
name = "Lobby Game"   # what the files are called
flavour = "sweet"     # not a field the wizard knows

[[places]]
id = 1
file = "Lobby.rbxlx"
mood = "calm"

[outputs]
server = true
sign = "signtool sign"

[avatar]
scale = 1
"#;
    std::fs::write(&path, by_hand).unwrap();

    let mut wizard = Wizard::new();
    wizard.open(&path).unwrap();
    assert_eq!(wizard.step(), Step::Places);
    let Some(Notice::Done(opened)) = &wizard.notice else {
        panic!("no notice");
    };
    assert!(opened.contains("game.flavour"), "{opened}");
    wizard.set_name("Two Rooms");
    wizard.add_place(&arena).unwrap();
    wizard.set_start(1);
    wizard.save().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    for kept in [
        "# Made by hand.",
        "name = \"Two Rooms\"   # what the files are called",
        "flavour = \"sweet\"     # not a field the wizard knows",
        "mood = \"calm\"",
        "sign = \"signtool sign\"",
        "[avatar]\nscale = 1",
        "server = true",
    ] {
        assert!(text.contains(kept), "`{kept}` is not kept in:\n{text}");
    }
    let back = project::read(&path).unwrap();
    assert_eq!(back.name, "Two Rooms");
    assert_eq!(back.places.len(), 2);
    assert!(back.places[1].start && !back.places[0].start);
    assert_eq!(back.places[1].file, std::path::PathBuf::from("Arena.rbxlx"));
    assert!(back.outputs.server);

    // Opened again, changed again and saved: still kept.
    let mut again = Wizard::new();
    again.open(&path).unwrap();
    again.set_start(0);
    again.save().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("flavour = \"sweet\"") && text.contains("mood = \"calm\""));
    assert!(project::read(&path).unwrap().places[0].start);
}

#[test]
fn a_bad_project_file_is_refused_with_the_packagers_message() {
    let folder = common::folder("bad");
    let path = folder.join(project::FILE_NAME);
    std::fs::write(&path, "[game]\nname = \"\"\n").unwrap();
    let expected = project::read(&path).unwrap_err().to_string();
    let mut wizard = Wizard::new();
    // The folder's path may be spelt with either slash, as the build folder was named.
    let slashes = |text: String| text.replace('\\', "/");
    assert_eq!(slashes(wizard.open(&path).unwrap_err()), slashes(expected));
    assert_eq!(wizard.step(), Step::Start);
}
