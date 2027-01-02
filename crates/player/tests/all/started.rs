//! A player started by another program, which closes it by the end of its input and has its
//! window come back where it was. Skipped where no window or graphics adapter can be had.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use placewright_testkit::places::{self, BASEPLATE};
use placewright_testkit::process;

#[test]
fn a_game_closes_when_its_input_ends_and_keeps_its_windows_place() {
    let dir = process::folder(env!("CARGO_TARGET_TMPDIR"), "started", "closes");
    let file = |name: &str| dir.join(name).display().to_string();
    // What the server does as it closes is still done, and read.
    let script = "game:BindToClose(function() print('closing') end) print('running')";
    std::fs::write(dir.join("server.luau"), script).unwrap();
    let mut player = Command::new(env!("CARGO_BIN_EXE_placewright-player"));
    let started = player
        .arg(places::path(BASEPLATE))
        .args(["--hidden", "--quality", "1", "--size", "400x300"])
        .args(["--until-input-ends", "--keep-window", &file("window")])
        .args(["--server-script", &file("server.luau")])
        .args(["--save", &file("save")])
        .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut player = started.unwrap();
    let mut said = BufReader::new(player.stdout.take().unwrap()).lines();
    let runs = said.by_ref().any(|line| line.unwrap() == "running");
    if !runs {
        let output = player.wait_with_output().unwrap();
        let words = String::from_utf8_lossy(&output.stderr);
        let required = std::env::var_os(process::REQUIRE_VARIABLE);
        return process::no_graphics(required, &words);
    }
    player.stdin.take().unwrap().write_all(b"close\n").unwrap();
    assert!(said.any(|line| line.unwrap() == "closing"));
    let output = player.wait_with_output().unwrap();
    let words = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{words}");
    let kept = std::fs::read_to_string(dir.join("window")).unwrap();
    assert!(kept.starts_with("400 300 open"), "{kept}");
}
