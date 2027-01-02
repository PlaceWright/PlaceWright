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
