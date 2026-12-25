//! The outputs: what a developer hands to players and to hosts, made from a build's
//! packs and the prebuilt runtimes, which are the same for every game and are never
//! changed but for a copy renamed and given the game's name, version and icon, and,
//! on request, a pack attached to one.
//!
//! ```text
//! <out>/single-player/<Game>.exe     the player, renamed  (single player)
//! <out>/single-player/<Game>.pwpack  both sides' pack
//! <out>/single-player/<Game>-linux   the Linux player, both sides' pack attached
//! <out>/<Game>.zip               that folder, zipped, as <Game>/
//! <out>/client/<Game>.exe        the player, renamed       (client)
//! <out>/client/<Game>.pwpack     the client pack
//! <out>/client/<Game>-linux      the Linux player, the client pack attached
//! <out>/client/join.toml         where to join, and the game key's public half
//! <out>/<Game> client.zip        that folder, zipped, as <Game>/
//! <out>/server/placewright-server.exe, placewright-server-linux   (server, per platform)
//! <out>/server/server.toml       the `run` command's settings, and the command
//! <out>/server/README.txt        how to start it
//! <out>/server/server-pack/      the server pack
//! <out>/server/game-key/         the game key, both halves
//! <out>/server/web/              the browser client's files and its pack (browser)
//! <out>/<Game> server.zip        that folder, zipped, as <Game> server/
//! ```
//!
//! A server for many machines is two folders in place of `server/`'s files: what
//! the coordinator's machine is given and what each host machine is.
//!
//! ```text
//! <out>/server/coordinator/      the executables, server.toml for `coordinator`,
//!                                the server pack, both halves of the game key, web/
//! <out>/server/host/             the executables, server.toml for `agent`, the
//!                                server pack, the game key's public half alone
//! <out>/<Game> coordinator.zip   the first, zipped, as <Game> coordinator/
//! <out>/<Game> host.zip          the second, zipped, as <Game> host/
//! ```

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use placewright_assets::disk;
use placewright_http::{GameKey, PRIVATE_FILE, PUBLIC_FILE};
use placewright_pack::image::Effort;
use placewright_pack::Pack;

use crate::build::Built;
use crate::project::{Hosting, Project, AGENTS_NEED_COORDINATOR, CLIENT_NEEDS_COORDINATOR};
use crate::shipping::icon;
use crate::shipping::version;
use crate::shipping::zip;

/// The runtimes for Windows on x86-64, under the runtimes folder.
pub const WINDOWS: &str = "windows-x86_64";
/// The runtimes for Linux on x86-64.
pub const LINUX: &str = "linux-x86_64";
/// The browser client's files: what `scripts/build-web.sh` writes.
pub const WEB: &str = "web";
/// The file in the runtimes folder that holds the build id they were built as.
pub const BUILD_FILE: &str = "build";
/// The player's runtime, the server's, without `.exe`.
pub const PLAYER: &str = "placewright-player";
pub const SERVER: &str = "placewright-server";
/// What a Linux runtime's name ends with in the outputs, so that it is told from the
/// Windows one beside it: `placewright-server-linux`, `<Game>-linux`.
pub const LINUX_SUFFIX: &str = "-linux";
/// The single-player game's folder in the outputs. Its zip holds it under the
/// game's name, as a player is given it.
pub const STANDALONE_FOLDER: &str = "single-player";

/// The client output's file of where to join, beside the exe.
pub const JOIN_FILE: &str = "join.toml";
/// The server output's settings for `run`.
pub const SERVER_CONFIG: &str = "server.toml";
/// The server output's pack folder, and its game key's.
pub const SERVER_PACK: &str = "server-pack";
pub const KEY_FOLDER: &str = "game-key";
/// The browser client's files in the server output, which `web-root` names, and
/// the client pack in them, where the page looks for it.
pub const WEB_FOLDER: &str = "web";
pub const WEB_PACK: &str = "pack";
/// A server for many machines: the coordinator's folder and the host machines', in
/// the server's, and the file in each that says how to start it.
pub const COORDINATOR_FOLDER: &str = "coordinator";
pub const HOST_FOLDER: &str = "host";
pub const README: &str = "README.txt";
/// The agents' secret, as a host machine's config names its copy: beside the
/// config. The coordinator makes it in its save folder.
pub const AGENT_SECRET: &str = "agent-secret";

/// The port the coordinator listens on when the project names none.
pub const DEFAULT_PORT: u16 = 50000;

/// What writing the outputs made and what it could not.
#[derive(Clone, Debug, Default)]
pub struct Written {
    /// Each file or folder made, with what it is.
    pub made: Vec<(PathBuf, String)>,
    /// Each output, or part of one, not made, with why.
    pub skipped: Vec<String>,
}

/// The prebuilt runtimes: a folder holding `windows-x86_64` and `linux-x86_64`, each
/// with `placewright-player` and `placewright-server`, `web` with the browser
/// client's files, and `build`, the build id they are.
pub struct Runtimes {
    pub folder: PathBuf,
}

impl Runtimes {
    /// The runtimes folder a release lays out beside a program: `runtimes` in the
    /// program's folder. The `placewright` command and the wizard look there when
    /// they are not told.
    pub fn beside(program: &Path) -> Runtimes {
        let folder = program.parent().map_or_else(
            || PathBuf::from("runtimes"),
            |folder| folder.join("runtimes"),
        );
        Runtimes { folder }
    }

    /// The runtimes beside the program running now; see [`Runtimes::beside`].
    pub fn beside_this_program() -> Runtimes {
        match std::env::current_exe() {
            Ok(program) => Runtimes::beside(&program),
            Err(_) => Runtimes {
                folder: PathBuf::from("runtimes"),
            },
        }
    }

    /// Which runtimes the folder holds, each as `<platform>/<program>`, and whether it
    /// holds the browser client's files.
    pub fn present(&self) -> (Vec<String>, bool) {
        let mut found = Vec::new();
        for platform in [WINDOWS, LINUX] {
            for program in [PLAYER, SERVER] {
                if let Some(path) = self.program(platform, program) {
                    let file = path.file_name().unwrap_or_default().to_string_lossy();
                    found.push(format!("{platform}/{file}"));
                }
            }
        }
        (found, self.web().is_some())
    }

    /// A runtime's program for a platform, if it is there.
    fn program(&self, platform: &str, name: &str) -> Option<PathBuf> {
        let file = if platform == WINDOWS {
            format!("{name}.exe")
        } else {
            name.to_owned()
        };
        let path = self.folder.join(platform).join(file);
        path.is_file().then_some(path)
    }

    /// A runtime's program for each platform, if it is there.
    fn programs(&self, name: &str) -> Vec<(&'static str, Option<PathBuf>)> {
        [WINDOWS, LINUX]
            .into_iter()
            .map(|platform| (platform, self.program(platform, name)))
            .collect()
    }

    /// Whether any platform has its program, of the runtimes `name`, to make the
    /// output `what` with; each platform without one is said in `skipped`.
    fn any(&self, programs: &Programs, name: &str, what: &str, skipped: &mut Vec<String>) -> bool {
        if programs.iter().all(|(_, program)| program.is_none()) {
            skipped.push(format!(
                "{what}: there is no {name} runtime for {WINDOWS} or {LINUX} in `{}`",
                self.folder.display()
            ));
            return false;
        }
        for (platform, _) in programs.iter().filter(|(_, program)| program.is_none()) {
            skipped.push(format!(
                "{what}: there is no {name} runtime for {platform} in `{}`",
                self.folder.join(platform).display()
            ));
        }
        true
    }

    /// The browser client's files, if they are there.
    fn web(&self) -> Option<PathBuf> {
        let path = self.folder.join(WEB);
        path.join("index.html").is_file().then_some(path)
    }

    /// Fails if the runtimes say they are of another build than `build`, the
    /// packager's own: a pack's bytecode is only for the Luau it was compiled with.
    pub fn check(&self, build: &str) -> Result<(), String> {
        let file = self.folder.join(BUILD_FILE);
        let Ok(theirs) = std::fs::read_to_string(&file) else {
            return Ok(());
        };
        let theirs = theirs.trim();
        if theirs == build {
            Ok(())
        } else {
            Err(format!(
                "the runtimes in `{}` are build {theirs}, and this packager is build {build}. \
                 Use the runtimes that came with this packager, or fill the folder again with \
                 scripts/fill-runtimes.sh",
                self.folder.display()
            ))
        }
    }
}

/// Writes every output the project asks for under `out`, from the packs `built`
/// made and the runtimes in `runtimes`. An output whose runtime is not there is
/// skipped and said so; the others are made.
pub fn write(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    out: &Path,
) -> Result<Written, String> {
    let mut written = Written::default();
    let outputs = project.outputs;
    let name = &project.name;
    let players = runtimes.programs(PLAYER);
    disk::make_folder(out)?;

    if outputs.standalone {
        let what = "the single-player game";
        if runtimes.any(&players, PLAYER, what, &mut written.skipped) {
            standalone(project, built, &players, out, &mut written)?;
        }
    }

    let hosted = outputs.client || outputs.server;
    let key = if hosted {
        let folder = project.key_folder();
        let (key, made) = GameKey::load_or_make(&folder)?;
        if made {
            written.made.push((
                folder.clone(),
                "the game key, made now and kept for every later build".into(),
            ));
        }
        Some((key, folder))
    } else {
        None
    };

    if outputs.client {
        let coordinator = project
            .coordinator
            .as_deref()
            .ok_or_else(|| format!("{}: {CLIENT_NEEDS_COORDINATOR}", project.path.display()))?;
        if runtimes.any(&players, PLAYER, "the client", &mut written.skipped) {
            let folder = out.join("client");
            fresh_folder(&folder)?;
            game_programs(project, built, &players, &built.client, false, &folder)?;
            let public = key.as_ref().map(|(key, _)| key.public().to_string());
            let join = join_file(coordinator, public.as_deref().unwrap_or_default());
            disk::write(folder.join(JOIN_FILE), join.as_bytes())?;
            written.made.push((
                folder.clone(),
                format!("the client, build {}", built.client.index.build),
            ));
            let zip = out.join(format!("{name} client.zip"));
            let what = "the client's folder, zipped, for players";
            zip_folder(&folder, name, zip, what, built.effort, &mut written)?;
        }
    }

    if outputs.server {
        let programs = runtimes.programs(SERVER);
        if !runtimes.any(&programs, SERVER, "the server", &mut written.skipped) {
            if outputs.browser {
                written
                    .skipped
                    .push("the browser client: it is served by the server output".into());
            }
            return Ok(written);
        }
        let key = key.as_ref().map(|(_, from)| from.as_path());
        match project.hosting {
            Hosting::Run => {
                run_folder(project, built, runtimes, &programs, key, out, &mut written)?
            }
            Hosting::Agents => {
                agents_folders(project, built, runtimes, &programs, key, out, &mut written)?
            }
        }
    }
    Ok(written)
}

/// A runtime's program for each platform, `None` where it is not there.
type Programs<'a> = [(&'a str, Option<PathBuf>)];

/// A server's folder, emptied: each server runtime present, the server pack, and
/// the game key's halves named.
fn server_folder(
    folder: &Path,
    programs: &Programs,
    built: &Built,
    key: Option<&Path>,
    halves: &[&str],
) -> Result<(), String> {
    fresh_folder(folder)?;
    for (platform, program) in programs {
        if let Some(program) = program {
            let file = program.file_name().unwrap_or_default().to_string_lossy();
            copy(program, &folder.join(packaged_name(platform, &file)))?;
        }
    }
    placewright_assets::write_folder(&built.server, &folder.join(SERVER_PACK))?;
    if let Some(from) = key {
        let to = folder.join(KEY_FOLDER);
        disk::make_folder(&to)?;
        for file in halves {
            copy(&from.join(file), &to.join(file))?;
        }
    }
    Ok(())
}

/// The settings and the readme of a server's folder.
fn settings_and_readme(folder: &Path, config: &str, readme: &str) -> Result<(), String> {
    disk::write(folder.join(SERVER_CONFIG), config.as_bytes())?;
    disk::write(folder.join(README), readme.as_bytes())
}

/// A program's file name in the outputs: a Linux one's ends with [`LINUX_SUFFIX`], as
/// `placewright-server-linux`, so it is not taken for the Windows one beside it.
pub fn packaged_name(platform: &str, file: &str) -> String {
    if platform == LINUX {
        format!("{file}{LINUX_SUFFIX}")
    } else {
        file.to_owned()
    }
}

/// The browser client's files and the client pack in a server's folder, if the
/// project asks for them and the runtimes hold them: whether they were written.
fn browser_files(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    folder: &Path,
    written: &mut Written,
) -> Result<bool, String> {
    if !project.outputs.browser {
        return Ok(false);
    }
    let Some(web) = runtimes.web() else {
        written.skipped.push(format!(
            "the browser client: there are no browser client files in `{}`",
            runtimes.folder.join(WEB).display()
        ));
        return Ok(false);
    };
    let to = folder.join(WEB_FOLDER);
    copy_folder(&web, &to)?;
    placewright_assets::write_folder(&built.client, &to.join(WEB_PACK))?;
    written.made.push((
        to,
        format!(
            "the browser client, served by the server, build {}",
            built.client.index.build
        ),
    ));
    Ok(true)
}

/// The server for one machine: `placewright-server` in its folder, double-clicked or
/// run with no arguments, serves the game, as `run` with its server.toml.
fn run_folder(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    programs: &Programs,
    key: Option<&Path>,
    out: &Path,
    written: &mut Written,
) -> Result<(), String> {
    let name = &project.name;
    let folder = out.join("server");
    server_folder(&folder, programs, built, key, &[PRIVATE_FILE, PUBLIC_FILE])?;
    let browser = browser_files(project, built, runtimes, &folder, written)?;
    let config = server_config(project, &built.server, browser);
    let build = &built.server.index.build;
    let readme = server_readme(project, build, programs);
    settings_and_readme(&folder, &config, &readme)?;
    written
        .made
        .push((folder.clone(), format!("the server, build {build}")));
    let prefix = format!("{name} server");
    let zip = out.join(format!("{prefix}.zip"));
    let what = "the server's folder, zipped, for the host: it holds the game key";
    zip_folder(&folder, &prefix, zip, what, built.effort, written)
}

/// The server for many machines: a folder for the coordinator's machine, which runs
/// `placewright-server coordinator`, and one for each host machine, which runs
/// `placewright-server agent`, holding the game key's public half alone.
fn agents_folders(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    programs: &Programs,
    key: Option<&Path>,
    out: &Path,
    written: &mut Written,
) -> Result<(), String> {
    if project.coordinator.is_none() {
        return Err(format!(
            "{}: {AGENTS_NEED_COORDINATOR}",
            project.path.display()
        ));
    }
    let name = &project.name;
    let build = &built.server.index.build;
    let root = out.join("server");
    fresh_folder(&root)?;

    let folder = root.join(COORDINATOR_FOLDER);
    server_folder(&folder, programs, built, key, &[PRIVATE_FILE, PUBLIC_FILE])?;
    let browser = browser_files(project, built, runtimes, &folder, written)?;
    let config = coordinator_config(project, &built.server, browser);
    let readme = coordinator_readme(project, build, programs);
    settings_and_readme(&folder, &config, &readme)?;
    written.made.push((
        folder.clone(),
        format!("the coordinator, for its machine, build {build}"),
    ));
    let prefix = format!("{name} coordinator");
    let zip = out.join(format!("{prefix}.zip"));
    let what = "the coordinator's folder, zipped, for its machine: it holds the game key";
    zip_folder(&folder, &prefix, zip, what, built.effort, written)?;

    let folder = root.join(HOST_FOLDER);
    server_folder(&folder, programs, built, key, &[PUBLIC_FILE])?;
    let config = host_config(project, &built.server);
    let readme = host_readme(project, build, programs);
    settings_and_readme(&folder, &config, &readme)?;
    written.made.push((
        folder.clone(),
        format!("the host, for each machine that runs game servers, build {build}"),
    ));
    let prefix = format!("{name} host");
    let zip = out.join(format!("{prefix}.zip"));
    let what = "the host's folder, zipped, for each host machine: the game key's public half alone";
    zip_folder(&folder, &prefix, zip, what, built.effort, written)
}

/// The single-player game: each player present, renamed, with its pack, and the
/// folder zipped, or, if the project asks, the pack attached to the Windows one too,
/// no zip, and the developer's signing command run on that exe.
fn standalone(
    project: &Project,
    built: &Built,
    players: &Programs,
    out: &Path,
    written: &mut Written,
) -> Result<(), String> {
    let name = &project.name;
    let folder = out.join(STANDALONE_FOLDER);
    fresh_folder(&folder)?;
    let build = &built.game.index.build;
    let attach = project.outputs.attach;
    let made = game_programs(project, built, players, &built.game, attach, &folder)?;
    if attach {
        for (platform, program) in made {
            written.made.push((
                program.clone(),
                format!("the single-player game, its pack attached, build {build}"),
            ));
            if let (WINDOWS, Some(command)) = (platform, &project.sign) {
                sign(project, command, &program)?;
                written
                    .made
                    .push((program, "signed by the project's sign command".into()));
            }
        }
        return Ok(());
    }
    written.made.push((
        folder.clone(),
        format!("the single-player game, build {build}"),
    ));
    let zip = out.join(format!("{name}.zip"));
    let what = "the single-player game's folder, zipped";
    zip_folder(&folder, name, zip, what, built.effort, written)
}

/// Each player present, renamed for the game, in `folder`, with `pack`; gives each
/// one's platform and path. The Windows one has the pack beside it, or attached to it
/// with `attach`. The Linux one always has it attached: a player looks for a pack
/// under its own name, which `-linux` makes another than the Windows one's.
fn game_programs<'a>(
    project: &Project,
    built: &Built,
    players: &Programs<'a>,
    pack: &Pack,
    attach: bool,
    folder: &Path,
) -> Result<Vec<(&'a str, PathBuf)>, String> {
    let name = &project.name;
    let mut made = Vec::new();
    for (platform, player) in players {
        let Some(player) = player else { continue };
        let windows = *platform == WINDOWS;
        let (file, mut bytes) = if windows {
            (format!("{name}.exe"), player_exe(project, player, built)?)
        } else {
            (packaged_name(platform, name), disk::read(player)?)
        };
        if attach || !windows {
            bytes.extend_from_slice(&pack.bundle());
        } else {
            let beside = format!("{name}.{}", placewright_assets::BUNDLE_EXTENSION);
            placewright_assets::write_bundle(pack, &folder.join(beside))?;
        }
        let program = folder.join(file);
        disk::write(&program, &bytes)?;
        if !windows {
            make_runnable(&program)?;
        }
        made.push((*platform, program));
    }
    Ok(made)
}

/// Marks a program as one to run, where files have a mode; elsewhere its zip alone
/// carries that.
#[cfg(unix)]
fn make_runnable(program: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("cannot mark `{}` as a program: {error}", program.display()))
}

#[cfg(not(unix))]
fn make_runnable(_program: &Path) -> Result<(), String> {
    Ok(())
}

/// The Windows player's bytes as a game's exe holds them: with the game's icon, if
/// it has one, and version information naming the game. A runtime that is not a
/// Windows exe, as the tests' few bytes, is kept as it is, unless there is an icon
/// to give it, which it cannot take.
fn player_exe(project: &Project, player: &Path, built: &Built) -> Result<Vec<u8>, String> {
    let mut bytes = disk::read(player)?;
    if let Some(png) = &built.icon {
        bytes = icon::set_exe_icon(&bytes, png)
            .map_err(|why| format!("cannot give `{}` the game's icon: {why}", player.display()))?;
    }
    if version::is_exe(&bytes) {
        bytes = version::set_exe_version(&bytes, &project.name, project.version())
            .map_err(|why| format!("cannot give `{}` the game's name: {why}", player.display()))?;
    }
    Ok(bytes)
}

/// What a build made, in the words `placewright build` prints: each asset that is
/// missing or whose file is not used, each union left a box, each output made and each
/// skipped, one a line.
pub fn report(built: &Built, written: &Written) -> Vec<String> {
    let mut lines = crate::asset_refs::assets::report(&built.assets);
    lines.extend(built.boxes.iter().cloned());
    for (path, what) in &written.made {
        lines.push(format!("made {}: {what}", path.display()));
    }
    for why in &written.skipped {
        lines.push(format!("skipped {why}"));
    }
    lines
}

/// Runs the developer's signing command on `exe`, in the project's folder: each
/// word with `{file}` replaced by the exe's path, or the path added at the end if no
/// word holds `{file}`.
pub fn sign(project: &Project, command: &[String], exe: &Path) -> Result<(), String> {
    let exe = std::path::absolute(exe).unwrap_or_else(|_| exe.to_owned());
    let file = exe.display().to_string();
    let mut words: Vec<String> = command
        .iter()
        .map(|word| word.replace("{file}", &file))
        .collect();
    if !command.iter().any(|word| word.contains("{file}")) {
        words.push(file);
    }
    let (program, args) = words.split_first().ok_or("the sign command is empty")?;
    let ran = std::process::Command::new(program)
        .args(args)
        .current_dir(project.folder())
        .output()
        .map_err(|error| format!("cannot run the sign command `{program}`: {error}"))?;
    if ran.status.success() {
        return Ok(());
    }
    Err(format!(
        "the sign command failed ({}): {}{}",
        ran.status,
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    ))
}

/// The client's join file: where the coordinator is, and the game key's public half
/// it must hold.
pub fn join_file(coordinator: &str, public: &str) -> String {
    format!(
        "# Where this game's client joins. Opened with no arguments, the client joins\n\
         # the coordinator here and trusts it only if it holds this game key.\n\
         coordinator = \"{coordinator}\"\n\
         game-key = \"{public}\"\n"
    )
}

/// The host, the port and whether it is plain HTTP, of a coordinator address
/// `http[s]://host[:port][/]`.
fn parts(address: &str) -> (String, u16, bool) {
    let plain = address.starts_with("http://");
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let rest = rest.trim_end_matches('/');
    // The project file's check lets through more than an address can be.
    let (host, port) = placewright_http1::split_authority(rest).unwrap_or((rest, None));
    let port = port.and_then(|port| port.parse().ok());
    (
        host.to_owned(),
        port.unwrap_or(if plain { 80 } else { 443 }),
        plain,
    )
}

/// The server output's settings for `placewright-server run`, made from the project:
/// the port and host the project's coordinator address gives, every interface for a
/// host elsewhere and this machine's own for a loopback address.
pub fn server_config(project: &Project, server: &Pack, browser: bool) -> String {
    let Joined {
        host,
        port,
        plain,
        here,
    } = joined(project);
    let all = every_address(here);
    let mut text = format!(
        "# The server of {}, build {}. `placewright-server` in this folder, double-clicked\n\
         # or run with no arguments, serves it as `run`. Paths are from this file's folder.\n\
         # A flag given to `run` replaces its field.\n\n",
        project.name, server.index.build
    );
    let _ = writeln!(
        text,
        "command = \"run\"              # what placewright-server does with no arguments"
    );
    let _ = writeln!(
        text,
        "pack = \"{SERVER_PACK}\"            # the server pack"
    );
    let _ = writeln!(
        text,
        "game-key = \"{KEY_FOLDER}\"           # the game key's folder: keep it private"
    );
    let _ = writeln!(
        text,
        "save = \"{}\"                 # the game's saved data and its players",
        saves_text(project)
    );
    let _ = writeln!(
        text,
        "listen = \"{all}:{port}\"       # the coordinator's address and port, TCP"
    );
    let host = format!("server-host = \"{host}\"   # the host players reach game servers by");
    game_server_settings(&mut text, port, here, &host);
    joining_settings(&mut text, project, plain, browser);
    text
}

/// The settings of the game servers a machine runs: the address and ports they
/// listen on, and the line `host` for where players reach them, or on this machine
/// alone, one to fill in.
fn game_server_settings(text: &mut String, port: u16, here: bool, host: &str) {
    let all = every_address(here);
    let host = if here {
        "# server-host = \"<host>\"     # the host players reach game servers by"
    } else {
        host
    };
    let _ = writeln!(
        text,
        "server-bind = \"{all}\"        # the address game servers listen on, UDP\n\
         # server-ports = \"{}-{}\"   # the game servers' UDP ports; the system chooses without\n\
         {host}\n\
         # secrets = \"secrets.toml\"  # what HttpService:GetSecret gives scripts to send, never to read\n\
         # text-filter = \"https://...\"  # your service, or a file of words, that filters what players \
         write; without it text is shown as written",
        port + 1,
        port + 20
    );
}

/// The settings of a machine players join at: how many a game server takes, the
/// servers kept, plain HTTP or a certificate, and the browser client's files.
fn joining_settings(text: &mut String, project: &Project, plain: bool, browser: bool) {
    let most = project.start_place().max_players;
    let _ = match project.places.len() {
        0 | 1 => writeln!(
            text,
            "max-players = {most}              # the most players one game server takes"
        ),
        _ => writeln!(
            text,
            "# max-players = {most}            # the most players one game server takes, of \
             every place; without it, what the project gives each"
        ),
    };
    let _ = writeln!(
        text,
        "keep-empty-servers = false\n\
         ready-server = false           # keep one game server started before anyone joins\n\
         # allow-origin = [\"https://play.example.com\"]   # pages elsewhere that may call the API"
    );
    let _ = if plain {
        writeln!(
            text,
            "plain-http = true              # for a proxy on this machine, or for development"
        )
    } else {
        writeln!(
            text,
            "# certificate = \"cert.pem\"      # a public authority's certificate, for browsers\n\
             # private-key = \"key.pem\""
        )
    };
    if browser {
        let _ = writeln!(
            text,
            "web-root = \"{WEB_FOLDER}\"               # the browser client's files"
        );
    }
}

/// The address to listen on for every machine, or for this one alone.
fn every_address(here: bool) -> &'static str {
    if here {
        "127.0.0.1"
    } else {
        "0.0.0.0"
    }
}

/// The server's saves folder as its settings write it.
fn saves_text(project: &Project) -> String {
    project.saves_folder().replace('\\', "/")
}

/// Where players join, as the server's configs are made from it.
struct Joined {
    host: String,
    port: u16,
    plain: bool,
    /// A loopback address: the game is served to this machine alone.
    here: bool,
}

fn joined(project: &Project) -> Joined {
    let (host, port, plain) = match &project.coordinator {
        Some(address) => parts(address),
        None => (
            "<host players reach this machine by>".to_owned(),
            DEFAULT_PORT,
            false,
        ),
    };
    let here = is_this_machine(&host);
    Joined {
        host,
        port,
        plain,
        here,
    }
}

/// Whether a host is this machine's own: `localhost`, `127.x` or `::1`.
fn is_this_machine(host: &str) -> bool {
    host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
            std::net::IpAddr::V4(ip) => ip.octets()[0] == 127,
            std::net::IpAddr::V6(ip) => ip == std::net::Ipv6Addr::LOCALHOST,
        })
}

/// The settings of `placewright-server coordinator` on the coordinator's machine of
/// a server for many machines: those of `run` without the game servers', which run
/// on the host machines. It makes the agents' secret in its save folder.
pub fn coordinator_config(project: &Project, server: &Pack, browser: bool) -> String {
    let Joined {
        port, plain, here, ..
    } = joined(project);
    let all = every_address(here);
    let saves = saves_text(project);
    let mut text = format!(
        "# The coordinator of {}, build {}. `placewright-server` in this folder, double-clicked\n\
         # or run with no arguments, serves it as `coordinator`; the game servers run on the\n\
         # host machines. Paths are from this file's folder. A flag given to `coordinator`\n\
         # replaces its field.\n\n",
        project.name, server.index.build
    );
    let lines = [
        "command = \"coordinator\"      # what placewright-server does with no arguments"
            .to_owned(),
        format!("pack = \"{SERVER_PACK}\"            # the server pack: the game's build"),
        format!("game-key = \"{KEY_FOLDER}\"           # the game key's folder: keep it private"),
        format!("save = \"{saves}\"                 # the players, and the agents' secret"),
        format!(
            "# agent-secret: made at the first start as {saves}/{AGENT_SECRET}; copy it to each \
             host machine by hand"
        ),
        format!("listen = \"{all}:{port}\"       # where players and host machines join, TCP"),
    ];
    for line in lines {
        let _ = writeln!(text, "{line}");
    }
    joining_settings(&mut text, project, plain, browser);
    text
}

/// The settings of `placewright-server agent` on each host machine of a server for
/// many machines: where the coordinator is, the copy of its agents' secret, and the
/// game servers'. The host players reach each machine by is that machine's own, so
/// it is left to fill in.
pub fn host_config(project: &Project, server: &Pack) -> String {
    let Joined { port, here, .. } = joined(project);
    let coordinator = project.hosts_join().unwrap_or_default();
    let saves = saves_text(project);
    let mut text = format!(
        "# A host machine of {}, build {}. `placewright-server` in this folder, double-clicked\n\
         # or run with no arguments, joins the coordinator as `agent` and runs the game\n\
         # servers it asks for. Paths are from this file's folder. A flag given to `agent`\n\
         # replaces its field.\n\n",
        project.name, server.index.build
    );
    let lines = [
        "command = \"agent\"            # what placewright-server does with no arguments"
            .to_owned(),
        format!("pack = \"{SERVER_PACK}\"            # the server pack"),
        format!(
            "game-key = \"{KEY_FOLDER}\"           # the game key's public half: the coordinator \
             must hold the key"
        ),
        format!("save = \"{saves}\"                 # the game's saved data on this machine"),
        format!("coordinator = \"{coordinator}\"   # where this machine joins the coordinator"),
        format!(
            "agent-secret = \"{AGENT_SECRET}\"   # a copy of the coordinator's \
             {saves}/{AGENT_SECRET}, put here by hand"
        ),
    ];
    for line in lines {
        let _ = writeln!(text, "{line}");
    }
    let fill_in =
        "# server-host = \"<this machine's host>\"   # fill in: the host or address players \
         reach this machine by";
    game_server_settings(&mut text, port, here, fill_in);
    let _ = writeln!(
        text,
        "# max-servers = 20             # the most game servers this machine runs at once; \
         by default one for each port"
    );
    let _ = writeln!(
        text,
        "# data-url = \"postgres://...\"  # a database every host shares, so players' data \
         follows them; or PLACEWRIGHT_DATA_URL"
    );
    let _ = writeln!(
        text,
        "# redis-url = \"redis://...\"  # a Redis server every host shares, so game servers \
         reach each other's messages and memory store; or PLACEWRIGHT_REDIS_URL"
    );
    text
}

/// How to start a server's folder, for each server runtime in it: by double-click or
/// with no arguments, which does what its server.toml's `command` says.
fn start_lines(programs: &Programs, command: &str) -> String {
    let mut text = String::new();
    for (platform, program) in programs {
        if program.is_none() {
            continue;
        }
        let file = format!("{SERVER}{}", if *platform == WINDOWS { ".exe" } else { "" });
        let file = packaged_name(platform, &file);
        if *platform == WINDOWS {
            let _ = writeln!(
                text,
                "On Windows, double-click {file}, or run it in a terminal in this\nfolder.\n"
            );
        } else {
            let _ = writeln!(
                text,
                "On Linux, run it in a terminal in this folder:\n\n\x20   ./{file}\n"
            );
        }
    }
    let says = if command == "agent" {
        "which coordinator it serves"
    } else {
        "where players join"
    };
    let _ = writeln!(
        text,
        "With no arguments it does what server.toml's `command` says, here\n\
         `placewright-server {command}`, with the settings in server.toml. Once it\n\
         serves it says {says}. Close its window or press Ctrl+C to stop it."
    );
    text
}

/// How to start the server's folder for one machine.
fn server_readme(project: &Project, build: &str, programs: &Programs) -> String {
    let Joined { port, here, .. } = joined(project);
    let reach = if here {
        format!(
            "As built, it serves this machine alone: listen and server-bind are 127.0.0.1.\n\
             To host for players on other machines, set listen to 0.0.0.0:{port}, server-bind\n\
             to 0.0.0.0, and server-host to the host or address players reach this machine by.\n"
        )
    } else {
        format!(
            "This machine lets in TCP to port {port}, for players joining, and UDP to the\n\
             game servers' ports: set server-ports in server.toml to the ones the firewall\n\
             lets in.\n"
        )
    };
    format!(
        "{name}: the server, build {build}\n\
         \n\
         {start}\n\
         server.toml holds its settings, one a line, each explained beside it: where it\n\
         listens, the game servers' addresses and ports, where saves are kept. A flag\n\
         given to `placewright-server run` replaces its field.\n\
         \n\
         {reach}\n\
         game-key/ holds the game key. game-key.pem, its private half, proves to players\n\
         that this server is the game's: keep it private, and never share it or this\n\
         folder's zip. The client is given game-key.pub alone.\n",
        name = project.name,
        start = start_lines(programs, "run"),
    )
}

/// How to start the coordinator's folder of a server for many machines.
fn coordinator_readme(project: &Project, build: &str, programs: &Programs) -> String {
    let Joined { port, .. } = joined(project);
    let saves = saves_text(project);
    format!(
        "{name}: the coordinator, build {build}\n\
         \n\
         Players join this machine, and their game servers run on the host machines.\n\
         \n\
         {start}\n\
         The first start makes the agents' secret, {saves}/{AGENT_SECRET}. Copy that file by\n\
         hand, as you would a password, into each host machine's folder, beside its\n\
         server.toml. It is never sent over the network. game-key/game-key.pem stays on\n\
         this machine: keep it private.\n\
         \n\
         This machine lets in TCP to port {port}.\n",
        name = project.name,
        start = start_lines(programs, "coordinator"),
    )
}

/// How to start a host machine's folder of a server for many machines.
fn host_readme(project: &Project, build: &str, programs: &Programs) -> String {
    let coordinator = project.hosts_join().unwrap_or_default();
    let saves = saves_text(project);
    format!(
        "{name}: a host machine, build {build}\n\
         \n\
         Copy this folder to each machine that runs the game's servers. Before the\n\
         first start on each:\n\
         \n\
         - copy {AGENT_SECRET} from the coordinator's {saves} folder into this folder;\n\
         - in server.toml, set server-host to the host or address players reach this\n\
         \x20 machine by, and server-ports to the UDP ports the firewall lets in.\n\
         \n\
         Then start it:\n\
         \n\
         {start}\n\
         It joins the coordinator at {coordinator} and runs the game servers it is\n\
         told to. This machine lets in UDP to its server-ports, and needs only to\n\
         reach the coordinator.\n",
        name = project.name,
        start = start_lines(programs, "agent"),
    )
}

/// Zips `folder` into `zip`, its files under `prefix`. A Linux program keeps its
/// mode, so it runs where the zip is unpacked. `what` says what the zip is.
fn zip_folder(
    folder: &Path,
    prefix: &str,
    zip: PathBuf,
    what: &str,
    effort: Effort,
    written: &mut Written,
) -> Result<(), String> {
    let bytes = zip::write(&zip::entries(folder, prefix)?, effort)?;
    disk::write(&zip, &bytes)?;
    written.made.push((zip, what.into()));
    Ok(())
}

/// Makes `folder` empty, so that nothing of an earlier build is left in it.
fn fresh_folder(folder: &Path) -> Result<(), String> {
    if folder.exists() {
        std::fs::remove_dir_all(folder)
            .map_err(|error| format!("cannot clear `{}`: {error}", folder.display()))?;
    }
    disk::make_folder(folder)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::copy(from, to).map(|_| ()).map_err(|error| {
        format!(
            "cannot copy `{}` to `{}`: {error}",
            from.display(),
            to.display()
        )
    })
}

fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    disk::make_folder(to)?;
    let failed = |error| disk::cannot_read(from, &error);
    for item in std::fs::read_dir(from).map_err(failed)? {
        let item = item.map_err(failed)?;
        let path = item.path();
        let target = to.join(item.file_name());
        if path.is_dir() {
            copy_folder(&path, &target)?;
        } else {
            copy(&path, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::parts;

    #[test]
    fn a_coordinator_address_gives_its_host_and_port() {
        assert_eq!(
            parts("https://play.example.com:50000"),
            ("play.example.com".into(), 50000, false)
        );
        assert_eq!(
            parts("https://play.example.com/"),
            ("play.example.com".into(), 443, false)
        );
        assert_eq!(
            parts("http://127.0.0.1:8080"),
            ("127.0.0.1".into(), 8080, true)
        );
        assert_eq!(parts("https://[::1]:9"), ("::1".into(), 9, false));
    }
}
