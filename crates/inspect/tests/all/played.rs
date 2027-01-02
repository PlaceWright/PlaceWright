//! A game played from its source in a hidden window with the inspector open, worked by
//! recorded input. Skipped where no window or graphics adapter can be had.

use std::fs::File;
use std::path::Path;
use std::process::Command;

use placewright_testkit::process;

const PROJECT: &str = r#"{ "name": "Steps", "tree": { "$className": "DataModel",
    "ServerScriptService": { "Main": { "$path": "Main.server.luau" } },
    "StarterPlayer": { "StarterPlayerScripts": { "Main": { "$path": "Main.client.luau" } } },
    "Workspace": { "Floor": { "$className": "Part",
        "$properties": { "Anchored": true, "Size": [64, 1, 64] } } } } }"#;

const COUNTS: &str = "game:GetService('RunService').Stepped:Connect(function() print(SIDE) end)";

/// A game whose two sides each say when they run a step.
fn game(folder: &Path) {
    std::fs::write(folder.join("default.project.json"), PROJECT).unwrap();
    for side in ["server", "client"] {
        let script = COUNTS.replace("SIDE", &format!("'a step of the {side}'"));
        std::fs::write(folder.join(format!("Main.{side}.luau")), script).unwrap();
    }
}

/// Plays it. Gives what its scripts and its input print, in order.
fn play(folder: &Path, input: &str) -> Option<String> {
    std::fs::write(folder.join("input.txt"), input).unwrap();
    let mut player = Command::new(env!("CARGO_BIN_EXE_placewright-dev-player"));
    player
        .arg(folder)
        .args(["--hidden", "--quality", "1", "--size", "1280x720"])
        .args(["--inspect", "--input"])
        .arg(folder.join("input.txt"))
        .arg("--save")
        .arg(folder.join("save"));
    // Both in one file, to have them in order.
    let said = folder.join("said.txt");
    let file = File::create(&said).unwrap();
    player
        .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
        .stdout(file.try_clone().unwrap())
        .stderr(file);
    let status = player.status().unwrap();
    let said = std::fs::read_to_string(said).unwrap();
    if process::says_no_graphics(&said) {
        process::no_graphics(std::env::var_os(process::REQUIRE_VARIABLE), &said);
        return None;
    }
    assert!(status.success(), "{said}");
    Some(said)
}

/// The buttons of the panel at this size of window.
const PAUSE: &str = "click 1142 19";
const STEP: &str = "click 1195 19";

#[test]
fn a_game_is_paused_moved_on_a_step_at_a_time_and_resumed() {
    let folder = process::folder(env!("CARGO_TARGET_TMPDIR"), "inspect", "steps");
    game(&folder);
    let input = format!(
        "0.1 print shown\n0.5 {PAUSE}\n1.0 print paused\n1.5 {STEP}\n2.0 print stepped\n\
         2.1 {STEP}\n2.6 {PAUSE}\n3.2 print resumed\n3.3 close\n"
    );
    let Some(said) = play(&folder, &input) else {
        return;
    };
    let counts = |from: &str, to: &str| {
        let (_, rest) = said.split_once(from).unwrap();
        let (between, _) = rest.split_once(to).unwrap();
        ["server", "client"].map(|side| {
            let words = format!("a step of the {side}");
            between.lines().filter(|line| line.contains(&words)).count()
        })
    };
    let before = counts("shown", "paused");
    assert!(before.iter().all(|steps| *steps > 5), "{before:?}");
    // One step of each side, and it stands still again.
    assert_eq!(counts("paused", "stepped"), [1, 1]);
    let after = counts("stepped", "resumed");
    assert!(after.iter().all(|steps| *steps > 5), "{after:?}");
}
