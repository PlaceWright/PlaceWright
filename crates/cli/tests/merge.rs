//! `merge-file`, by itself and as git runs it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_placewright-cli");

const COMMON: &str = r#"{
  "className": "Model",
  "children": [
    {
      "name": "Deck",
      "className": "Part",
      "properties": {
        "CFrame": [0, 5, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1],
        "Size": [4, 1, 20]
      }
    }
  ]
}
"#;

fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn with(text: &str, old: &str, new: &str) -> String {
    assert!(text.contains(old));
    text.replacen(old, new, 1)
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn three_files_are_joined_over_ours() {
    let folder = folder("merge-file");
    let merge = |ours: &str, theirs: &str, path: Option<&str>| {
        // Names with no ending, as git gives them, where the path is told.
        let ending = if path.is_some() { "" } else { ".model.json" };
        let files = ["common", "ours", "theirs"].map(|name| folder.join(format!("{name}{ending}")));
        for (file, text) in files.iter().zip([COMMON, ours, theirs]) {
            fs::write(file, text).unwrap();
        }
        let mut command = Command::new(PROGRAM);
        command.arg("merge-file");
        command.args(path.iter().flat_map(|path| ["--path", path]));
        let output = command.args(&files).output().unwrap();
        (output, fs::read_to_string(&files[1]).unwrap())
    };
    let longer = with(COMMON, "[4, 1, 20]", "[4, 1, 30]");
    let named = with(
        COMMON,
        "\"Size\"",
        "\"Material\": \"Wood\",\n        \"Size\"",
    );
    for path in [None, Some("world/My Bridge.model.json")] {
        let (output, ours) = merge(&longer, &named, path);
        assert!(output.status.success(), "{}", said(&output));
        assert_eq!(ours, with(&named, "[4, 1, 20]", "[4, 1, 30]"));
    }
    let higher = with(COMMON, "[0, 5, 0,", "[0, 9, 0,");
    let lower = with(COMMON, "[0, 5, 0,", "[0, 2, 0,");
    let (output, ours) = merge(&higher, &lower, Some("world/Bridge.model.json"));
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(ours, higher);
    let said_ = said(&output);
    assert!(
        said_.contains(
            "Bridge.Deck (Part): CFrame is at 0, 9, 0 in ours and at 0, 2, 0 in theirs, and was \
             at 0, 5, 0"
        ),
        "{said_}"
    );
    let see_through = |by: &str| {
        let more = format!("\"Transparency\": {by},\n        \"Size\"");
        with(COMMON, "\"Size\"", &more)
    };
    let (output, _) = merge(&see_through("0.5"), &see_through("0.25"), None);
    let said_ = said(&output);
    assert!(
        said_.contains("Transparency is 0.5 in ours and 0.25 in theirs, and was at its default"),
        "{said_}"
    );
    let output = Command::new(PROGRAM)
        .args(["merge-file", "one", "two"])
        .output();
    assert_eq!(output.unwrap().status.code(), Some(2));
}

/// Runs git in a folder, with nothing of this machine's own settings.
fn git(folder: &Path, args: &[&str]) -> Output {
    let mut command = Command::new("git");
    command.current_dir(folder).args(args);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", folder.join("no-settings"))
        .env("GIT_CEILING_DIRECTORIES", folder.parent().unwrap())
        .output()
        .unwrap()
}

#[test]
fn git_joins_world_files_by_it() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git is not installed, so this is not tested");
        return;
    }
    let folder = folder("merge-file-git");
    let git = |args: &[&str]| {
        let output = git(&folder, args);
        assert!(output.status.success(), "{args:?}: {}", said(&output));
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    git(&["init", "--initial-branch=main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "core.autocrlf", "false"]);
    git(&["config", "merge.placewright.name", "PlaceWright"]);
    let program = PROGRAM.replace('\\', "/");
    let driver = format!("\"{program}\" merge-file --path %P %O %A %B");
    git(&["config", "merge.placewright.driver", &driver]);
    let attributes = "*.model.json merge=placewright\n*.rbxm merge=placewright\n";
    fs::write(folder.join(".gitattributes"), attributes).unwrap();
    // A name that a shell would take for several.
    let file = folder.join("world").join("My Bridge's.model.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let commit = |text: &str| {
        fs::write(&file, text).unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-m", "A change"]);
    };
    commit(COMMON);
    git(&["branch", "builder"]);
    // Changes in lines beside each other, which git alone takes for a clash.
    let longer = with(COMMON, "[4, 1, 20]", "[4, 1, 30]");
    let higher = with(COMMON, "[0, 5, 0,", "[0, 9, 0,");
    commit(&longer);
    git(&["switch", "builder"]);
    commit(&higher);
    git(&["switch", "main"]);
    git(&["merge", "builder", "-m", "Join them"]);
    let joined = with(&higher, "[4, 1, 20]", "[4, 1, 30]");
    assert_eq!(fs::read_to_string(&file).unwrap(), joined);
    assert_eq!(git(&["status", "--porcelain"]), "");

    // Two that move one part are left to be settled.
    git(&["switch", "builder"]);
    git(&["merge", "--ff-only", "main"]);
    commit(&with(&joined, "[0, 9, 0,", "[0, 1, 0,"));
    git(&["switch", "main"]);
    let ours = with(&joined, "[0, 9, 0,", "[7, 9, 0,");
    commit(&ours);
    let output = self::git(&folder, &["merge", "builder", "-m", "Join them"]);
    assert!(!output.status.success());
    let all = said(&output) + &String::from_utf8_lossy(&output.stdout);
    assert!(all.contains("Deck (Part): CFrame is at 7, 9, 0"), "{all}");
    assert_eq!(fs::read_to_string(&file).unwrap(), ours);
    let status = git(&["status", "--porcelain"]);
    assert!(status.starts_with("UU "), "{status}");
    // Git still holds all three for who settles it.
    let theirs = git(&["show", ":3:world/My Bridge's.model.json"]);
    assert!(theirs.contains("[0, 1, 0,"));
}
