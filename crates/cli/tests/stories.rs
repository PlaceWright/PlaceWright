//! `placewright-cli stories`, as a person or a build server starts it.

use std::path::PathBuf;
use std::process::{Command, Output};

use placewright_testkit::places;
use placewright_testkit::process;

/// A copy of the game with stories, for a test of this name.
fn game(name: &str) -> PathBuf {
    let folder = process::folder(env!("CARGO_TARGET_TMPDIR"), "stories", name);
    places::copy_of_project("stories", &folder);
    folder
}

fn stories() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_placewright-cli"));
    command.arg("stories");
    command
}

fn said(output: &Output) -> (String, String) {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace("\r\n", "\n");
    (text(&output.stdout), text(&output.stderr))
}

#[test]
fn it_names_the_stories() {
    let output = stories().arg(game("list")).arg("--list").output().unwrap();
    let (out, err) = said(&output);
    assert!(output.status.success(), "{err}");
    let shop = "The shop\n  ReplicatedStorage.Interface.Shop.window.story\n";
    assert!(out.contains(shop), "{out}");
    let other = "In no storybook\n  ReplicatedStorage.Interface.Kinds.function.story\n";
    assert!(out.contains(other), "{out}");
    assert!(err.contains("warning: Broken: it gives no table"), "{err}");
}

#[test]
fn it_says_what_it_was_not_given_right() {
    let folder = game("arguments");
    for (arguments, code, why) in [
        (vec!["--size", "large"], 2, "--size needs a size in pixels"),
        (
            vec!["--set", "Title"],
            2,
            "--set needs a control and its value",
        ),
        (
            vec!["default.project.json", "--place", "1"],
            2,
            "--place is for a placewright.toml",
        ),
        (vec!["--loud"], 2, "unknown option `--loud`"),
        (
            vec!["nowhere/game.rbxlx"],
            1,
            "there is no `nowhere/game.rbxlx`",
        ),
        (vec!["--list", "one", "two"], 2, "unexpected argument `two`"),
    ] {
        let output = stories().args(&arguments).current_dir(&folder).output();
        let output = output.unwrap();
        let (_, err) = said(&output);
        assert_eq!(output.status.code(), Some(code), "{arguments:?}: {err}");
        assert!(err.contains(why), "{arguments:?}: {err}");
    }
}

/// With a picture of what is right, and a failure for what is not.
#[test]
fn it_writes_pictures() {
    let folder = game("pictures");
    let mut command = stories();
    command.current_dir(&folder);
    command.args(["Shop.window", "--set", "Title=Market", "--size", "400x300"]);
    command.args(["--screenshot", "out"]);
    let Some(output) = process::drawn(&mut command, std::env::var_os) else {
        return;
    };
    let (out, err) = said(&output);
    assert!(output.status.success(), "{err}");
    let picture = process::picture(&folder.join(out.trim_end()));
    assert_eq!([picture.width, picture.height], [400, 300]);

    let mut command = stories();
    command.current_dir(&folder);
    command.args(["mounts", "--screenshot", "out"]);
    let output = process::drawn(&mut command, std::env::var_os).unwrap();
    let (out, err) = said(&output);
    assert_eq!((output.status.code(), out.as_str()), (Some(1), ""));
    assert!(err.contains("it cannot be shown"), "{err}");

    let mut command = stories();
    command.current_dir(&folder);
    command.args([
        "Shop.window",
        "--set",
        "Titel=Market",
        "--screenshot",
        "out",
    ]);
    let output = process::drawn(&mut command, std::env::var_os).unwrap();
    let (_, err) = said(&output);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        err.contains("there is no control Titel, but: Title,"),
        "{err}"
    );
}

/// The window itself, which nobody sees.
#[test]
fn it_opens_a_window() {
    let folder = game("window");
    let file = folder.join("window.png");
    let mut command = stories();
    command.arg(&folder).args(["Shop.window", "--hidden"]);
    command.arg("--picture").arg(&file);
    let Some(output) = process::drawn(&mut command, std::env::var_os) else {
        return;
    };
    let (_, err) = said(&output);
    assert!(output.status.success(), "{err}");
    let picture = process::picture(&file);
    assert!(picture.width >= 640 && picture.height >= 420);
    // The story is blue, and nothing of the window is.
    let blue = picture.rgba.chunks(4).filter(|it| it[..3] == [0, 0, 255]);
    assert!(blue.count() > 1000);
}
