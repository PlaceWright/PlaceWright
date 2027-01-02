//! The server executable started with no arguments, as a double-click starts it: in
//! a folder with `server.toml` it does what the file's `command` says; without one it
//! prints its usage. Standard input is piped here, so a failed start never waits.

mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use placewright_testkit::process::place_program;
use support::Process;

/// A folder under the target folder holding a copy of the server executable, as the
/// packager's server output does, and the place, with `config` as its server.toml.
fn packaged(name: &str, config: Option<&str>) -> PathBuf {
    let dir = support::folder("start", name);
    place_program(env!("CARGO_BIN_EXE_placewright-server"), program(&dir));
    support::place(&dir);
    if let Some(config) = config {
        std::fs::write(dir.join("server.toml"), config).unwrap();
    }
    dir
}

fn program(dir: &Path) -> PathBuf {
    dir.join(if cfg!(windows) {
        "placewright-server.exe"
    } else {
        "placewright-server"
    })
}

/// The start's first line, up to the commit. The log leaves out the program's name.
const VERSION: &str = concat!("PlaceWright ", env!("CARGO_PKG_VERSION"), ", ");

#[test]
fn started_with_no_arguments_beside_its_config_it_serves_and_says_how() {
    for (name, command) in [("run", ""), ("coordinator", "command = \"coordinator\"\n")] {
        let dir = packaged(
            name,
            Some(&format!(
                "{command}pack = \"place.rbxlx\"\ngame-key = \"game-key\"\nsave = \"save\"\n\
                 listen = \"127.0.0.1:0\"\n"
            )),
        );
        let mut process = Process::start(Command::new(program(&dir)).current_dir(&dir));
        let line = process.read_line();
        assert!(
            line.starts_with("coordinator https://127.0.0.1:"),
            "{name}: {line:?}\n{}",
            process.said()
        );
        process.wait_for("Close this window or press Ctrl+C to stop");
        let banner = process.said();
        assert!(
            banner.contains("Players join    https://127.0.0.1:"),
            "{banner}"
        );
        assert!(
            banner.contains("Only this machine can reach it"),
            "{banner}"
        );
        assert!(banner.contains("listen = \"0.0.0.0:"), "{banner}");
        // The panel's own port may be another program's on the machine that tests.
        assert!(banner.contains("  Admin panel     "), "{banner}");
        assert!(!banner.contains("players log in by"), "{banner}");
        assert!(banner.contains(VERSION), "{banner}");
        // A pipe is given no colours.
        assert!(!banner.contains('\x1b'), "{banner:?}");
        // Its settings came from the file: the save folder beside it.
        assert!(dir.join("save").is_dir(), "{name}: {banner}");
        process.stop();
    }
}

#[test]
fn a_banner_told_to_be_in_colour_is_and_its_log_is_plain() {
    let dir = packaged(
        "colour",
        Some(
            "pack = \"place.rbxlx\"\ngame-key = \"game-key\"\nsave = \"save\"\n\
             listen = \"127.0.0.1:0\"\n",
        ),
    );
    let mut process = Process::start(
        Command::new(program(&dir))
            .current_dir(&dir)
            .env("CLICOLOR_FORCE", "1"),
    );
    process.wait_for("Close this window or press Ctrl+C to stop");
    let banner = process.said();
    assert!(
        banner.contains("\x1b[1;36mhttps://127.0.0.1:"),
        "{banner:?}"
    );
    // Asked, so that all it wrote is in its log.
    assert!(process.ask_to_stop().success());
    let mut kept = String::new();
    for file in std::fs::read_dir(dir.join("save").join("log")).unwrap() {
        kept += &std::fs::read_to_string(file.unwrap().path()).unwrap();
    }
    assert!(
        kept.contains("Players join    https://127.0.0.1:"),
        "{kept}"
    );
    assert!(kept.contains(VERSION), "{kept}");
    assert!(!kept.contains('\x1b'), "{kept:?}");
}

#[test]
fn started_with_no_arguments_and_no_config_it_prints_its_usage() {
    let dir = packaged("bare", None);
    let output = Command::new(program(&dir))
        .current_dir(&dir)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let err = String::from_utf8(output.stderr).unwrap();
    assert!(err.contains("no command given"), "{err}");
    assert!(err.contains("usage: placewright-server"), "{err}");
}

#[test]
fn a_start_that_fails_says_why_and_does_not_wait_on_piped_input() {
    for (name, config, why) in [
        (
            "agent",
            "command = \"agent\"\npack = \"place.rbxlx\"\ncoordinator = \"https://127.0.0.1:1\"\n\
             save = \"save\"\n",
            "an https:// coordinator needs the game key",
        ),
        (
            "nonsense",
            "command = \"serve\"\npack = \"place.rbxlx\"\n",
            "`command` must be \"run\", \"coordinator\" or \"agent\"",
        ),
    ] {
        let dir = packaged(name, Some(config));
        let output = Command::new(program(&dir))
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{name}");
        let err = String::from_utf8(output.stderr).unwrap();
        assert!(err.contains(why), "{name}: {err}");
        assert!(err.contains("The server did not start"), "{name}: {err}");
        assert!(!err.contains("Press Enter"), "{name}: {err}");
    }
}
