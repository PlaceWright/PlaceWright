//! A game the packager built from the Baseplate and a project file plays in the
//! runtime as the Baseplate's own file does. The Baseplate is the fixture
//! in `fixtures/places/01-baseplate`, or the file `PLACEWRIGHT_BASEPLATE` names. The
//! game is the packager's single-player output, made with this build's player as its
//! runtime: the player renamed to the game's name with the pack beside it, and the
//! pack attached to the player with a certificate table after it, as signing leaves;
//! and on Linux the Linux program made beside the first, its pack attached.

use std::path::{Path, PathBuf};
use std::process::Command;

use placewright_packager::outputs;
use placewright_testkit::{places, process, travel};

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
    process::folder(env!("CARGO_TARGET_TMPDIR"), "packaged", name)
}

/// Plays for a while with the scripts above, and gives what the scripts printed.
fn play(dir: &Path, program: &Path, game: &[&str]) -> Vec<String> {
    allow(program);
    let server = dir.join("server.luau");
    let client = dir.join("client.luau");
    std::fs::write(&server, SERVER).unwrap();
    std::fs::write(&client, CLIENT).unwrap();
    let mut command = Command::new(program);
    command
        .args(game)
        .arg("--server-script")
        .arg(&server)
        .arg("--script")
        .arg(&client);
    let said = run(command, 150, &dir.join("save"));
    let mut lines: Vec<String> = said
        .lines()
        .filter(|line| line.starts_with("server") || line.starts_with("client"))
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines
}

/// Runs a game hidden for that many frames, and gives what it printed.
fn run(mut command: Command, frames: u32, save: &Path) -> String {
    let output = command
        .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
        // No picture is looked at, so little is drawn: on a machine that draws in
        // software a frame at full size and detail takes most of a second.
        .args(["--hidden", "--quality", "1", "--size", "320x180"])
        .args(["--frames", &frames.to_string(), "--save"])
        .arg(save)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{said}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    said
}

/// The folder of the packager's runtimes, with this build's player as the one for
/// each platform.
fn runtimes(dir: &Path) -> outputs::Runtimes {
    let folder = dir.join("runtimes");
    let windows = folder.join(outputs::WINDOWS);
    std::fs::create_dir_all(&windows).unwrap();
    let player = Path::new(env!("CARGO_BIN_EXE_placewright-player"));
    std::fs::copy(player, windows.join("placewright-player.exe")).unwrap();
    let linux = folder.join(outputs::LINUX);
    std::fs::create_dir_all(&linux).unwrap();
    std::fs::copy(player, linux.join("placewright-player")).unwrap();
    outputs::Runtimes { folder }
}

/// Lets a program the packager wrote be run: it marks no Windows program as one to
/// run, which Linux asks for.
fn allow(program: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = program;
}

#[test]
fn a_packaged_baseplate_plays_as_the_place_file_does() {
    let place = places::baseplate_file(std::env::var_os(places::BASEPLATE_VARIABLE));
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
    let player = Path::new(env!("CARGO_BIN_EXE_placewright-player"));
    let runtimes = runtimes(&dir);
    let out = dir.join("out");
    let written = outputs::write(&project, &built, &runtimes, &out).unwrap();
    assert!(written.skipped.is_empty(), "{:?}", written.skipped);
    let beside = out
        .join(outputs::STANDALONE_FOLDER)
        .join("Packed Baseplate.exe");
    assert!(beside.with_extension("pwpack").is_file());
    assert!(out.join("Packed Baseplate.zip").is_file());

    let raw = play(&folder("raw"), player, &[place.to_str().unwrap()]);
    let packed = play(&folder("packed"), &beside, &[]);
    assert_eq!(raw.len(), 2, "{raw:?}");
    assert_eq!(raw, packed);
    // The Linux program in the same folder, which finds the pack attached to it.
    if cfg!(target_os = "linux") {
        let linux = beside.with_file_name("Packed Baseplate-linux");
        assert_eq!(raw, play(&folder("packed-linux"), &linux, &[]));
    }

    // The pack attached, and then a certificate table after it, as signing leaves.
    let mut attached = project.clone();
    attached.outputs.attach = true;
    let out = dir.join("attached");
    outputs::write(&attached, &built, &runtimes, &out).unwrap();
    let exe = out
        .join(outputs::STANDALONE_FOLDER)
        .join("Packed Baseplate.exe");
    assert!(!exe.with_extension("pwpack").exists());
    if cfg!(windows) {
        add_certificate_table(&exe);
    }
    let attached = play(&folder("attached"), &exe, &[]);
    assert_eq!(raw, attached);
}

#[test]
fn a_packaged_game_of_two_places_teleports_its_player_between_them() {
    let dir = folder("two-places");
    let project = placewright_packager::read(&travel::write(&dir).unwrap()).unwrap();
    let built =
        placewright_packager::build(&project, placewright_roles::BUILD_ID, &mut |_| {}).unwrap();
    let out = dir.join("out");
    outputs::write(&project, &built, &runtimes(&dir), &out).unwrap();
    let exe = out.join(outputs::STANDALONE_FOLDER).join("Two Places.exe");
    allow(&exe);
    let said = run(Command::new(&exe), 900, &dir.join("save"));
    let checks: Vec<&str> = said
        .lines()
        .filter(|line| line.starts_with("check"))
        .collect();
    assert_eq!(checks, travel::CHECKS, "{said}");
}

/// Says what a player sees of the engine's own interface, once a script has asked for all.
const INTERFACE: &str = r#"
local StarterGui = game:GetService("StarterGui")
local gui = game:GetService("Players").LocalPlayer:WaitForChild("PlayerGui")
task.wait(0.5)
StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.All, true)
StarterGui:SetCore("ChatActive", true)
task.wait(0.5)
print("client bar", game:GetService("GuiService").TopbarInset.Min.X,
    "list", gui:FindFirstChild("DefaultPlayerListButton") ~= nil,
    "chat", StarterGui:GetCore("ChatActive"))
"#;

/// Says whether a server has the script that lists the players.
const LISTS: &str = r#"
local scripts = game:GetService("StarterPlayer").StarterPlayerScripts
print("server list", scripts:FindFirstChild("DefaultPlayerList") ~= nil)
"#;

#[test]
fn a_packaged_game_has_no_chat_and_no_player_list_if_its_project_says_so() {
    let dir = folder("left-out");
    std::fs::write(dir.join("interface.luau"), INTERFACE).unwrap();
    std::fs::write(dir.join("lists.luau"), LISTS).unwrap();
    let place = places::baseplate_file(std::env::var_os(places::BASEPLATE_VARIABLE));
    let file = place.to_string_lossy().replace('\\', "/");
    let written = dir.join("placewright.toml");
    std::fs::write(
        &written,
        format!("[game]\nname = \"Bare\"\n\n[[places]]\nid = 4\nfile = \"{file}\"\n"),
    )
    .unwrap();
    let mut project = placewright_packager::read(&written).unwrap();
    // The button of the core menu takes 64 pixels of the bar, and the chat's 52 more.
    for (has, told) in [
        (
            true,
            ["client bar 116 list true chat true", "server list true"],
        ),
        (
            false,
            ["client bar 64 list false chat false", "server list false"],
        ),
    ] {
        project.options.chat = has;
        project.options.player_list = has;
        let built = placewright_packager::build(&project, placewright_roles::BUILD_ID, &mut |_| {})
            .unwrap();
        let out = dir.join(format!("out-{has}"));
        outputs::write(&project, &built, &runtimes(&dir), &out).unwrap();
        let exe = out.join(outputs::STANDALONE_FOLDER).join("Bare.exe");
        allow(&exe);
        let mut command = Command::new(&exe);
        command
            .arg("--server-script")
            .arg(dir.join("lists.luau"))
            .arg("--script")
            .arg(dir.join("interface.luau"));
        let said = run(command, 150, &dir.join(format!("save-{has}")));
        let mut lines: Vec<&str> = said
            .lines()
            .filter(|line| line.starts_with("client bar") || line.starts_with("server list"))
            .collect();
        lines.sort_unstable();
        assert_eq!(lines, told, "{said}");
    }
}

/// Appends a made-up certificate table to a Windows exe and points its headers'
/// security directory at it, as signing does: on an 8-byte boundary after
/// everything in the file.
fn add_certificate_table(exe: &Path) {
    let mut bytes = std::fs::read(exe).unwrap();
    let pe = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
    assert_eq!(&bytes[pe..pe + 4], b"PE\0\0");
    let optional = pe + 24;
    let magic = u16::from_le_bytes(bytes[optional..optional + 2].try_into().unwrap());
    // The data directories start at 96 bytes into a PE32 optional header, 112 into
    // a PE32+ one; the security directory is the fifth, 8 bytes each.
    let directories = optional + if magic == 0x20b { 112 } else { 96 };
    let security = directories + 4 * 8;
    while !bytes.len().is_multiple_of(8) {
        bytes.push(0);
    }
    let offset = bytes.len() as u32;
    let mut table = vec![0u8; 1024];
    table[..4].copy_from_slice(&1024u32.to_le_bytes());
    table[4..6].copy_from_slice(&0x0200u16.to_le_bytes());
    table[6..8].copy_from_slice(&0x0002u16.to_le_bytes());
    bytes.extend_from_slice(&table);
    bytes[security..security + 4].copy_from_slice(&offset.to_le_bytes());
    bytes[security + 4..security + 8].copy_from_slice(&1024u32.to_le_bytes());
    std::fs::write(exe, bytes).unwrap();
}
