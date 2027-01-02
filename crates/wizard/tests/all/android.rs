//! The outputs for Android in the wizard: the boxes, the apps' ids, and the key that signs
//! the game, which is never lost, copied or changed without a word.

use std::path::Path;

use placewright_apk::PRIVATE_FILE;
use placewright_pack::image::Effort;
use placewright_packager::project::{check_android, FILE_NAME};
use placewright_wizard::{Notice, Step, Wizard};

use crate::common;

const ONE: &str = "com.studio.mygame";

/// A wizard whose single-player game is made for Android alone, saved in a folder.
fn phone_game(folder: &Path) -> Wizard {
    let mut wizard = Wizard::new();
    wizard.set_effort(Effort::Bare);
    wizard.start_new();
    let place = common::small_place(folder, "Game.rbxlx");
    wizard.add_place(&place).unwrap();
    wizard.set_standalone_platforms(false, false);
    wizard.set_android(true, false);
    wizard.set_app_ids(ONE, "");
    wizard
}

fn says(wizard: &Wizard) -> String {
    match &wizard.notice {
        Some(Notice::Done(text) | Notice::Refused(text)) => text.clone(),
        None => String::new(),
    }
}

#[test]
fn the_boxes_and_the_ids_are_the_files_and_the_packager_checks_them() {
    let folder = common::folder("android-outputs");
    let mut wizard = phone_game(&folder);
    let outputs = wizard.project().outputs;
    assert!(outputs.standalone && outputs.standalone_android);
    assert!(!outputs.standalone_windows && !outputs.standalone_linux);
    assert_eq!(wizard.problem(Step::Android), None);

    // Each box stands by itself.
    wizard.set_standalone_platforms(true, false);
    assert_eq!(wizard.android(), (true, false));
    wizard.set_android(false, true);
    assert_eq!(wizard.standalone_platforms(), (true, false));
    assert_eq!(wizard.client_platforms(), (false, false));
    wizard.set_client_platforms(false, true);
    assert_eq!(wizard.android(), (false, true));
    wizard.set_android(false, false);
    wizard.set_standalone_platforms(false, false);
    wizard.set_client_platforms(false, false);
    let outputs = wizard.project().outputs;
    assert!(!outputs.standalone && !outputs.client);

    // What will not do is said in the packager's words.
    wizard.set_android(true, true);
    wizard.set_coordinator("https://play.example.com:50000");
    for (alone, client, build) in [
        ("", "a.b", 1),
        (ONE, "", 1),
        ("mygame", "a.b", 1),
        (ONE, ONE, 1),
        (ONE, "a.b", 0),
        (ONE, "a.b", 2_100_000_001),
    ] {
        wizard.set_app_ids(alone, client);
        wizard.set_build_number(build);
        let project = wizard.project();
        let why = check_android(&project.android, &project.outputs).unwrap_err();
        let problem = wizard.problem(Step::Android).unwrap();
        assert_eq!(problem[1..], format!("{}.", why.message)[1..]);
        assert!(!wizard.can_reach(Step::Build));
        // One still to be given is no reason not to save the rest.
        assert_eq!(
            wizard.check().is_ok(),
            alone.is_empty() || client.is_empty()
        );
    }
    wizard.set_build_number(7);
    assert_eq!(wizard.problem(Step::Android), None);
    let file = folder.join(FILE_NAME);
    wizard.save_as(&file).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    for line in [
        "standalone-android = true",
        "client-android = true",
        "standalone-app-id = \"com.studio.mygame\"",
        "client-app-id = \"a.b\"",
        "build-number = 7",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
    assert!(!text.contains("key"), "{text}");

    // One the file says of an output it does not make is not taken up with that output.
    let text = text.replace("[outputs]\n", "[outputs]\nstandalone = false\n");
    assert!(text.contains("standalone = false"), "{text}");
    std::fs::write(&file, text).unwrap();
    wizard.open(&file).unwrap();
    wizard.set_standalone_platforms(true, false);
    assert_eq!(wizard.android(), (false, true));
}

/// Nothing a developer does with a project copies its key, or has the next build sign with
/// another.
#[test]
fn a_project_saved_elsewhere_signs_with_the_key_where_it_is() {
    let root = common::folder("android-save-as");
    let (first, second) = (root.join("first"), root.join("second"));
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let mut wizard = phone_game(&root);
    wizard.save_as(&first.join(FILE_NAME)).unwrap();
    assert!(!says(&wizard).contains("key"), "{}", says(&wizard));
    assert!(matches!(wizard.signing_key(), Ok(None)));

    // Before there is a key, both projects are to use the one that is made first.
    wizard.save_as(&second.join(FILE_NAME)).unwrap();
    assert!(
        says(&wizard).contains("is to be made in"),
        "{}",
        says(&wizard)
    );
    let folder = first.join("android-key");
    assert_eq!(wizard.signing_key_folder(), Some(folder.clone()));
    wizard.open(&first.join(FILE_NAME)).unwrap();

    // Opened with a key, the project comes to say which it is.
    let print = common::signing_key(&folder);
    wizard.open(&first.join(FILE_NAME)).unwrap();
    assert!(wizard.changed());
    let ours = wizard.project().android.key_sha256.clone();
    assert_eq!(ours.as_ref(), Some(&print));
    wizard.save().unwrap();

    wizard.save_as(&second.join(FILE_NAME)).unwrap();
    let said = says(&wizard);
    assert!(
        said.contains("was not copied") && said.contains("android-key"),
        "{said}"
    );
    assert!(!second.join("android-key").exists());
    assert_eq!(wizard.signing_key_folder(), Some(folder.clone()));
    assert_eq!(wizard.problem(Step::Android), None);
    let text = std::fs::read_to_string(second.join(FILE_NAME)).unwrap();
    assert!(text.contains(&print), "{text}");
    // The first is as it was, and back beside the key its path is short again.
    wizard.save_as(&first.join(FILE_NAME)).unwrap();
    assert_eq!(wizard.project().android.key, Path::new("android-key"));

    // A project file copied by hand, with its key left behind, is stopped and not given
    // another key.
    let alone = root.join("alone");
    std::fs::create_dir_all(&alone).unwrap();
    std::fs::copy(first.join(FILE_NAME), alone.join(FILE_NAME)).unwrap();
    let text = std::fs::read_to_string(alone.join(FILE_NAME)).unwrap();
    std::fs::write(
        alone.join(FILE_NAME),
        text.replace("../", &format!("{}/", root.display()).replace('\\', "/")),
    )
    .unwrap();
    wizard.open(&alone.join(FILE_NAME)).unwrap();
    let problem = wizard.problem(Step::Android).unwrap();
    assert!(problem.contains("is not in its folder"), "{problem}");
    assert!(wizard.start_build().is_err());
    assert!(!alone.join("android-key").exists());

    // Another key is refused, and the right one is taken where it is.
    let other = root.join("other");
    common::signing_key(&other);
    let why = wizard.set_signing_key_folder(&other).unwrap_err();
    assert!(why.contains("another key than this game"), "{why}");
    assert!(wizard.set_signing_key_folder(&second).is_err());
    assert_eq!(wizard.project().android.key, Path::new("android-key"));
    wizard.set_signing_key_folder(&folder).unwrap();
    assert_eq!(wizard.problem(Step::Android), None);
}

#[test]
fn a_folder_that_has_a_key_already_is_told_of() {
    let folder = common::folder("android-key-there");
    let print = common::signing_key(&folder.join("android-key"));
    let mut wizard = phone_game(&folder);
    wizard.save_as(&folder.join(FILE_NAME)).unwrap();
    assert!(says(&wizard).contains("already"), "{}", says(&wizard));
    assert!(!wizard.changed());
    let text = std::fs::read_to_string(folder.join(FILE_NAME)).unwrap();
    assert!(text.contains(&print), "{text}");

    // A damaged one stops the step, and no empty folder is taken in its place.
    let kept = folder.join("android-key").join(PRIVATE_FILE);
    std::fs::write(&kept, "damaged").unwrap();
    wizard.open(&folder.join(FILE_NAME)).unwrap();
    assert!(wizard
        .problem(Step::Android)
        .unwrap()
        .contains(PRIVATE_FILE));
    assert!(wizard.set_signing_key_folder(&folder).is_err());

    // Given up for good, the old one is left and the next has a folder of its own.
    wizard.start_new_signing_key();
    assert_eq!(std::fs::read(&kept).unwrap(), b"damaged");
    assert_eq!(wizard.project().android.key, Path::new("android-key-2"));
    assert_eq!(wizard.project().android.key_sha256, None);
    assert_eq!(wizard.problem(Step::Android), None);
}

/// The first build makes the key, and the project's file says which from then on.
#[test]
fn a_build_makes_the_key_once_and_the_project_says_which() {
    let folder = common::folder("android-first-build");
    let runtimes = common::runtimes(&folder, false);
    common::with_android(&runtimes);
    let mut wizard = phone_game(&folder);
    wizard.set_runtimes(&runtimes);
    let file = folder.join(FILE_NAME);
    wizard.save_as(&file).unwrap();
    wizard.start_build().unwrap();
    common::wait_for_build(&mut wizard);
    let report = wizard.build_report().unwrap().as_ref().unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.lines);
    assert!(folder
        .join("build/android/Game-single-player.apk")
        .is_file());
    assert!(folder
        .join("build/android/Game-single-player.aab")
        .is_file());
    let print = wizard.signing_key().clone().unwrap().unwrap().sha256;
    assert!(!wizard.changed());
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.contains(&format!("key-sha256 = \"{print}\"")),
        "{text}"
    );

    // Its folder lost, no build makes another.
    std::fs::rename(folder.join("android-key"), folder.join("mislaid")).unwrap();
    wizard.go(Step::Android);
    assert!(wizard.start_build().is_err());
    assert!(!folder.join("android-key").exists());
    wizard
        .set_signing_key_folder(&folder.join("mislaid"))
        .unwrap();
    wizard.save().unwrap();
    wizard.start_build().unwrap();
    common::wait_for_build(&mut wizard);
    assert!(wizard.build_report().unwrap().is_ok());
    assert_eq!(wizard.signing_key().clone().unwrap().unwrap().sha256, print);
}
