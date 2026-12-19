//! The server executable started with no arguments, as a double-click starts it: in
//! a folder with `server.toml` it does what the file's `command` says; without one it
//! prints its usage. Standard input is piped here, so a failed start never waits.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
  </Item>
</roblox>
"#;

/// A folder under the target folder holding a copy of the server executable, as the
/// packager's server output does, and the place, with `config` as its server.toml.
fn packaged(name: &str, config: Option<&str>) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("start")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_placewright-server"), program(&dir)).unwrap();
    std::fs::write(dir.join("place.rbxlx"), PLACE).unwrap();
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
        let mut child = Command::new(program(&dir))
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = Arc::new(Mutex::new(Vec::new()));
        {
            let said = Arc::clone(&said);
            let errors = child.stderr.take().unwrap();
            std::thread::spawn(move || {
                for line in BufReader::new(errors).lines().map_while(Result::ok) {
                    said.lock().unwrap().push(line);
                }
            });
        }
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let log = || said.lock().unwrap().join("\n");
        assert!(
            line.starts_with("coordinator https://127.0.0.1:"),
            "{name}: {line:?}\n{}",
            log()
        );
        let started = Instant::now();
        while !log().contains("Close this window or press Ctrl+C to stop") {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "{name}: no banner:\n{}",
                log()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let banner = log();
        assert!(
            banner.contains("Players on this machine join at"),
            "{banner}"
        );
        assert!(
            banner.contains("Only this machine can reach it"),
            "{banner}"
        );
        assert!(banner.contains("set listen to 0.0.0.0:"), "{banner}");
        // Its settings came from the file: the save folder beside it.
        assert!(dir.join("save").is_dir(), "{name}: {banner}");
        writeln!(child.stdin.take().unwrap(), "stop").unwrap();
        assert!(child.wait().unwrap().success(), "{name}: {}", log());
    }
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
