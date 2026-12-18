//! Runs the built server executable's `place` command, with no client attached.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_placewright-server"))
        .args(args)
        .output()
        .expect("the server should start")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

/// A folder of its own for one test, under the target folder.
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("place")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn write(folder: &Path, name: &str, content: &str) -> String {
    let path = folder.join(name);
    std::fs::write(&path, content).unwrap();
    path.to_str().unwrap().to_owned()
}

/// A floor and nothing else.
const SMALL_PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="RBX0">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="RBX1">
      <Properties>
        <string name="Name">Floor</string>
        <bool name="Anchored">true</bool>
        <CoordinateFrame name="CFrame">
          <X>0</X><Y>-0.5</Y><Z>0</Z>
          <R00>1</R00><R01>0</R01><R02>0</R02>
          <R10>0</R10><R11>1</R11><R12>0</R12>
          <R20>0</R20><R21>0</R21><R22>1</R22>
        </CoordinateFrame>
        <Vector3 name="size"><X>64</X><Y>1</Y><Z>64</Z></Vector3>
      </Properties>
    </Item>
  </Item>
  <Item class="Players" referent="RBX2">
    <Properties><string name="Name">Players</string></Properties>
  </Item>
</roblox>
"#;

/// Drops a part from 50 studs and says where it is half a second later, and how many
/// steps the server ran by then.
const DROP: &str = r#"
local part = Instance.new("Part")
part.Name = "Dropped"
part.Position = Vector3.new(0, 50, 0)
part.Parent = workspace
local steps = 0
game:GetService("RunService").Stepped:Connect(function()
    steps += 1
end)
task.delay(0.5, function()
    print(string.format("fell %s, stepped %s", tostring(part.Position.Y < 49), tostring(steps >= 25)))
end)
"#;

/// The place is loaded and its simulation stepped, with nobody connected.
fn steps_with_no_client(place: &str, save: &Path, script: &str) {
    let output = run(&[
        "place",
        place,
        "--save",
        save.to_str().unwrap(),
        "--server-script",
        script,
        "--steps",
        "60",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stdout(&output), "fell true, stepped true\n");
    let err = stderr(&output);
    assert!(err.contains("serving `"), "{err}");
    assert!(err.contains("at `local:0`"), "{err}");
    let steps: u64 = err
        .split("stopped after ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no step count in {err}"));
    assert!((60..=62).contains(&steps), "{err}");
    // The game's data is kept in the folder given.
    assert!(save.join("data.sqlite").is_file());
}

#[test]
fn a_small_place_steps_with_no_client() {
    let dir = folder("small");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let script = write(&dir, "drop.luau", DROP);
    steps_with_no_client(&place, &dir.join("save"), &script);
}

/// The saved Baseplate, which is kept out of git: skipped with a note where absent.
#[test]
fn the_baseplate_steps_with_no_client() {
    let dir = folder("baseplate");
    let script = write(&dir, "drop.luau", DROP);
    let places = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../places/01-baseplate");
    for name in ["Baseplate.rbxl", "Baseplate.rbxlx"] {
        let place = places.join(name);
        if !place.exists() {
            println!("SKIPPED: no {}", place.display());
            continue;
        }
        steps_with_no_client(place.to_str().unwrap(), &dir.join(name), &script);
    }
}

#[test]
fn a_time_limit_stops_it() {
    let dir = folder("seconds");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let output = run(&[
        "place",
        &place,
        "--save",
        save.to_str().unwrap(),
        "--seconds",
        "0.3",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stderr(&output).contains("stopped after "));
}

#[test]
fn it_listens_where_it_is_told_and_refuses_a_network_address_for_now() {
    let dir = folder("listen");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let save = save.to_str().unwrap();
    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--listen",
        "local:mine",
        "--server-id",
        "7",
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stderr(&output).contains("at `local:mine`"));

    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--listen",
        "127.0.0.1:4000",
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("only `local:` addresses can be listened on"));
}

#[test]
fn a_ticket_key_is_read_as_hex() {
    let dir = folder("key");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let save = dir.join("save");
    let save = save.to_str().unwrap();
    // An Ed25519 public key: the base point's encoding.
    let key = "5866666666666666666666666666666666666666666666666666666666666666";
    let output = run(&[
        "place",
        &place,
        "--save",
        save,
        "--ticket-key",
        key,
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let output = run(&["place", &place, "--save", save, "--ticket-key", "abc"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("`--ticket-key` needs 64 hex digits"));
}

#[test]
fn a_script_error_fails_the_run() {
    let dir = folder("error");
    let place = write(&dir, "small.rbxlx", SMALL_PLACE);
    let script = write(&dir, "bad.luau", "error(\"broken\")");
    let save = dir.join("save");
    let output = run(&[
        "place",
        &place,
        "--save",
        save.to_str().unwrap(),
        "--server-script",
        &script,
        "--steps",
        "1",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("broken"));
    assert!(stderr(&output).contains("a script on the server wrote an error"));
}

#[test]
fn bad_arguments_are_usage_errors() {
    for (args, says) in [
        (&[][..], "no command given"),
        (&["serve"][..], "unknown command `serve`"),
        (&["place"][..], "`place` needs a place file"),
        (
            &["place", "x.rbxl", "--steps", "0"][..],
            "at least one step",
        ),
        (&["place", "x.rbxl", "--seconds", "-1"][..], "above 0"),
        (&["place", "x.rbxl", "--fly"][..], "unknown option `--fly`"),
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let err = stderr(&output);
        assert!(err.contains(says), "{args:?}: {err}");
        assert!(err.contains("usage: placewright-server"), "{args:?}");
    }
    let output = run(&["place", "missing.rbxl", "--save", "unused"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("cannot read `missing.rbxl`"));
}
