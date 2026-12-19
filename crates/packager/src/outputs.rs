//! The outputs: what a developer hands to players and to hosts, made from a build's
//! packs and the prebuilt runtimes, which are the same for every game and are never
//! changed but for a copy renamed and given the game's name, version and icon, and,
//! on request, a pack attached to one.
//!
//! ```text
//! <out>/<Game>/<Game>.exe        the player, renamed       (single player)
//! <out>/<Game>/<Game>.pwpack     both sides' pack
//! <out>/<Game>.zip               that folder, zipped
//! <out>/client/<Game>.exe        the player, renamed       (client)
//! <out>/client/<Game>.pwpack     the client pack
//! <out>/client/join.toml         where to join, and the game key's public half
//! <out>/<Game> client.zip        that folder, zipped, as <Game>/
//! <out>/server/placewright-server.exe, placewright-server   (server, per platform)
//! <out>/server/server.toml       the `run` command's settings
//! <out>/server/server-pack/      the server pack
//! <out>/server/game-key/         the game key, both halves
//! <out>/server/web/              the browser client's files and its pack (browser)
//! <out>/<Game> server.zip        that folder, zipped, as <Game> server/
//! ```

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use placewright_http::{GameKey, PRIVATE_FILE, PUBLIC_FILE};
use placewright_pack::Pack;

use crate::build::Built;
use crate::icon;
use crate::project::{Project, CLIENT_NEEDS_COORDINATOR};
use crate::version;
use crate::zip;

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
    let player = runtimes.program(WINDOWS, PLAYER);
    let missing = |what: &str, platform: &str, program: &str| {
        format!(
            "{what}: there is no {program} runtime for {platform} in `{}`",
            runtimes.folder.join(platform).display()
        )
    };
    make_folder(out)?;

    if outputs.standalone {
        match &player {
            None => written
                .skipped
                .push(missing("the single-player game", WINDOWS, PLAYER)),
            Some(player) => standalone(project, built, player, out, &mut written)?,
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
        match &player {
            None => written.skipped.push(missing("the client", WINDOWS, PLAYER)),
            Some(player) => {
                let folder = out.join("client");
                fresh_folder(&folder)?;
                let exe = folder.join(format!("{name}.exe"));
                write_file(&exe, &player_exe(project, player, built)?)?;
                let pack = folder.join(format!("{name}.{}", placewright_assets::BUNDLE_EXTENSION));
                placewright_assets::write_bundle(&built.client, &pack)?;
                let public = key.as_ref().map(|(key, _)| key.public().to_string());
                let join = join_file(coordinator, public.as_deref().unwrap_or_default());
                write_file(&folder.join(JOIN_FILE), join.as_bytes())?;
                written.made.push((
                    folder.clone(),
                    format!("the client, build {}", built.client.index.build),
                ));
                let zip = out.join(format!("{name} client.zip"));
                zip_folder(&folder, name, &zip)?;
                written
                    .made
                    .push((zip, "the client's folder, zipped, for players".into()));
            }
        }
    }

    if outputs.server {
        let programs: Vec<(&str, Option<PathBuf>)> = [WINDOWS, LINUX]
            .into_iter()
            .map(|platform| (platform, runtimes.program(platform, SERVER)))
            .collect();
        if programs.iter().all(|(_, program)| program.is_none()) {
            written.skipped.push(format!(
                "the server: there is no {SERVER} runtime for {WINDOWS} or {LINUX} in `{}`",
                runtimes.folder.display()
            ));
            if outputs.browser {
                written
                    .skipped
                    .push("the browser client: it is served by the server output".into());
            }
            return Ok(written);
        }
        let folder = out.join("server");
        fresh_folder(&folder)?;
        for (platform, program) in &programs {
            match program {
                Some(program) => {
                    let file = program.file_name().unwrap_or_default();
                    copy(program, &folder.join(file))?;
                }
                None => written
                    .skipped
                    .push(missing("the server", platform, SERVER)),
            }
        }
        placewright_assets::write_folder(&built.server, &folder.join(SERVER_PACK))?;
        if let Some((_, from)) = &key {
            let to = folder.join(KEY_FOLDER);
            make_folder(&to)?;
            for file in [PRIVATE_FILE, PUBLIC_FILE] {
                copy(&from.join(file), &to.join(file))?;
            }
        }
        let mut browser = false;
        if outputs.browser {
            match runtimes.web() {
                None => written.skipped.push(format!(
                    "the browser client: there are no browser client files in `{}`",
                    runtimes.folder.join(WEB).display()
                )),
                Some(web) => {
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
                    browser = true;
                }
            }
        }
        let config = server_config(project, &built.server, browser);
        write_file(&folder.join(SERVER_CONFIG), config.as_bytes())?;
        written.made.push((
            folder.clone(),
            format!("the server, build {}", built.server.index.build),
        ));
        let zip = out.join(format!("{name} server.zip"));
        zip_folder(&folder, &format!("{name} server"), &zip)?;
        written.made.push((
            zip,
            "the server's folder, zipped, for the host: it holds the game key".into(),
        ));
    }
    Ok(written)
}

/// The single-player game: the player renamed with the pack beside it and the
/// folder zipped, or, if the project asks, the pack attached to it and the
/// developer's signing command run on it.
fn standalone(
    project: &Project,
    built: &Built,
    player: &Path,
    out: &Path,
    written: &mut Written,
) -> Result<(), String> {
    let name = &project.name;
    let folder = out.join(name);
    fresh_folder(&folder)?;
    let exe = folder.join(format!("{name}.exe"));
    let build = &built.game.index.build;
    if project.outputs.attach {
        let mut bytes = player_exe(project, player, built)?;
        bytes.extend_from_slice(&built.game.bundle());
        write_file(&exe, &bytes)?;
        written.made.push((
            exe.clone(),
            format!("the single-player game, its pack attached, build {build}"),
        ));
        if let Some(command) = &project.sign {
            sign(project, command, &exe)?;
            written
                .made
                .push((exe, "signed by the project's sign command".into()));
        }
        return Ok(());
    }
    write_file(&exe, &player_exe(project, player, built)?)?;
    let pack = folder.join(format!("{name}.{}", placewright_assets::BUNDLE_EXTENSION));
    placewright_assets::write_bundle(&built.game, &pack)?;
    written.made.push((
        folder.clone(),
        format!("the single-player game, build {build}"),
    ));
    let zip = out.join(format!("{name}.zip"));
    zip_folder(&folder, name, &zip)?;
    written
        .made
        .push((zip, "the single-player game's folder, zipped".into()));
    Ok(())
}

/// The player runtime's bytes as a game's exe holds them: with the game's icon, if
/// it has one, and version information naming the game. A runtime that is not a
/// Windows exe, as the tests' few bytes, is kept as it is, unless there is an icon
/// to give it, which it cannot take.
fn player_exe(project: &Project, player: &Path, built: &Built) -> Result<Vec<u8>, String> {
    let mut bytes = std::fs::read(player)
        .map_err(|error| format!("cannot read `{}`: {error}", player.display()))?;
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

/// What a build made, in the words `placewright build` prints: each reference
/// nothing stands for, each output made and each skipped, one a line.
pub fn report(built: &Built, written: &Written) -> Vec<String> {
    let mut lines = Vec::new();
    for place in &built.places {
        for reference in place.unresolved() {
            lines.push(format!(
                "unresolved: {} (used by {}): nothing in the pack stands for it",
                reference.reference,
                reference.used_by.join(", ")
            ));
        }
    }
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
    let (host, port) = match rest.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((host, after)) => (host, after.strip_prefix(':').and_then(|p| p.parse().ok())),
        None => match rest.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().ok()),
            None => (rest, None),
        },
    };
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
    let (host, port, plain) = match &project.coordinator {
        Some(address) => parts(address),
        None => (
            "<host players reach this machine by>".to_owned(),
            DEFAULT_PORT,
            false,
        ),
    };
    // A loopback address: the game is served to this machine alone.
    let here = host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok_and(|ip| match ip {
            std::net::IpAddr::V4(ip) => ip.octets()[0] == 127,
            std::net::IpAddr::V6(ip) => ip == std::net::Ipv6Addr::LOCALHOST,
        });
    let all = if here { "127.0.0.1" } else { "0.0.0.0" };
    let mut text = format!(
        "# The server of {}, build {}. `placewright-server run` in this folder serves it.\n\
         # Paths are from this file's folder. A flag given to `run` replaces its field.\n\n",
        project.name, server.index.build
    );
    let most = project.start_place().max_players;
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
        project.saves_folder().replace('\\', "/")
    );
    let _ = writeln!(
        text,
        "listen = \"{all}:{port}\"       # the coordinator's address and port, TCP"
    );
    let _ = writeln!(
        text,
        "server-bind = \"{all}\"        # the address game servers listen on, UDP"
    );
    let _ = writeln!(
        text,
        "# server-ports = \"{}-{}\"   # the game servers' UDP ports; the system chooses without",
        port + 1,
        port + 20
    );
    if here {
        let _ = writeln!(
            text,
            "# server-host = \"<host>\"     # the host players reach game servers by"
        );
    } else {
        let _ = writeln!(
            text,
            "server-host = \"{host}\"   # the host players reach game servers by"
        );
    }
    let _ = writeln!(
        text,
        "max-players = {most}              # the most players one game server takes"
    );
    let _ = writeln!(text, "keep-empty-servers = false");
    let _ = writeln!(
        text,
        "ready-server = false           # keep one game server started before anyone joins"
    );
    let _ = writeln!(
        text,
        "# allow-origin = [\"https://play.example.com\"]   # pages elsewhere that may call the API"
    );
    if plain {
        let _ = writeln!(
            text,
            "plain-http = true              # for a proxy on this machine, or for development"
        );
    } else {
        let _ = writeln!(
            text,
            "# certificate = \"cert.pem\"      # a public authority's certificate, for browsers"
        );
        let _ = writeln!(text, "# private-key = \"key.pem\"");
    }
    if browser {
        let _ = writeln!(
            text,
            "web-root = \"{WEB_FOLDER}\"               # the browser client's files"
        );
    }
    text
}

/// Zips `folder` into `zip`, its files under `prefix`. A Linux program keeps its
/// mode, so it runs where the zip is unpacked.
fn zip_folder(folder: &Path, prefix: &str, zip: &Path) -> Result<(), String> {
    let bytes = zip::write(&zip::entries(folder, prefix)?)?;
    write_file(zip, &bytes)
}

fn make_folder(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("cannot make `{}`: {error}", folder.display()))
}

/// Makes `folder` empty, so that nothing of an earlier build is left in it.
fn fresh_folder(folder: &Path) -> Result<(), String> {
    if folder.exists() {
        std::fs::remove_dir_all(folder)
            .map_err(|error| format!("cannot clear `{}`: {error}", folder.display()))?;
    }
    make_folder(folder)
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
    make_folder(to)?;
    let read = std::fs::read_dir(from)
        .map_err(|error| format!("cannot read `{}`: {error}", from.display()))?;
    for item in read {
        let item = item.map_err(|error| format!("cannot read `{}`: {error}", from.display()))?;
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

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes)
        .map_err(|error| format!("cannot write `{}`: {error}", path.display()))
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
