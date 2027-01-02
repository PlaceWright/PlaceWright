//! The inspector is for a game that is run from its source, and a built game must neither hold
//! nor answer it. So no crate depends on it: only the program in it has it.

use std::fs;
use std::path::Path;

#[test]
fn no_crate_depends_on_the_inspector() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut read = 0;
    for entry in fs::read_dir(crates).unwrap() {
        let folder = entry.unwrap().path();
        let Ok(manifest) = fs::read_to_string(folder.join("Cargo.toml")) else {
            continue;
        };
        read += 1;
        let uses = manifest.contains("placewright-inspect");
        assert_eq!(
            uses,
            folder.ends_with("inspect"),
            "{} names the inspector",
            folder.display()
        );
    }
    assert!(read > 10);
}

/// What the editor is told of a game that it plays is for that alone too. The editor has it,
/// and the program that has the inspector.
#[test]
fn no_other_crate_tells_the_editor_of_a_running_game() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut users: Vec<String> = fs::read_dir(crates)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|folder| {
            let manifest = fs::read_to_string(folder.join("Cargo.toml"));
            manifest.is_ok_and(|manifest| manifest.contains("placewright-running.workspace"))
        })
        .map(|folder| folder.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    users.sort();
    assert_eq!(users, ["editor", "inspect"]);
}
