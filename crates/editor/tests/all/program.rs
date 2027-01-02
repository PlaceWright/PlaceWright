//! The program itself, its window hidden.

use std::path::Path;
use std::process::Command;

use placewright_testkit::places;
use placewright_testkit::process::SOFTWARE_VARIABLE;

use crate::support::{folder, graphics};

/// Runs the editor until its window's picture is written, and returns what it printed.
fn run(place: Option<&Path>, picture: &Path) -> std::process::Output {
    let mut editor = Command::new(env!("CARGO_BIN_EXE_placewright-editor"));
    editor
        .args(["--hidden", "--picture"])
        .arg(picture)
        .args(place);
    if std::env::var_os(SOFTWARE_VARIABLE).is_some() {
        editor.args(["--gpu", "software"]);
    }
    editor.output().unwrap()
}

#[test]
fn it_opens_with_a_place_and_with_none() {
    if graphics().is_none() {
        return;
    }
    let folder = folder("program");
    // One in which something moves for ever.
    let place = places::path(places::TERRAIN);
    let pictures =
        [(Some(place.as_path()), "place.png"), (None, "none.png")].map(|(place, name)| {
            let file = folder.join(name);
            let ran = run(place, &file);
            let said = String::from_utf8_lossy(&ran.stderr).into_owned();
            assert!(ran.status.success(), "{said}");
            assert_eq!(said, "");
            let picture =
                placewright_pack::image::decode_png(&std::fs::read(&file).unwrap()).unwrap();
            assert!(picture.width >= 640 && picture.height >= 420);
            picture.rgba
        });
    assert_ne!(pictures[0], pictures[1]);
}

#[test]
fn what_it_does_not_know_it_says() {
    let mut editor = Command::new(env!("CARGO_BIN_EXE_placewright-editor"));
    let ran = editor.args(["--hidden", "--loud"]).output().unwrap();
    assert!(!ran.status.success());
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(said.contains("there is no option `--loud`"), "{said}");
}
