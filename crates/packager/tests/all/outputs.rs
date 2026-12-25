//! The outputs: M8 slices 5 and 6, as files. Each output is laid out as players and
//! hosts are given it, from runtimes made up here (the checks that they play and
//! connect are `crates/player/tests/all/packaged.rs` and `scripts/outputs-check.py`); an
//! output whose runtime is missing is skipped and said so; every pack of one build
//! carries one build id, and a changed place another; the game key is made once and
//! kept.

use crate::common;

use std::path::{Path, PathBuf};

use common::{bake, BUILD};
use placewright_pack::Index;
use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::project;

fn place(colour: &str) -> String {
    format!(
        r#"<roblox version="4">
  <Item class="Workspace" referent="W">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="P">
      <Properties>
        <string name="Name">Floor</string>
        <bool name="Anchored">true</bool>
        <Color3uint8 name="Color3uint8">{colour}</Color3uint8>
      </Properties>
    </Item>
  </Item>
</roblox>
"#
    )
}

fn folder(name: &str) -> PathBuf {
    common::folder("outputs", name)
}

/// Runtimes made up of a few bytes each: which ones are there is what matters.
fn runtimes(dir: &Path, programs: &[(&str, &str)], web: bool) -> Runtimes {
    let folder = dir.join("runtimes");
    for (platform, file) in programs {
        std::fs::create_dir_all(folder.join(platform)).unwrap();
        // A Linux program starts as one does, so the zip marks it runnable.
        let bytes: &[u8] = if *platform == outputs::LINUX {
            b"\x7fELF a runtime"
        } else {
            b"MZ a runtime"
        };
        std::fs::write(folder.join(platform).join(file), bytes).unwrap();
    }
    if web {
        std::fs::create_dir_all(folder.join("web/pkg")).unwrap();
        std::fs::write(folder.join("web/index.html"), "<!doctype html>").unwrap();
        std::fs::write(folder.join("web/pkg/module.wasm"), b"\0asm").unwrap();
    }
    std::fs::write(folder.join(outputs::BUILD_FILE), format!("{BUILD}\n")).unwrap();
    Runtimes { folder }
}

const ALL: [(&str, &str); 4] = [
    (outputs::WINDOWS, "placewright-player.exe"),
    (outputs::WINDOWS, "placewright-server.exe"),
    (outputs::LINUX, "placewright-player"),
    (outputs::LINUX, "placewright-server"),
];

fn project(dir: &Path, outputs: &str, colour: &str) -> project::Project {
    std::fs::write(dir.join("Game.rbxlx"), place(colour)).unwrap();
    let file = dir.join(project::FILE_NAME);
    std::fs::write(
        &file,
        format!(
            "[game]\nname = \"Game\"\n\n[[places]]\nid = 0\nfile = \"Game.rbxlx\"\n\n\
             [outputs]\n{outputs}\n"
        ),
    )
    .unwrap();
    project::read(&file).unwrap()
}

fn index(path: &Path) -> Index {
    Index::parse(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn every_output_is_laid_out_as_players_and_hosts_are_given_it() {
    let dir = folder("all");
    let project = project(
        &dir,
        "standalone = true\nclient = true\nserver = true\nbrowser = true\n\
         coordinator = \"https://play.example.com:50000\"",
        "4288914085",
    );
    let built = bake(&project);
    let out = dir.join("build");
    let written = outputs::write(&project, &built, &runtimes(&dir, &ALL, true), &out).unwrap();
    assert!(written.skipped.is_empty(), "{:?}", written.skipped);

    // One build id on every pack: the runtime's and the game's content.
    let build = &built.game.index.build;
    assert!(build.starts_with("test-build-game-"), "{build}");
    assert_eq!(&built.client.index.build, build);
    assert_eq!(&built.server.index.build, build);

    for file in [
        "single-player/Game.exe",
        "single-player/Game.pwpack",
        "single-player/Game-linux",
        "Game.zip",
        "Game client.zip",
        "Game server.zip",
        "client/Game.exe",
        "client/Game.pwpack",
        "client/Game-linux",
        "client/join.toml",
        "server/placewright-server.exe",
        "server/placewright-server-linux",
        "server/server.toml",
        "server/README.txt",
        "server/server-pack/index",
        "server/game-key/game-key.pem",
        "server/game-key/game-key.pub",
        "server/web/index.html",
        "server/web/pkg/module.wasm",
        "server/web/pack/index",
    ] {
        assert!(out.join(file).is_file(), "{file} is missing");
    }
    // The runtime is not changed: the copy is the same bytes.
    assert_eq!(
        std::fs::read(out.join("single-player/Game.exe")).unwrap(),
        b"MZ a runtime"
    );
    let zip = std::fs::read(out.join("Game.zip")).unwrap();
    assert!(zip.starts_with(b"PK\x03\x04"));
    assert!(zip.windows(13).any(|name| name == b"Game/Game.exe"));
    // The Linux player carries its pack, and is runnable where the zip is unpacked.
    for (program, pack) in [
        ("single-player/Game-linux", &built.game),
        ("client/Game-linux", &built.client),
    ] {
        assert_attached(&out.join(program), pack);
    }
    assert_eq!(mode(&zip, "Game/Game-linux"), Some(0o100_755));
    assert_eq!(mode(&zip, "Game/Game.pwpack"), Some(0o100_644));
    assert_eq!(index(&out.join("server/web/pack/index")).build, *build);
    // The server's zip keeps the Linux program runnable, and the client's holds the
    // client under the game's name.
    let server_zip = std::fs::read(out.join("Game server.zip")).unwrap();
    assert_eq!(
        mode(&server_zip, "Game server/placewright-server-linux"),
        Some(0o100_755)
    );
    assert_eq!(
        mode(&server_zip, "Game server/server.toml"),
        Some(0o100_644)
    );
    let client_zip = std::fs::read(out.join("Game client.zip")).unwrap();
    assert!(mode(&client_zip, "Game/join.toml").is_some());
    assert_eq!(mode(&client_zip, "Game/Game-linux"), Some(0o100_755));
    assert_eq!(index(&out.join("server/server-pack/index")).build, *build);

    // The client joins where the project says, trusting the game key it was given;
    // the server's key is the one kept with the project.
    let public = std::fs::read_to_string(dir.join("game-key/game-key.pub")).unwrap();
    let join = std::fs::read_to_string(out.join("client/join.toml")).unwrap();
    assert!(
        join.contains("coordinator = \"https://play.example.com:50000\""),
        "{join}"
    );
    assert!(
        join.contains(&format!("game-key = \"{}\"", public.trim())),
        "{join}"
    );
    assert_eq!(
        std::fs::read(out.join("server/game-key/game-key.pem")).unwrap(),
        std::fs::read(dir.join("game-key/game-key.pem")).unwrap()
    );
    let config = std::fs::read_to_string(out.join("server/server.toml")).unwrap();
    for line in [
        "command = \"run\"",
        "pack = \"server-pack\"",
        "game-key = \"game-key\"",
        "listen = \"0.0.0.0:50000\"",
        "server-host = \"play.example.com\"",
        "max-players = 50",
        "web-root = \"web\"",
    ] {
        assert!(config.contains(line), "`{line}` is not in:\n{config}");
    }
    // How to start it, on each platform, and that the key is private.
    let readme = std::fs::read_to_string(out.join("server/README.txt")).unwrap();
    for words in [
        "double-click placewright-server.exe",
        "./placewright-server-linux",
        "`placewright-server run`",
        "server.toml",
        "keep it private",
        "TCP to port 50000",
    ] {
        assert!(readme.contains(words), "`{words}` is not in:\n{readme}");
    }

    // A second build keeps the key; one with a changed place has another build id.
    let again =
        outputs::write(&project, &bake(&project), &runtimes(&dir, &ALL, true), &out).unwrap();
    assert!(!again.made.iter().any(|(_, what)| what.contains("made now")));
    assert_eq!(
        std::fs::read_to_string(dir.join("game-key/game-key.pub")).unwrap(),
        public
    );
    let changed = self::project(
        &dir,
        "standalone = true\nclient = true\nserver = true\ncoordinator = \"https://a:1\"",
        "4278255360",
    );
    assert_ne!(bake(&changed).game.index.build, *build);
}

#[test]
fn an_output_whose_runtime_is_missing_is_skipped_and_the_rest_are_made() {
    let dir = folder("missing");
    let project = project(
        &dir,
        "standalone = true\nclient = true\nserver = true\nbrowser = true\n\
         coordinator = \"http://127.0.0.1:50000\"",
        "4288914085",
    );
    let built = bake(&project);
    let out = dir.join("build");
    let only = [(outputs::WINDOWS, "placewright-server.exe")];
    let written = outputs::write(&project, &built, &runtimes(&dir, &only, false), &out).unwrap();
    let skipped = written.skipped.join("\n");
    for what in [
        "the single-player game: there is no placewright-player runtime for windows-x86_64 or \
         linux-x86_64",
        "the client: there is no placewright-player runtime for windows-x86_64 or linux-x86_64",
        "the server: there is no placewright-server runtime for linux-x86_64",
        "the browser client: there are no browser client files",
    ] {
        assert!(skipped.contains(what), "`{what}` is not in:\n{skipped}");
    }
    assert!(out.join("server/placewright-server.exe").is_file());
    assert!(!out.join("single-player").exists() && !out.join("client").exists());
    // A coordinator on this machine: served on this machine alone, over plain HTTP.
    let config = std::fs::read_to_string(out.join("server/server.toml")).unwrap();
    assert!(config.contains("listen = \"127.0.0.1:50000\""), "{config}");
    assert!(config.contains("plain-http = true"), "{config}");
    assert!(!config.contains("web-root = "), "{config}");
    // Only the runtime there is named, and how to host for others is said.
    let readme = std::fs::read_to_string(out.join("server/README.txt")).unwrap();
    assert!(readme.contains("placewright-server.exe"), "{readme}");
    assert!(!readme.contains("linux"), "{readme}");
    assert!(readme.contains("set listen to 0.0.0.0:50000"), "{readme}");
}

/// The Linux player's bytes, unchanged, and `pack` after them, found by the reader.
fn assert_attached(program: &Path, pack: &placewright_pack::Pack) {
    let bytes = std::fs::read(program).unwrap();
    let runtime = b"\x7fELF a runtime";
    assert!(bytes.starts_with(runtime), "{}", program.display());
    assert_eq!(&bytes[runtime.len()..], pack.bundle());
    placewright_assets::FileFetch::attached(program).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(program).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}

#[test]
fn a_players_game_is_made_for_the_platforms_there_is_a_player_for() {
    // What is baked is the same whichever runtimes there are.
    let mut baked = None;
    for (name, present, made, missing) in [
        ("windows-player", ALL[0], "Game.exe", outputs::LINUX),
        ("linux-player", ALL[2], "Game-linux", outputs::WINDOWS),
    ] {
        let dir = folder(name);
        let project = project(
            &dir,
            "standalone = true\nclient = true\ncoordinator = \"https://a:1\"",
            "4288914085",
        );
        let out = dir.join("build");
        let runtimes = runtimes(&dir, &[present], false);
        let built = baked.get_or_insert_with(|| bake(&project));
        let written = outputs::write(&project, built, &runtimes, &out).unwrap();
        assert_eq!(written.skipped.len(), 2, "{:?}", written.skipped);
        for (skipped, what) in written
            .skipped
            .iter()
            .zip(["the single-player game", "the client"])
        {
            let words = format!("{what}: there is no placewright-player runtime for {missing} in");
            assert!(skipped.starts_with(&words), "{skipped}");
        }
        let windows = missing == outputs::LINUX;
        for (folder, zip) in [("single-player", "Game.zip"), ("client", "Game client.zip")] {
            let zip = std::fs::read(out.join(zip)).unwrap();
            for (file, is_there) in [
                (made, true),
                ("Game.exe", windows),
                ("Game.pwpack", windows),
                ("Game-linux", !windows),
                ("join.toml", folder == "client"),
            ] {
                assert_eq!(out.join(folder).join(file).is_file(), is_there, "{file}");
                assert_eq!(mode(&zip, &format!("Game/{file}")).is_some(), is_there);
            }
        }
    }
}

#[test]
fn runtimes_of_another_build_are_refused() {
    let dir = folder("other-build");
    let runtimes = runtimes(&dir, &ALL, false);
    assert!(runtimes.check(BUILD).is_ok());
    let why = runtimes.check("another").unwrap_err();
    assert!(
        why.contains("build test-build") && why.contains("build another"),
        "{why}"
    );
}

#[test]
fn a_client_needs_the_address_it_joins() {
    let dir = folder("no-address");
    let project = project(&dir, "client = true", "4288914085");
    let why = outputs::write(
        &project,
        &bake(&project),
        &runtimes(&dir, &ALL, false),
        &dir.join("build"),
    )
    .unwrap_err();
    assert!(
        why.contains("coordinator = \"https://<host>:<port>\""),
        "{why}"
    );
}

#[test]
fn the_attached_exe_is_signed_by_the_projects_command() {
    let dir = folder("sign");
    let command = if cfg!(windows) {
        r#"["cmd", "/C", "echo {file}>signed.txt"]"#
    } else {
        r#"["sh", "-c", "echo {file} > signed.txt"]"#
    };
    let project = project(
        &dir,
        &format!("standalone = true\nattach = true\nsign = {command}"),
        "4288914085",
    );
    let built = bake(&project);
    let out = dir.join("build");
    outputs::write(&project, &built, &runtimes(&dir, &ALL, false), &out).unwrap();
    let exe = std::path::absolute(out.join("single-player/Game.exe")).unwrap();
    let bytes = std::fs::read(&exe).unwrap();
    // The runtime, and the pack after it.
    assert!(bytes.starts_with(b"MZ a runtime"));
    assert_eq!(&bytes["MZ a runtime".len()..], built.game.bundle());
    assert!(!out.join("Game.zip").exists());
    // The Linux program has its pack attached as ever, and is not the one signed.
    assert_attached(&out.join("single-player/Game-linux"), &built.game);
    let signed = std::fs::read_to_string(dir.join("signed.txt")).unwrap();
    assert_eq!(signed.trim(), exe.display().to_string());

    // A command that fails stops the build with its words.
    let failing = project_with_sign(&dir, r#"["a-program-that-is-not-there"]"#);
    let why = outputs::write(&failing, &built, &runtimes(&dir, &ALL, false), &out).unwrap_err();
    assert!(why.contains("cannot run the sign command"), "{why}");
}

fn project_with_sign(dir: &Path, sign: &str) -> project::Project {
    project(
        dir,
        &format!("standalone = true\nattach = true\nsign = {sign}"),
        "4288914085",
    )
}

/// The Unix mode a zip's central directory gives the entry `name`.
fn mode(zip: &[u8], name: &str) -> Option<u32> {
    let mut at = 0;
    while at + 46 <= zip.len() {
        if zip[at..at + 4] == [0x50, 0x4b, 0x01, 0x02] {
            let read16 = |i: usize| u16::from_le_bytes([zip[at + i], zip[at + i + 1]]) as usize;
            let (name_len, extra, comment) = (read16(28), read16(30), read16(32));
            let attributes = u32::from_le_bytes(zip[at + 38..at + 42].try_into().unwrap());
            if &zip[at + 46..at + 46 + name_len] == name.as_bytes() {
                return Some(attributes >> 16);
            }
            at += 46 + name_len + extra + comment;
        } else {
            at += 1;
        }
    }
    None
}

/// The game's icon is in the packs a client reads and, on Windows, on every game exe,
/// beside its pack or with it attached, with version information naming the game,
/// which Windows itself reads back; the exe still runs. The runtime here is a small
/// program of Windows' own, so the check runs only there.
#[cfg(windows)]
#[test]
fn the_games_exe_carries_its_name_and_icon() {
    use placewright_packager::{icon, version};

    let dir = folder("icon");
    let side = 300;
    let rgba: Vec<u8> = (0..side * side)
        .flat_map(|i| [(i % 251) as u8, 40, 200, 255])
        .collect();
    let png = placewright_pack::image::encode_png(side, side, &rgba).unwrap();
    std::fs::write(dir.join("icon.png"), &png).unwrap();
    let runtimes = dir.join("runtimes");
    std::fs::create_dir_all(runtimes.join(outputs::WINDOWS)).unwrap();
    let this = placewright_testkit::process::small_program(std::env::var_os("SystemRoot"));
    let said = |program: &Path| {
        let ran = std::process::Command::new(program).output().unwrap();
        assert!(ran.status.success(), "{} does not run", program.display());
        ran.stdout
    };
    // Each exe made, and what Windows is to say of it.
    let mut made_exes = Vec::new();
    // What is baked is the same whether it is attached and whatever the version.
    let mut baked = None;
    std::fs::copy(
        &this,
        runtimes
            .join(outputs::WINDOWS)
            .join("placewright-player.exe"),
    )
    .unwrap();
    std::fs::create_dir_all(runtimes.join(outputs::LINUX)).unwrap();
    std::fs::write(
        runtimes.join(outputs::LINUX).join("placewright-player"),
        b"\x7fELF a runtime",
    )
    .unwrap();
    let runtimes = Runtimes { folder: runtimes };

    for attach in [false, true] {
        let mut project = project(
            &dir,
            &format!(
                "standalone = true\nattach = {attach}\nclient = true\n\
                 coordinator = \"https://play.example.com:50000\""
            ),
            "4288914085",
        );
        project.icon = Some(PathBuf::from("icon.png"));
        project.saves = Some("saved games".to_owned());
        // The version given once, and the default once.
        project.version = attach.then(|| "2.5.1".to_owned());
        let built = baked.get_or_insert_with(|| bake(&project));
        let made = built.icon.clone().expect("the icon is baked");
        assert_eq!(
            placewright_pack::image::decode_png(&made).unwrap().width,
            icon::LARGEST
        );
        // In the packs a client reads, not in the server's.
        for (pack, has) in [
            (&built.game, true),
            (&built.client, true),
            (&built.server, false),
        ] {
            assert_eq!(pack.index.assets.contains_key(icon::ICON_ID), has);
        }
        assert_eq!(built.game.index.game.as_deref(), Some("Game"));

        let out = dir.join(format!("build-{attach}"));
        let written = outputs::write(&project, built, &runtimes, &out).unwrap();
        assert!(written.skipped.is_empty(), "{:?}", written.skipped);
        // A Linux program has no place for an icon: its pack alone carries it.
        assert_attached(&out.join("single-player/Game-linux"), &built.game);
        assert_attached(&out.join("client/Game-linux"), &built.client);
        for exe in ["single-player/Game.exe", "client/Game.exe"] {
            let exe = out.join(exe);
            let bytes = std::fs::read(&exe).unwrap();
            assert_eq!(
                icon::exe_icon(&bytes).unwrap().as_deref(),
                Some(made.as_slice()),
                "{}",
                exe.display()
            );
            let shown = if attach { "2.5.1" } else { "1.0" };
            let numbers = if attach { [2, 5, 1, 0] } else { [1, 0, 0, 0] };
            assert_eq!(
                version::exe_version(&bytes).unwrap(),
                Some(version::ExeVersion {
                    product: "Game".into(),
                    description: "Game".into(),
                    version: shown.into(),
                    numbers,
                })
            );
            let fixed = format!("{}.{}.{}", numbers[0], numbers[1], numbers[2]);
            // It still runs, and does what it did.
            assert_eq!(said(&exe), said(&this), "{}", exe.display());
            made_exes.push((exe, format!("Game|Game|{shown}|{fixed}")));
        }
        if attach {
            // The pack attached after the icon is still found through the headers.
            placewright_assets::FileFetch::attached(&out.join("single-player/Game.exe")).unwrap();
        }
    }
    // Windows reads the same: what Task Manager and Properties show.
    let script: String = made_exes
        .iter()
        .map(|(exe, _)| {
            format!(
                "$v = (Get-Item -LiteralPath '{}').VersionInfo; \
                 $v.FileDescription + '|' + $v.ProductName + '|' + $v.ProductVersion + '|' + \
                 $v.FileMajorPart + '.' + $v.FileMinorPart + '.' + $v.FileBuildPart; ",
                exe.display()
            )
        })
        .collect();
    let read = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .unwrap();
    let seen = String::from_utf8_lossy(&read.stdout);
    let wanted: Vec<_> = made_exes.iter().map(|(_, words)| words.as_str()).collect();
    assert_eq!(seen.lines().collect::<Vec<_>>(), wanted);
    // The runtime itself is not changed.
    assert_eq!(
        std::fs::read(
            runtimes
                .folder
                .join(outputs::WINDOWS)
                .join("placewright-player.exe")
        )
        .unwrap(),
        std::fs::read(&this).unwrap()
    );
}

#[test]
fn the_server_keeps_saves_where_the_project_says() {
    let dir = folder("saves");
    let mut project = project(&dir, "standalone = false\nserver = true", "4288914085");
    project.saves = Some("saved games".to_owned());
    let built = bake(&project);
    let out = dir.join("build");
    outputs::write(&project, &built, &runtimes(&dir, &ALL, false), &out).unwrap();
    let config = std::fs::read_to_string(out.join("server/server.toml")).unwrap();
    assert!(config.contains("save = \"saved games\""), "{config}");
}

#[test]
fn an_icon_on_a_runtime_that_is_not_an_executable_stops_the_build() {
    let dir = folder("icon-not-exe");
    let png = placewright_pack::image::encode_png(16, 16, &[200; 16 * 16 * 4]).unwrap();
    std::fs::write(dir.join("icon.png"), png).unwrap();
    let mut project = project(&dir, "standalone = true", "4288914085");
    project.icon = Some(PathBuf::from("icon.png"));
    let why = outputs::write(
        &project,
        &bake(&project),
        &runtimes(&dir, &ALL, false),
        &dir.join("build"),
    )
    .unwrap_err();
    assert!(
        why.contains("cannot give") && why.contains("the game's icon"),
        "{why}"
    );
}

#[test]
fn where_players_keep_saves_goes_in_the_packs_players_read() {
    let dir = folder("player-saves");
    let mut project = project(&dir, "standalone = true", "4288914085");
    assert_eq!(bake(&project).game.index.saves, None);
    project.player_saves = Some(placewright_pack::Saves::Beside("saves".to_owned()));
    let built = bake(&project);
    let saves = Some(placewright_pack::Saves::Beside("saves".to_owned()));
    assert_eq!(built.game.index.saves, saves);
    assert_eq!(built.client.index.saves, saves);
    assert_eq!(built.server.index.saves, None);
    let out = dir.join("build");
    outputs::write(&project, &built, &runtimes(&dir, &ALL, false), &out).unwrap();
    let pack = std::fs::read(out.join("single-player/Game.pwpack")).unwrap();
    assert!(String::from_utf8_lossy(&pack).contains("\nsaves beside saves\n"));
}

#[test]
fn the_games_options_go_in_the_packs_and_its_window_not_in_the_servers() {
    let dir = folder("options");
    let mut project = project(&dir, "standalone = true", "4288914085");
    let default = placewright_pack::GameOptions::default();
    assert_eq!(bake(&project).client.index.options, default);
    project.options.hide_core_menu = true;
    project.options.fullscreen = false;
    let built = bake(&project);
    assert_eq!(built.game.index.options, project.options);
    assert_eq!(built.client.index.options, project.options);
    assert_eq!(built.server.index.options, default);
    project.options.chat = false;
    project.options.player_list = false;
    let built = bake(&project);
    assert_eq!(built.game.index.options, project.options);
    assert_eq!(built.client.index.options, project.options);
    let server = built.server.index.options;
    assert!(!server.chat && !server.player_list && server.fullscreen);
}

/// A server for many machines: a folder for the coordinator's machine and one for
/// each host machine, each with a config for its command and words on how to start
/// it; the host's holds the game key's public half alone, and no agents' secret.
#[test]
fn a_server_for_many_machines_is_a_coordinator_folder_and_a_host_folder() {
    let dir = folder("agents");
    let project = project(
        &dir,
        "client = true\nserver = true\nbrowser = true\nhosting = \"agents\"\n\
         coordinator = \"https://play.example.com:50000\"\n\
         coordinator-for-hosts = \"https://10.0.0.2:50000\"",
        "4288914085",
    );
    let built = bake(&project);
    let out = dir.join("build");
    let written = outputs::write(&project, &built, &runtimes(&dir, &ALL, true), &out).unwrap();
    assert!(written.skipped.is_empty(), "{:?}", written.skipped);
    for file in [
        "server/coordinator/placewright-server.exe",
        "server/coordinator/placewright-server-linux",
        "server/coordinator/server.toml",
        "server/coordinator/README.txt",
        "server/coordinator/server-pack/index",
        "server/coordinator/game-key/game-key.pem",
        "server/coordinator/game-key/game-key.pub",
        "server/coordinator/web/index.html",
        "server/coordinator/web/pack/index",
        "server/host/placewright-server.exe",
        "server/host/placewright-server-linux",
        "server/host/server.toml",
        "server/host/README.txt",
        "server/host/server-pack/index",
        "server/host/game-key/game-key.pub",
        "Game coordinator.zip",
        "Game host.zip",
        "client/join.toml",
    ] {
        assert!(out.join(file).is_file(), "{file} is missing");
    }
    // The host never holds the game key's private half, nor the agents' secret,
    // which the coordinator makes and the developer copies by hand.
    for file in [
        "server/host/game-key/game-key.pem",
        "server/host/agent-secret",
        "server/coordinator/agent-secret",
        "server/server.toml",
        "Game server.zip",
    ] {
        assert!(!out.join(file).exists(), "{file} should not be there");
    }
    let host_zip = std::fs::read(out.join("Game host.zip")).unwrap();
    assert!(mode(&host_zip, "Game host/game-key/game-key.pub").is_some());
    assert!(mode(&host_zip, "Game host/game-key/game-key.pem").is_none());
    assert_eq!(
        mode(&host_zip, "Game host/placewright-server-linux"),
        Some(0o100_755)
    );
    let coordinator_zip = std::fs::read(out.join("Game coordinator.zip")).unwrap();
    assert!(mode(&coordinator_zip, "Game coordinator/game-key/game-key.pem").is_some());

    let build = &built.server.index.build;
    let coordinator = std::fs::read_to_string(out.join("server/coordinator/server.toml")).unwrap();
    for line in [
        "command = \"coordinator\"",
        "pack = \"server-pack\"",
        "game-key = \"game-key\"",
        "save = \"save\"",
        "listen = \"0.0.0.0:50000\"",
        "max-players = 50",
        "web-root = \"web\"",
    ] {
        assert!(
            coordinator.contains(line),
            "`{line}` is not in:\n{coordinator}"
        );
    }
    // Only fields `coordinator` takes, so it does not leave them out unread.
    for field in [
        "server-bind =",
        "server-host =",
        "coordinator =",
        "agent-secret =",
    ] {
        assert!(
            !coordinator.lines().any(|l| l.starts_with(field)),
            "{field}\n{coordinator}"
        );
    }
    let host = std::fs::read_to_string(out.join("server/host/server.toml")).unwrap();
    for line in [
        "command = \"agent\"",
        "pack = \"server-pack\"",
        "game-key = \"game-key\"",
        "coordinator = \"https://10.0.0.2:50000\"",
        "agent-secret = \"agent-secret\"",
        "server-bind = \"0.0.0.0\"",
        "# server-host = ",
    ] {
        assert!(host.contains(line), "`{line}` is not in:\n{host}");
    }
    for field in ["listen =", "max-players =", "web-root ="] {
        assert!(
            !host.lines().any(|l| l.starts_with(field)),
            "{field}\n{host}"
        );
    }
    let readme = std::fs::read_to_string(out.join("server/coordinator/README.txt")).unwrap();
    assert!(
        readme.contains("placewright-server coordinator"),
        "{readme}"
    );
    assert!(readme.contains("save/agent-secret"), "{readme}");
    assert!(readme.contains("./placewright-server-linux"), "{readme}");
    assert!(readme.contains("double-click"), "{readme}");
    assert!(readme.contains(build.as_str()), "{readme}");
    let readme = std::fs::read_to_string(out.join("server/host/README.txt")).unwrap();
    assert!(readme.contains("placewright-server agent"), "{readme}");
    assert!(readme.contains("https://10.0.0.2:50000"), "{readme}");

    // The hosts join where players do when not told otherwise; on this machine
    // alone, every address is this machine's.
    let project = self::project(
        &dir,
        "server = true\nhosting = \"agents\"\ncoordinator = \"https://127.0.0.1:50000\"",
        "4288914085",
    );
    // The place is the same one, so what was baked is.
    outputs::write(&project, &built, &runtimes(&dir, &ALL, false), &out).unwrap();
    let host = std::fs::read_to_string(out.join("server/host/server.toml")).unwrap();
    assert!(
        host.contains("coordinator = \"https://127.0.0.1:50000\""),
        "{host}"
    );
    assert!(host.contains("server-bind = \"127.0.0.1\""), "{host}");
    let coordinator = std::fs::read_to_string(out.join("server/coordinator/server.toml")).unwrap();
    assert!(
        coordinator.contains("listen = \"127.0.0.1:50000\""),
        "{coordinator}"
    );

    // Without where players join, the hosts cannot be told where to join.
    let project = self::project(&dir, "server = true\nhosting = \"agents\"", "4288914085");
    let why = outputs::write(&project, &built, &runtimes(&dir, &ALL, false), &out).unwrap_err();
    assert!(
        why.contains("a server for many machines needs the address"),
        "{why}"
    );
}
