//! The outputs: what a developer hands to players and to hosts, made from a build's
//! packs and the prebuilt runtimes, which are the same for every game and are never
//! changed but for a copy renamed and given the game's name, version and icon, and,
//! on request, a pack attached to one.
//!
//! ```text
//! <out>/single-player/windows/<Game>.exe     the player, renamed  (single player)
//! <out>/single-player/windows/<Game>.pwpack  both sides' pack
//! <out>/<Game>-single-player-windows.zip    that folder, zipped, as <Game>/
//! <out>/single-player/linux/<Game>-linux     the Linux player, both sides' pack attached
//! <out>/<Game>-single-player-linux.zip      that folder, zipped, as <Game>/
//! <out>/client/<Game>.exe        the player, renamed       (client)
//! <out>/client/<Game>.pwpack     the client pack
//! <out>/client/<Game>-linux      the Linux player, the client pack attached
//! <out>/client/join.toml         where to join, and the game key's public half
//! <out>/<Game>-client.zip        that folder, zipped, as <Game>/
//! <out>/android/<Game>-single-player.apk, .aab   the Android player with both sides' pack
//! <out>/android/<Game>-client.apk, .aab          with the client pack and join.toml
//! <out>/server/placewright-server.exe, placewright-server-linux   (server, per platform)
//! <out>/server/server.toml       the `run` command's settings, and the command
//! <out>/server/payments.toml     how players pay, for a game that takes payments
//! <out>/server/README.txt        how to start it
//! <out>/server/server-pack/      the server pack
//! <out>/server/game-key/         the game key, both halves
//! <out>/server/privacy-policy.html   the game's privacy policy, if it has one
//! <out>/server/web/              the browser client's files and its pack (browser)
//! <out>/<Game>-server.zip        that folder, zipped, as <Game>-server/
//! ```
//!
//! `<Game>` is the game's [name in files](Project::file_name), in which no space is left.
//!
//! Every folder with one of our programs in it, and `web`, also holds
//! `THIRD-PARTY-NOTICES.txt`: the licences of what the programs are made with, which ask
//! to go wherever the programs do.
//!
//! A server for many machines is two folders in place of `server/`'s files: what
//! the coordinator's machine is given and what each host machine is.
//!
//! ```text
//! <out>/server/coordinator/      the executables, server.toml for `coordinator`,
//!                                the server pack, both halves of the game key, web/
//! <out>/server/host/             the executables, server.toml for `agent`, the
//!                                server pack, the game key's public half alone
//! <out>/<Game>-coordinator.zip   the first, zipped, as <Game>-coordinator/
//! <out>/<Game>-host.zip          the second, zipped, as <Game>-host/
//! ```

mod android;

pub use android::{bundles, parcel};

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use placewright_assets::disk;
use placewright_http::{GameKey, PRIVATE_FILE, PUBLIC_FILE};
use placewright_pack::image::Effort;
use placewright_pack::{Logins, Pack};
use placewright_payments::{Till, Use};

use crate::bake::Baked;
use crate::build::Built;
use crate::project::{Hosting, Paid, Project, AGENTS_NEED_COORDINATOR, CLIENT_NEEDS_COORDINATOR};
use crate::shipping::icon;
use crate::shipping::version;
use crate::shipping::zip;

/// The runtimes for Windows on x86-64, under the runtimes folder.
pub const WINDOWS: &str = "windows-x86_64";
/// The runtimes for Linux on x86-64.
pub const LINUX: &str = "linux-x86_64";
/// The runtime for Android, and the folder of the outputs for it. The file in the first is
/// the template that `scripts/android-template.py` makes.
pub const ANDROID: &str = "android";
pub const ANDROID_PLAYER: &str = "placewright-player.zip";
/// The browser client's files: what `scripts/build-web.sh` writes.
pub const WEB: &str = "web";
/// The file in the runtimes folder that holds the build id they were built as.
pub const BUILD_FILE: &str = "build";
/// The licences of what the runtimes are made with, in the runtimes folder and beside
/// each program in the outputs: what `scripts/notices.py` writes.
pub const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";
/// The player's runtime, the server's, without `.exe`.
pub const PLAYER: &str = "placewright-player";
pub const SERVER: &str = "placewright-server";
/// The player that `dev` runs a game with, which has the inspector. It is for the machine the
/// game is made on, and is in no output.
pub const DEV_PLAYER: &str = "placewright-dev-player";
/// What a Linux runtime's name ends with in the outputs, so that it is told from the
/// Windows one beside it: `placewright-server-linux`, `<Game>-linux`.
pub const LINUX_SUFFIX: &str = "-linux";
/// The single-player game's folder in the outputs. Its zip holds it under the
/// game's name, as a player is given it.
pub const STANDALONE_FOLDER: &str = "single-player";
/// Each platform's folder in it, which its zip is named for too.
pub const WINDOWS_FOLDER: &str = "windows";
pub const LINUX_FOLDER: &str = "linux";

/// The client output's file of where to join, beside the exe.
pub const JOIN_FILE: &str = "join.toml";
/// The server output's settings for `run`.
pub const SERVER_CONFIG: &str = "server.toml";
/// The server output's payment provider with its settings, for the machines that take
/// players' payments and no other: no client's output has it.
pub const PAYMENTS_FILE: &str = "payments.toml";
/// The server output's pack folder, and its game key's.
pub const SERVER_PACK: &str = "server-pack";
pub const KEY_FOLDER: &str = "game-key";
/// The game's privacy policy in the server output, which `privacy-policy` names.
pub const POLICY_FILE: &str = "privacy-policy.html";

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
/// with `placewright-player` and `placewright-server`, `android` with the player's template,
/// `web` with the browser client's files, and `build`, the build id they are.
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
        if self.android().is_file() {
            found.push(format!("{ANDROID}/{ANDROID_PLAYER}"));
        }
        (found, self.web().is_some())
    }

    /// Where the template of the Android player is, if it is there.
    fn android(&self) -> PathBuf {
        self.folder.join(ANDROID).join(ANDROID_PLAYER)
    }

    /// The player that runs on this machine, if it is there.
    pub fn player(&self) -> Option<PathBuf> {
        let here = if cfg!(windows) { WINDOWS } else { LINUX };
        self.program(here, PLAYER)
    }

    /// The player with the inspector that runs on this machine, if it is there.
    pub fn dev_player(&self) -> Option<PathBuf> {
        let here = if cfg!(windows) { WINDOWS } else { LINUX };
        self.program(here, DEV_PLAYER)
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
            let platforms: Vec<&str> = programs.iter().map(|(platform, _)| *platform).collect();
            skipped.push(format!(
                "{what}: there is no {name} runtime for {} in `{}`",
                platforms.join(" or "),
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

    /// Puts the licences of what the runtimes are made with in an output's folder, if
    /// the runtimes have them.
    fn notices(&self, folder: &Path) -> Result<(), String> {
        let from = self.folder.join(NOTICES);
        if from.is_file() {
            copy(&from, &folder.join(NOTICES))?;
        }
        Ok(())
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

/// What writing the outputs is doing.
#[derive(Clone, Copy, Debug)]
pub struct Writing<'a> {
    /// The output begun or the file being zipped, in words.
    pub what: &'a str,
    /// How much of the outputs is made, from 0 to 1: the zips and the files for Android,
    /// which take nearly all of the time, each counted as much, and a zip by its bytes.
    pub done: f32,
}

/// Says what writing the outputs is doing, with how many of its files that take long, the
/// zips and those for Android, are made.
struct Teller<'a> {
    say: &'a mut dyn FnMut(Writing<'_>),
    files: usize,
    made: usize,
}

impl Teller<'_> {
    /// `of_file` is how much of the file being made is done.
    fn say(&mut self, what: &str, of_file: f32) {
        let done = (self.made as f32 + of_file) / self.files.max(1) as f32;
        let done = done.min(1.0);
        (self.say)(Writing { what, done });
    }
}

/// How many zips and files for Android the outputs a project asks for have, if none is
/// skipped.
fn long_files(project: &Project) -> usize {
    let outputs = project.outputs;
    let games = [outputs.standalone_windows, outputs.standalone_linux];
    let games = games.into_iter().filter(|made| *made).count();
    let server = match project.hosting {
        Hosting::Run => 1,
        Hosting::Agents => 2,
    };
    usize::from(outputs.standalone && !outputs.attach) * games
        + usize::from(outputs.for_computers().1)
        + usize::from(outputs.server) * server
        + android::files(&outputs)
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
    write_with(project, built, runtimes, out, &mut |_| {})
}

/// [`write`], saying each output as it is begun and each file as it is zipped: the zips
/// of a large game take a while.
pub fn write_with(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    out: &Path,
    say: &mut dyn FnMut(Writing<'_>),
) -> Result<Written, String> {
    let mut written = write_outputs(project, built, runtimes, out, say)?;
    if !written.made.is_empty() && !runtimes.folder.join(NOTICES).is_file() {
        written.skipped.push(format!(
            "{NOTICES}: there is none in `{}`, and a game given to others must have it. Fill \
             the folder again with scripts/fill-runtimes.sh",
            runtimes.folder.display()
        ));
    }
    Ok(written)
}

fn write_outputs(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    out: &Path,
    say: &mut dyn FnMut(Writing<'_>),
) -> Result<Written, String> {
    let mut written = Written::default();
    let sold = crate::purchases::of_project(&built.places);
    let cannot = crate::purchases::missing(project, &sold).into_iter();
    written.skipped = cannot.map(|why| format!("purchases: {why}")).collect();
    let outputs = project.outputs;
    let say = &mut Teller {
        say,
        files: long_files(project),
        made: 0,
    };
    let name = &project.file_name();
    let players = runtimes.programs(PLAYER);
    disk::make_folder(out)?;

    let (alone, client) = outputs.for_computers();

    if alone {
        let what = "the single-player game";
        let players = asked(
            &players,
            outputs.standalone_windows,
            outputs.standalone_linux,
        );
        if runtimes.any(&players, PLAYER, what, &mut written.skipped) {
            say.say(&format!("making {what}"), 0.0);
            standalone(project, built, runtimes, &players, out, &mut written, say)?;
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

    let join = match (&project.coordinator, &key) {
        (Some(coordinator), Some((key, _))) => {
            let public = key.public().to_string();
            join_file(coordinator, &public, project.locked_down)
        }
        (None, _) if outputs.client => {
            return Err(format!(
                "{}: {CLIENT_NEEDS_COORDINATOR}",
                project.path.display()
            ))
        }
        _ => String::new(),
    };

    if client {
        let players = asked(&players, outputs.client_windows, outputs.client_linux);
        if runtimes.any(&players, PLAYER, "the client", &mut written.skipped) {
            say.say("making the client", 0.0);
            let folder = out.join("client");
            fresh_folder(&folder)?;
            runtimes.notices(&folder)?;
            for (platform, player) in &players {
                if let Some(player) = player {
                    game_program(
                        project,
                        built,
                        platform,
                        player,
                        &built.client,
                        false,
                        &folder,
                    )?;
                }
            }
            disk::write(folder.join(JOIN_FILE), join.as_bytes())?;
            written.made.push((
                folder.clone(),
                format!("the client, build {}", built.client.index.build),
            ));
            let zip = out.join(format!("{name}-client.zip"));
            let what = "the client's folder, zipped, for players";
            zip_folder(&folder, name, zip, what, built.effort, &mut written, say)?;
        }
    }

    android::write(project, built, runtimes, &join, out, &mut written, say)?;

    if outputs.server {
        let programs = runtimes.programs(SERVER);
        let programs = asked(&programs, outputs.server_windows, outputs.server_linux);
        if !runtimes.any(&programs, SERVER, "the server", &mut written.skipped) {
            if outputs.browser {
                written
                    .skipped
                    .push("the browser client: it is served by the server output".into());
            }
            return Ok(written);
        }
        say.say("making the server", 0.0);
        let key = key.as_ref().map(|(_, from)| from.as_path());
        match project.hosting {
            Hosting::Run => run_folder(
                project,
                built,
                runtimes,
                &programs,
                key,
                out,
                &mut written,
                say,
            )?,
            Hosting::Agents => agents_folders(
                project,
                built,
                runtimes,
                &programs,
                key,
                out,
                &mut written,
                say,
            )?,
        }
    }
    Ok(written)
}

/// A runtime's program for each platform, `None` where it is not there.
type Programs<'a> = [(&'a str, Option<PathBuf>)];

/// Those of the platforms the project asks an output for.
fn asked<'a>(
    programs: &Programs<'a>,
    windows: bool,
    linux: bool,
) -> Vec<(&'a str, Option<PathBuf>)> {
    let wanted = |platform: &str| if platform == WINDOWS { windows } else { linux };
    let programs = programs.iter().filter(|(platform, _)| wanted(platform));
    programs.cloned().collect()
}

/// A server's folder, emptied: each server runtime present, the server pack, and
/// the game key's halves named.
fn server_folder(
    folder: &Path,
    runtimes: &Runtimes,
    programs: &Programs,
    built: &Built,
    key: Option<&Path>,
    halves: &[&str],
) -> Result<(), String> {
    fresh_folder(folder)?;
    runtimes.notices(folder)?;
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

/// The settings of a server's folder and its readme.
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

/// Gives the browser client's page the game's name as its title, which the browser's tab
/// shows, and the page itself while it loads and where players log in.
fn name_page(page: &Path, name: &str) -> Result<(), String> {
    let failed = |error| format!("cannot name the page `{}`: {error}", page.display());
    let text = std::fs::read_to_string(page).map_err(failed)?;
    std::fs::write(page, titled(&text, name)).map_err(failed)
}

/// A page with this name as its title, in place of the engine's.
fn titled(page: &str, name: &str) -> String {
    let name = name.replace('&', "&amp;").replace('<', "&lt;");
    page.replacen(
        "<title>PlaceWright</title>",
        &format!("<title>{name}</title>"),
        1,
    )
}

/// The project's privacy policy, if it has one.
fn policy(project: &Project) -> Option<PathBuf> {
    let path = crate::store_page::policy::path(&project.store_folder());
    path.is_file().then_some(path)
}

/// Puts the privacy policy in a server's folder, to be read there by everybody.
fn policy_file(project: &Project, folder: &Path) -> Result<(), String> {
    match policy(project) {
        Some(path) => copy(&path, &folder.join(POLICY_FILE)),
        None => Ok(()),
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
    name_page(&to.join("index.html"), &project.name)?;
    runtimes.notices(&to)?;
    placewright_assets::write_folder(built.browser(), &to.join(WEB_PACK))?;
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
#[allow(clippy::too_many_arguments)]
fn run_folder(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    programs: &Programs,
    key: Option<&Path>,
    out: &Path,
    written: &mut Written,
    say: &mut Teller<'_>,
) -> Result<(), String> {
    let name = &project.file_name();
    let folder = out.join("server");
    server_folder(
        &folder,
        runtimes,
        programs,
        built,
        key,
        &[PRIVATE_FILE, PUBLIC_FILE],
    )?;
    policy_file(project, &folder)?;
    let browser = browser_files(project, built, runtimes, &folder, written)?;
    let config = server_config(project, &built.server, browser);
    let build = &built.server.index.build;
    let readme = server_readme(project, build, programs);
    settings_and_readme(&folder, &config, &readme)?;
    payments_file(project, &folder)?;
    written
        .made
        .push((folder.clone(), format!("the server, build {build}")));
    let prefix = format!("{name}-server");
    let zip = out.join(format!("{prefix}.zip"));
    let what = "the server's folder, zipped, for the host: it holds the game key";
    zip_folder(&folder, &prefix, zip, what, built.effort, written, say)
}

/// The server for many machines: a folder for the coordinator's machine, which runs
/// `placewright-server coordinator`, and one for each host machine, which runs
/// `placewright-server agent`, holding the game key's public half alone.
#[allow(clippy::too_many_arguments)]
fn agents_folders(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    programs: &Programs,
    key: Option<&Path>,
    out: &Path,
    written: &mut Written,
    say: &mut Teller<'_>,
) -> Result<(), String> {
    if project.coordinator.is_none() {
        return Err(format!(
            "{}: {AGENTS_NEED_COORDINATOR}",
            project.path.display()
        ));
    }
    let name = &project.file_name();
    let build = &built.server.index.build;
    let root = out.join("server");
    fresh_folder(&root)?;

    let folder = root.join(COORDINATOR_FOLDER);
    server_folder(
        &folder,
        runtimes,
        programs,
        built,
        key,
        &[PRIVATE_FILE, PUBLIC_FILE],
    )?;
    policy_file(project, &folder)?;
    let browser = browser_files(project, built, runtimes, &folder, written)?;
    let config = coordinator_config(project, &built.server, browser);
    let readme = coordinator_readme(project, build, programs);
    settings_and_readme(&folder, &config, &readme)?;
    written.made.push((
        folder.clone(),
        format!("the coordinator, for its machine, build {build}"),
    ));
    let prefix = format!("{name}-coordinator");
    let zip = out.join(format!("{prefix}.zip"));
    let what = "the coordinator's folder, zipped, for its machine: it holds the game key";
    zip_folder(&folder, &prefix, zip, what, built.effort, written, say)?;

    let folder = root.join(HOST_FOLDER);
    server_folder(&folder, runtimes, programs, built, key, &[PUBLIC_FILE])?;
    let config = host_config(project, &built.server);
    let readme = host_readme(project, build, programs);
    settings_and_readme(&folder, &config, &readme)?;
    payments_file(project, &folder)?;
    written.made.push((
        folder.clone(),
        format!("the host, for each machine that runs game servers, build {build}"),
    ));
    let prefix = format!("{name}-host");
    let zip = out.join(format!("{prefix}.zip"));
    let what = "the host's folder, zipped, for each host machine: the game key's public half alone";
    zip_folder(&folder, &prefix, zip, what, built.effort, written, say)
}

/// The single-player game: a folder for each platform's player, renamed, with its
/// pack, and each folder zipped, or, if the project asks, the pack attached to the
/// Windows one too, no zip, and the developer's signing command run on that exe.
fn standalone(
    project: &Project,
    built: &Built,
    runtimes: &Runtimes,
    players: &Programs,
    out: &Path,
    written: &mut Written,
    say: &mut Teller<'_>,
) -> Result<(), String> {
    let name = &project.file_name();
    let root = out.join(STANDALONE_FOLDER);
    fresh_folder(&root)?;
    let build = &built.game.index.build;
    let attach = project.outputs.attach;
    for (platform, player) in players {
        let Some(player) = player else { continue };
        let (short, shown) = match *platform {
            WINDOWS => (WINDOWS_FOLDER, "Windows"),
            _ => (LINUX_FOLDER, "Linux"),
        };
        let folder = root.join(short);
        disk::make_folder(&folder)?;
        runtimes.notices(&folder)?;
        let program = game_program(
            project,
            built,
            platform,
            player,
            &built.game,
            attach,
            &folder,
        )?;
        if attach {
            written.made.push((
                program.clone(),
                format!("the single-player game for {shown}, its pack attached, build {build}"),
            ));
            if let (WINDOWS, Some(command)) = (*platform, &project.sign) {
                sign(project, command, &program)?;
                written
                    .made
                    .push((program, "signed by the project's sign command".into()));
            }
            continue;
        }
        written.made.push((
            folder.clone(),
            format!("the single-player game for {shown}, build {build}"),
        ));
        let zip = out.join(format!("{name}-{STANDALONE_FOLDER}-{short}.zip"));
        let what = format!("the single-player game's folder for {shown}, zipped");
        zip_folder(&folder, name, zip, &what, built.effort, written, say)?;
    }
    Ok(())
}

/// A platform's player, renamed for the game, in `folder`, with `pack`; gives its
/// path. The Windows one has the pack beside it, or attached to it with `attach`. The
/// Linux one always has it attached: a player looks for a pack under its own name,
/// which `-linux` makes another than the Windows one's.
fn game_program(
    project: &Project,
    built: &Built,
    platform: &str,
    player: &Path,
    pack: &Pack,
    attach: bool,
    folder: &Path,
) -> Result<PathBuf, String> {
    let name = &project.file_name();
    let windows = platform == WINDOWS;
    let (file, bytes) = if windows {
        (format!("{name}.exe"), player_exe(project, player, built)?)
    } else {
        (packaged_name(platform, name), disk::read(player)?)
    };
    let attached = attach || !windows;
    if !attached {
        let beside = format!("{name}.{}", placewright_assets::BUNDLE_EXTENSION);
        placewright_assets::write_bundle(pack, &folder.join(beside))?;
    }
    let program = folder.join(file);
    disk::write_with(&program, |out| {
        out.write_all(&bytes)?;
        match attached {
            true => pack.write_bundle(out),
            false => Ok(()),
        }
    })?;
    if !windows {
        make_runnable(&program)?;
    }
    Ok(program)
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
    let warnings = built.warnings.iter();
    lines.extend(warnings.map(|warning| format!("warning: {warning}")));
    let Baked {
        images,
        meshes,
        hulls,
        sounds,
    } = built.baked;
    if built.baked != Baked::default() {
        lines.push(format!(
            "ready to load: {images} images, {meshes} meshes to draw and {hulls} to collide as"
        ));
    }
    if sounds > 0 {
        lines.push(format!("made smaller: {sounds} sounds"));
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
/// it must hold, or, unless `locked_down`, have a public certificate instead of.
pub fn join_file(coordinator: &str, public: &str, locked_down: bool) -> String {
    let trusted = if locked_down {
        "it holds this game\n# key: the game is locked down, so no certificate will do instead."
    } else {
        "it holds this game\n# key, or has a public authority's certificate for its domain name."
    };
    let locked = if locked_down {
        "locked-down = true\n"
    } else {
        ""
    };
    format!(
        "# Where this game's client joins. Opened with no arguments, the client joins\n\
         # the coordinator here and trusts it only if {trusted}\n\
         coordinator = \"{coordinator}\"\n\
         game-key = \"{public}\"\n{locked}"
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
    payments_setting(&mut text, project);
    joining_settings(&mut text, project, plain, browser);
    text
}

/// The providers of a game played on servers of which the project says all that is no secret.
/// One that serves no output made, and is not told all it needs, is left out: the others sell
/// without it.
fn hosted(project: &Project) -> Vec<&Paid> {
    let purchases = &project.purchases;
    let ready = |paid: &&Paid| {
        let missing = paid.missing_fields(&[Use::Hosted]);
        let uses = purchases.uses_of(paid.provider(), &project.outputs);
        missing.is_empty()
            || (uses.contains(&Use::Hosted) && missing.iter().all(|field| field.secret))
    };
    let all = purchases.through().iter();
    all.filter(ready).collect()
}

/// Those providers with their settings; `None` while there is none.
fn till(project: &Project) -> Option<Till> {
    let each = hosted(project).into_iter();
    let each: Vec<_> = each
        .map(|paid| (paid.provider(), paid.settings.0.clone()))
        .collect();
    (!each.is_empty()).then(|| Till::new(each))
}

/// The line that names the file of how players pay, which is one to turn on while a secret
/// is still to be given.
fn payments_setting(text: &mut String, project: &Project) {
    let each = hosted(project);
    let is_whole = |paid: &&Paid| paid.missing_fields(&[Use::Hosted]).is_empty();
    let is_on = !each.is_empty() && each.iter().all(is_whole);
    let off = if is_on { "" } else { "# " };
    let _ = writeln!(
        text,
        "{off}payments = \"{PAYMENTS_FILE}\"   # how players pay for what the game sells"
    );
}

/// How players pay, in the folder of a machine that runs game servers: it holds the
/// provider's secret, so no other folder has it.
fn payments_file(project: &Project, folder: &Path) -> Result<(), String> {
    let Some(till) = till(project) else {
        return Ok(());
    };
    let text = format!(
        "# How players pay: the providers and their settings. server.toml's `payments` names it.\n\
         # A secret in it is for this machine alone: keep it private.\n\n{}",
        till.write()
    );
    let path = folder.join(PAYMENTS_FILE);
    // The folder was made empty, so there is none yet.
    placewright_native::files::write_secret(&path, text.as_bytes())
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// What a readme says of [`PAYMENTS_FILE`], if the folder has it.
fn payments_words(project: &Project) -> String {
    let Some(till) = till(project) else {
        return String::new();
    };
    format!(
        "\n{PAYMENTS_FILE} holds your {} settings, with their secret: keep it private too. The\n\
         game servers reach {} themselves, so no port is opened for it.\n",
        till.titles(),
        till.titles()
    )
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
         # text-filter = \"words.txt\"  # more words to hide in what players write, beside the \
         built-in ones; or your service's address; or \"none\" to hide nothing",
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
        let whom = if project.locked_down {
            "for browsers. The client is\n#                                 locked down: make it \
             for the game key, or the client refuses it"
        } else {
            "for browsers and the client"
        };
        writeln!(
            text,
            "# certificate = \"cert.pem\"      # a public authority's certificate, {whom}\n\
             # private-key = \"key.pem\""
        )
    };
    let _ = writeln!(
        text,
        "# no-quic-warning = true       # do not warn when most players' UDP does not get through, \
         as behind a proxy"
    );
    if policy(project).is_some() {
        let _ = writeln!(
            text,
            "privacy-policy = \"{POLICY_FILE}\"   # read at /privacy-policy by everybody"
        );
    }
    if browser {
        let _ = writeln!(
            text,
            "web-root = \"{WEB_FOLDER}\"               # the browser client's files"
        );
    }
    // Whatever the ways to log in are now: Steam may be turned on later.
    if let (true, Some(origin)) = (browser, &project.coordinator) {
        let origin = toml_edit::Value::from(origin.trim_end_matches('/'));
        let _ = writeln!(
            text,
            "page-origin = {origin}   # where players open the page: a Steam login made for \
             another is refused"
        );
    }
    let _ = writeln!(
        text,
        "\n# The admin panel: a web page to watch and run the game, behind a password. It opens\n\
         # once `placewright-server admin set-password` has set one on this machine.\n\
         admin-panel = {}             # false for none\n\
         admin-listen = \"127.0.0.1:{}\"   # its address and port, TCP: for this machine alone\n\
         # admin-origin = \"https://admin.example.com\"   # the public address its page is opened \
         at, behind a proxy",
        project.admin_panel,
        project.admin_port()
    );
    let _ = writeln!(
        text,
        "\n# Whether the game has a chat. Change it here and start the server again: the game\n\
         # needs no new build, and players no new client.\n\
         chat = {}",
        project.options.chat
    );
    login_settings(text, &project.logins);
}

/// How players log in, which the host may change with no new build: every setting is there,
/// those without a value to fill in.
fn login_settings(text: &mut String, logins: &Logins) {
    let ways: toml_edit::Array = logins.words().into_iter().collect();
    let _ = writeln!(
        text,
        "\n# How players log in. To change it, edit these and start the server again: the game\n\
         # needs no new build, and players no new client.\n\
         login = {ways}   # any of \"guest\", \"steam\", \"google\" and \"email\""
    );
    for (field, value, what) in [
        (
            "google-client",
            &logins.google_client,
            "for \"google\": the id of your desktop client in Google Cloud",
        ),
        (
            "google-client-secret",
            &logins.google_secret,
            "the secret with it; or PLACEWRIGHT_GOOGLE_CLIENT_SECRET",
        ),
        (
            "google-web-client",
            &logins.google_web_client,
            "for \"google\" in a browser and on Android: the id of your web client",
        ),
    ] {
        let _ = match value {
            Some(value) => {
                let value = toml_edit::Value::from(value.as_str());
                writeln!(text, "{field} = {value}   # {what}")
            }
            None => writeln!(text, "# {field} = \"...\"   # {what}"),
        };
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
    let here = placewright_roles::is_this_machine(&host);
    Joined {
        host,
        port,
        plain,
        here,
    }
}

/// The port players join at, which the server listens on.
pub(crate) fn join_port(project: &Project) -> u16 {
    joined(project).port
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
    let _ = writeln!(
        text,
        "# data-url = \"postgres://...\"  # the database every host is given, for the admin panel \
         to show saved data and purchases; or PLACEWRIGHT_DATA_URL"
    );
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
    if project.locked_down {
        let _ = writeln!(
            text,
            "locked-down = true             # join only a coordinator that holds the game key, \
             not one behind a proxy"
        );
    }
    let fill_in =
        "# server-host = \"<this machine's host>\"   # fill in: the host or address players \
         reach this machine by";
    game_server_settings(&mut text, port, here, fill_in);
    payments_setting(&mut text, project);
    let _ = writeln!(
        text,
        "# max-servers = 20             # the most game servers this machine runs at once; \
         by default one for each port"
    );
    let _ = writeln!(
        text,
        "# data-url = \"postgres://...\"  # a database every host shares, so players' data \
         follows them, and payments need it; or PLACEWRIGHT_DATA_URL"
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

/// What a readme says of the admin panel: how its password is set and where it opens, or
/// how to turn it on.
fn admin_words(project: &Project, programs: &Programs) -> String {
    let mut commands = String::new();
    for (platform, _) in programs.iter().filter(|(_, program)| program.is_some()) {
        let (system, file) = if *platform == WINDOWS {
            ("Windows", format!(".\\{SERVER}.exe"))
        } else {
            ("Linux", format!("./{}", packaged_name(platform, SERVER)))
        };
        let _ = writeln!(commands, "    {file} admin set-password   (on {system})");
    }
    let first = if project.admin_panel {
        "The admin panel is a web page to watch and run the game, behind a password. It\n\
         opens once you have set one, in a terminal in this folder, as the user the\n\
         server runs as:\n"
    } else {
        "The admin panel, a web page to watch and run the game, is off. To turn it on, set\n\
         admin-panel = true in server.toml, start the server again, and set its password\n\
         in a terminal in this folder, as the user the server runs as:\n"
    };
    let port = project.admin_port();
    format!(
        "\n{first}\n{commands}\n\
         Then open http://localhost:{port} on this machine. To open it from your own, run\n\
         this there first, with the name you reach this machine by, and keep it running:\n\
         \n\
         \x20   ssh -L {port}:127.0.0.1:{port} <this machine>\n"
    )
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
         folder's zip. The client is given game-key.pub alone.\n\
         {admin}{pays}",
        name = project.name,
        start = start_lines(programs, "run"),
        admin = admin_words(project, programs),
        pays = payments_words(project),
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
         This machine lets in TCP to port {port}.\n\
         {admin}",
        name = project.name,
        start = start_lines(programs, "coordinator"),
        admin = admin_words(project, programs),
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
         reach the coordinator.\n\
         {pays}",
        name = project.name,
        start = start_lines(programs, "agent"),
        pays = payments_words(project),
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
    say: &mut Teller<'_>,
) -> Result<(), String> {
    let file = zip.file_name().unwrap_or_default().to_string_lossy();
    let entries = zip::entries(folder, prefix)?;
    let all: u64 = entries.iter().map(|entry| entry.len).sum();
    let mut before = 0;
    zip::write(&entries, &zip, effort, &mut |n, entry| {
        let what = format!(
            "zipping {file}: file {} of {}, {}",
            n + 1,
            entries.len(),
            entry.name
        );
        say.say(&what, before as f32 / all.max(1) as f32);
        before += entry.len;
    })?;
    say.say(&format!("zipped {file}"), 1.0);
    say.made += 1;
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
    use super::{parts, titled};
    use crate::project::file_name;

    #[test]
    fn a_page_is_titled_and_a_file_named_for_the_game() {
        assert_eq!(
            titled("<title>PlaceWright</title><p>PlaceWright", "Tom & <Jerry>"),
            "<title>Tom &amp; &lt;Jerry></title><p>PlaceWright"
        );
        assert_eq!(file_name("Car Driving - A Demo"), "Car-Driving-A-Demo");
        assert_eq!(file_name(" My  Game "), "My-Game");
        assert_eq!(file_name("-"), "-");
    }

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
