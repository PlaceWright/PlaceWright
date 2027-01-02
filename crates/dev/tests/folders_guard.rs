//! Reading project folders is for the programs that take a place, and no crate of the
//! engine: nothing in a running game knows a place was a folder.

use std::fs;
use std::path::Path;

const CRATE: &str = "placewright-project";

/// The programs, and what the command and the wizard do their work with.
const MAY: [&str; 8] = [
    "cli", "editor", "inspect", "packager", "player", "server", "stories", "wizard",
];

#[test]
fn only_what_takes_a_place_reads_project_folders() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut users = Vec::new();
    for entry in fs::read_dir(crates).unwrap() {
        let entry = entry.unwrap();
        let Ok(manifest) = fs::read_to_string(entry.path().join("Cargo.toml")) else {
            continue;
        };
        let mut table = "";
        for line in manifest.lines().map(str::trim) {
            if line.starts_with('[') {
                table = line;
            }
            let is_used = line.starts_with(CRATE) || table.contains(CRATE);
            if is_used && table.contains("dependencies") && !table.contains("dev-dependencies") {
                users.push(entry.file_name().to_string_lossy().into_owned());
                break;
            }
        }
    }
    users.sort_unstable();
    assert_eq!(
        users, MAY,
        "a crate that depends on `{CRATE}`: give it an opened place instead"
    );
}
