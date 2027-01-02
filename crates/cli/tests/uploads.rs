//! What the command does with the ids a project's assets were given on Roblox. Nothing here
//! sends anything: sending is tested in the command's own module, against a stand-in.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MAIN: &str = "a.Image = \"asset://door.bmp\"\nb.Image = \"asset://\" .. name\n\
                    c.Image = 'asset://wall.tga'\n";

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_placewright-cli"))
        .args(args)
        .env(
            "PLACEWRIGHT_ROBLOX_API_KEY",
            "made-up-key-in-the-environment",
        )
        .output()
        .unwrap()
}

/// What it says on both streams, which is never the key.
fn said(output: &Output) -> String {
    let text = [&output.stdout[..], &output.stderr].concat();
    let text = String::from_utf8(text).unwrap();
    assert!(!text.contains("made-up-key"), "{text}");
    text
}

/// A game in a folder, with an image that was uploaded, and changed since, and one that
/// was not.
fn game(name: &str) -> PathBuf {
    let folder = placewright_testkit::process::folder(env!("CARGO_TARGET_TMPDIR"), "uploads", name);
    for inner in ["assets", "src"] {
        std::fs::create_dir(folder.join(inner)).unwrap();
    }
    let put = |name: &str, bytes: &[u8]| std::fs::write(folder.join(name), bytes).unwrap();
    put("assets/door.bmp", &placewright_testkit::files::bmp());
    put("assets/wall.tga", &placewright_testkit::files::tga());
    put("src/Main.server.luau", MAIN.as_bytes());
    put(
        "default.project.json",
        br#"{"name":"T","tree":{"$className":"DataModel","ServerScriptService":{"$path":"src"}}}"#,
    );
    put(
        "placewright.toml",
        b"[game]\nname = \"T\"\n[[places]]\nid = 1\nfile = \"default.project.json\"\n",
    );
    let sha256 = "ab".repeat(32);
    let lock = format!(
        "version = 1\n[[asset]]\nfile = \"door.bmp\"\nto = \"user 7\"\nkind = \"Image\"\n\
         sha256 = \"{sha256}\"\nid = 4321\n"
    );
    put("assets.lock.toml", lock.as_bytes());
    folder
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn an_exported_place_has_the_ids_and_the_source_keeps_the_paths() {
    let folder = game("export");
    let (toml, out) = (folder.join("placewright.toml"), folder.join("out.rbxlx"));
    let output = run(&["export", text(&toml), text(&out)]);
    let told = said(&output);
    assert!(output.status.success(), "{told}");
    let place = std::fs::read_to_string(&out).unwrap();
    assert!(place.contains("a.Image = \"rbxassetid://4321\""), "{place}");
    assert!(place.contains("b.Image = \"asset://\" .. name"), "{place}");
    for line in [
        "Main:2: asset://: a script puts it together as it runs",
        "Main:3: asset://wall.tga: it is not uploaded to user 7",
        "door.bmp has the id of what it held before",
    ] {
        assert!(told.contains(line), "{line}: {told}");
    }
    let source = std::fs::read_to_string(folder.join("src/Main.server.luau")).unwrap();
    assert_eq!(source, MAIN);
    // An owner nothing was uploaded to has no ids.
    let output = run(&["export", text(&toml), "--group", "42", text(&out)]);
    assert!(said(&output).contains("not uploaded to group 42"));
    let place = std::fs::read_to_string(&out).unwrap();
    assert!(place.contains("asset://door.bmp"), "{place}");
}

#[test]
fn the_ids_are_written_into_the_source_when_it_is_told_to() {
    let folder = game("write");
    let toml = folder.join("placewright.toml");
    let source = folder.join("src/Main.server.luau");
    let output = run(&["assets", "write-ids", text(&toml)]);
    assert!(said(&output).contains("would change 1 name in "));
    assert_eq!(std::fs::read_to_string(&source).unwrap(), MAIN);
    let output = run(&["assets", "write-ids", text(&toml), "--yes"]);
    assert!(output.status.success(), "{}", said(&output));
    let made = std::fs::read_to_string(&source).unwrap();
    assert_eq!(made, MAIN.replace("asset://door.bmp", "rbxassetid://4321"));
    // The file is still the game's: it is found by the id.
    let output = run(&["assets", text(&toml)]);
    let listed = said(&output);
    assert!(listed.contains("on Roblox, for user 7:"), "{listed}");
    assert!(listed.contains("door.bmp: changed since it was uploaded, rbxassetid://4321"));
    assert!(listed.contains("used nowhere: 0"), "{listed}");
}

#[test]
fn nothing_is_sent_until_it_is_told_to() {
    let folder = game("dry");
    let toml = folder.join("placewright.toml");
    let output = run(&["assets", "upload", text(&toml)]);
    let told = said(&output);
    assert!(output.status.success(), "{told}");
    assert!(told.contains("to upload to user 7: 2"), "{told}");
    assert!(told.contains("Nothing was sent"), "{told}");
    // The key given as an argument is an error that does not repeat it.
    let output = run(&[
        "assets",
        "upload",
        text(&toml),
        "--key",
        "made-up-key-as-an-argument",
    ]);
    assert_eq!(output.status.code(), Some(2));
    said(&output);
}
