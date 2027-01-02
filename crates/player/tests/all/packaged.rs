//! A game the packager built from the Baseplate and a project file plays in the
//! runtime as the Baseplate's own file does. The Baseplate is the fixture
//! in `fixtures/places/01-baseplate`, or the file `PLACEWRIGHT_BASEPLATE` names. The
//! game is the packager's single-player output, made with this build's player as its
//! runtime: the pack attached to the player, on Windows with a certificate table after
//! it, as signing leaves; and the player renamed to the game's name with the pack beside
//! it. The packager's own tests hold which files each output has.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use placewright_pack::image::Effort;
use placewright_packager::outputs;
use placewright_roles::BUILD_ID;
use placewright_testkit::process::{self, Process, PATIENCE};
use placewright_testkit::{places, travel};

/// Says what the game server holds once its scripts have started, and whether it has the
/// script that lists the players.
const SERVER: &str = r#"
local count = 0
for _ in game:GetDescendants() do count += 1 end
local sky = game:GetService("Lighting"):FindFirstChildOfClass("Sky")
print("server holds", count)
print("server place", workspace.Baseplate.Size, workspace.Gravity, sky.SkyboxUpContent)
local scripts = game:GetService("StarterPlayer").StarterPlayerScripts
print("server list", scripts:FindFirstChild("DefaultPlayerList") ~= nil)
"#;

/// Says what the client was told, where its character stands, and what the player sees of
/// the engine's own interface once a script has asked for all.
const CLIENT: &str = r#"
local StarterGui = game:GetService("StarterGui")
local player = game:GetService("Players").LocalPlayer
local character = player.Character or player.CharacterAdded:Wait()
local root = character:WaitForChild("HumanoidRootPart")
task.wait(0.5)
StarterGui:SetCoreGuiEnabled(Enum.CoreGuiType.All, true)
StarterGui:SetCore("ChatActive", true)
task.wait(0.5)
print("client place", workspace.Baseplate.Size, workspace.SpawnLocation.Position,
    math.floor(root.Position.Y + 0.5), game:GetService("Lighting").TimeOfDay)
print("client bar", game:GetService("GuiService").TopbarInset.Min.X,
    "list", game.CoreGui:FindFirstChild("DefaultPlayerListButton") ~= nil,
    "chat", StarterGui:GetCore("ChatActive"))
"#;

fn folder(name: &str) -> PathBuf {
    process::folder(env!("CARGO_TARGET_TMPDIR"), "packaged", name)
}

/// A game run hidden. No picture is looked at, so little is drawn: on a machine that
/// draws in software a frame at full size and detail takes most of a second.
fn hidden(program: &Path, save: &Path) -> Command {
    allow(program);
    let mut command = Command::new(program);
    command
        .args(process::gpu(std::env::var_os(process::SOFTWARE_VARIABLE)))
        .args(["--hidden", "--quality", "1", "--size", "320x180", "--save"])
        .arg(save);
    command
}

/// Plays for a while with the scripts above, and gives what they printed, sorted.
fn play(dir: &Path, program: &Path, game: &[&str]) -> Vec<String> {
    let server = dir.join("server.luau");
    let client = dir.join("client.luau");
    std::fs::write(&server, SERVER).unwrap();
    std::fs::write(&client, CLIENT).unwrap();
    let output = hidden(program, &dir.join("save"))
        .args(game)
        .arg("--server-script")
        .arg(&server)
        .arg("--script")
        .arg(&client)
        .args(["--frames", "100"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}\n{errors}");
    let mut lines: Vec<String> = said
        .lines()
        .filter(|line| line.starts_with("server") || line.starts_with("client"))
        .map(str::to_owned)
        .collect();
    lines.sort();
    lines
}

/// The folder of the packager's runtimes, with this build's player as the one for the
/// platform this is. The other's output is then not made.
fn runtimes(dir: &Path) -> outputs::Runtimes {
    let folder = dir.join("runtimes");
    let platform = folder.join(if cfg!(windows) {
        outputs::WINDOWS
    } else {
        outputs::LINUX
    });
    std::fs::create_dir_all(&platform).unwrap();
    let player = Path::new(env!("CARGO_BIN_EXE_placewright-player"));
    placewright_testkit::process::place_program(player, platform.join(player.file_name().unwrap()));
    outputs::Runtimes { folder }
}

/// Builds the project's game and writes it with its pack attached, for which no zip is
/// made. Gives the program and the packs.
fn attached(dir: &Path, project: &Path) -> (PathBuf, placewright_packager::Built) {
    let mut project = placewright_packager::read(project).unwrap();
    project.outputs.attach = true;
    let built =
        placewright_packager::build_with(&project, BUILD_ID, Effort::Quick, &mut |_| {}).unwrap();
    let out = dir.join("out");
    outputs::write(&project, &built, &runtimes(dir), &out).unwrap();
    let (platform, file) = if cfg!(windows) {
        (
            outputs::WINDOWS_FOLDER,
            format!("{}.exe", project.file_name()),
        )
    } else {
        (
            outputs::LINUX_FOLDER,
            outputs::packaged_name(outputs::LINUX, &project.file_name()),
        )
    };
    let program = out
        .join(outputs::STANDALONE_FOLDER)
        .join(platform)
        .join(file);
    assert!(!program.with_extension("pwpack").exists());
    (program, built)
}

/// Lets a program a test wrote be run, which Linux asks for.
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
    let player = Path::new(env!("CARGO_BIN_EXE_placewright-player"));
    // Each plays for seconds, most of them spent waiting, so they play at once.
    let raw = std::thread::spawn(move || play(&folder("raw"), player, &[place.to_str().unwrap()]));

    // The pack attached, and then a certificate table after it, as signing leaves.
    let (program, mut built) = attached(&dir, &project);
    if cfg!(windows) {
        add_certificate_table(&program);
    }
    let attached = std::thread::spawn(move || play(&folder("attached"), &program, &[]));

    // The pack beside the player, under its name, of a game whose project leaves the chat
    // and the list of players out.
    built.game.index.options.chat = false;
    built.game.index.options.player_list = false;
    let beside = folder("beside");
    let program = beside.join("Packed-Baseplate.exe");
    placewright_testkit::process::place_program(player, &program);
    std::fs::write(program.with_extension("pwpack"), built.game.bundle()).unwrap();
    let bare = play(&beside, &program, &[]);

    let raw = raw.join().unwrap();
    assert_eq!(raw.len(), 5, "{raw:?}");
    // The button of the core menu takes 64 pixels of the bar, the chat's 52 more and the
    // list of players' 48.
    assert!(raw.contains(&"client bar 164 list true chat true".to_owned()));
    assert!(raw.contains(&"server list true".to_owned()));

    assert_eq!(raw, attached.join().unwrap());
    let of = |lines: &[String], about: &str| -> Vec<String> {
        let lines = lines.iter().filter(|line| line.contains(about));
        lines.cloned().collect()
    };
    assert_eq!(of(&raw, " place "), of(&bare, " place "));
    assert_eq!(
        of(&bare, "client bar"),
        ["client bar 64 list false chat false"]
    );
    assert_eq!(of(&bare, "server list"), ["server list false"]);
}

#[test]
fn a_packaged_game_of_two_places_teleports_its_player_between_them() {
    let dir = folder("two-places");
    let (program, _) = attached(&dir, &travel::write(&dir).unwrap());
    let mut game = Process::start(&mut hidden(&program, &dir.join("save")));
    // It is stopped once every line has come, well before its frames are spent.
    let started = Instant::now();
    let mut checks = Vec::new();
    while checks.len() < travel::CHECKS.len() {
        let line = game.read_line();
        assert!(!line.is_empty(), "it ended: {checks:?} {}", game.said());
        assert!(started.elapsed() < PATIENCE, "{checks:?} {}", game.said());
        if line.starts_with("check") {
            checks.push(line.trim_end().to_owned());
        }
    }
    game.kill();
    assert_eq!(checks, travel::CHECKS);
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
