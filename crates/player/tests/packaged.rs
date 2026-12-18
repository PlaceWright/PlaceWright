//! A game the packager built from the Baseplate and a project file plays in the
//! runtime as the Baseplate's own file does. Skipped where the Baseplate is absent,
//! as it is kept out of git: `PLACEWRIGHT_BASEPLATE` names it, or `places/`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Says what the game server holds once its scripts have started.
const SERVER: &str = r#"
local count = 0
for _ in game:GetDescendants() do count += 1 end
local sky = game:GetService("Lighting"):FindFirstChildOfClass("Sky")
print("server", count, workspace.Baseplate.Size, workspace.Gravity, sky.SkyboxUpContent)
"#;

/// Says what the client was told and where its character stands.
const CLIENT: &str = r#"
local player = game:GetService("Players").LocalPlayer
local character = player.Character or player.CharacterAdded:Wait()
local root = character:WaitForChild("HumanoidRootPart")
task.wait(1)
print("client", workspace.Baseplate.Size, workspace.SpawnLocation.Position,
    math.floor(root.Position.Y + 0.5), game:GetService("Lighting").TimeOfDay)
"#;

fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("packaged")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// Plays for a while with the scripts above, and gives what the scripts printed.
fn play(dir: &Path, game: &[&str]) -> Vec<String> {
    let server = dir.join("server.luau");
    let client = dir.join("client.luau");
    std::fs::write(&server, SERVER).unwrap();
    std::fs::write(&client, CLIENT).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_placewright-player"))
        .args(game)
        .args(["--hidden", "--frames", "150", "--save"])
        .arg(dir.join("save"))
        .arg("--server-script")
        .arg(&server)
        .arg("--script")
        .arg(&client)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{said}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut lines: Vec<String> = said
        .lines()
        .filter(|line| line.starts_with("server") || line.starts_with("client"))
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines
}

#[test]
fn a_packaged_baseplate_plays_as_the_place_file_does() {
    let place = std::env::var_os("PLACEWRIGHT_BASEPLATE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../places/01-baseplate/Baseplate.rbxl")
        });
    if !place.is_file() {
        println!("SKIPPED: no Baseplate at {}", place.display());
        return;
    }
    let dir = folder("baseplate");
    let project = dir.join("placewright.toml");
    let file = place.to_string_lossy().replace('\\', "/");
    std::fs::write(
        &project,
        format!("[game]\nname = \"Packed Baseplate\"\n\n[[places]]\nid = 4\nfile = \"{file}\"\n"),
    )
    .unwrap();
    let project = placewright_packager::read(&project).unwrap();
    let built =
        placewright_packager::build(&project, placewright_roles::BUILD_ID, &mut |_| {}).unwrap();
    let written = placewright_packager::build::write(&project, &built, &dir.join("out")).unwrap();
    let pack = &written[0].0;
    assert_eq!(pack.file_name().unwrap(), "Packed Baseplate.pwpack");

    let raw = play(&folder("raw"), &[place.to_str().unwrap()]);
    let packed = play(&folder("packed"), &["--pack", pack.to_str().unwrap()]);
    assert_eq!(raw.len(), 2, "{raw:?}");
    assert_eq!(raw, packed);
}
