//! `placewright-cli check <placewright.toml | place>`: reads a project file, or a place
//! alone, and says what it found.
//!
//! `placewright-cli build <placewright.toml> [--out <folder>] [--runtimes <folder>]
//! [--free-number [--key <file>]]`: bakes
//! the project's packs and makes its outputs from them and the prebuilt runtimes.
//!
//! Both are faces on `placewright-packager`, which does the work.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use placewright_pack::image::Effort;
use placewright_packager::assets::{self, Seen};
use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::project::{PlaceEntry, Saves};
use placewright_packager::report::inspect_with;
use placewright_packager::{place_ids, project, Hosting, Progress, Project};
use placewright_roles::BUILD_ID;

use crate::{flags, CliError};

/// Whether a path names a game's project file rather than a place.
fn is_project(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
}

/// The folders `build` is given.
#[derive(Default)]
struct Folders {
    out: Option<PathBuf>,
    runtimes: Option<PathBuf>,
    /// Whether Google Play is asked for a build number that is free, and with which key.
    free_number: bool,
    key: Option<String>,
}

/// Takes the one path a command needs, and `--out` and `--runtimes` where the
/// command allows them.
fn arguments(
    command: &str,
    args: &[String],
    allow_out: bool,
) -> Result<(PathBuf, Folders), CliError> {
    let mut path = None;
    let mut folders = Folders::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" | "--runtimes" if allow_out => {
                let needs = format!("{command}: `{arg}` needs a folder");
                let folder = Some(PathBuf::from(flags::value(&mut rest, &needs)?));
                if arg == "--out" {
                    folders.out = folder;
                } else {
                    folders.runtimes = folder;
                }
            }
            "--free-number" if allow_out => folders.free_number = true,
            "--key" if allow_out => {
                let key = flags::value(&mut rest, &format!("{command}: `--key` needs a file"))?;
                folders.key = Some(key.to_owned());
            }
            other => flags::path(&format!("{command}: "), &mut path, other)?,
        }
    }
    if folders.key.is_some() && !folders.free_number {
        let why = format!("{command}: `--key` is for `--free-number`");
        return Err(CliError::usage(why));
    }
    let path =
        path.ok_or_else(|| CliError::usage(format!("{command}: give a {}", project::FILE_NAME)))?;
    Ok((PathBuf::from(path), folders))
}

pub(crate) fn read_project(path: &Path) -> Result<Project, CliError> {
    project::read(path).map_err(|error| CliError::failed(error.to_string()))
}

/// Takes what the project file may not hold from the environment.
pub(crate) fn give_secrets(project: &mut Project) {
    project
        .purchases
        .take_secrets(|name| std::env::var(name).ok());
}

/// Runs `check`.
pub(crate) fn check(args: &[String]) -> Result<(), CliError> {
    let (path, _) = arguments("check", args, false)?;
    if !is_project(&path) {
        let world = placewright_project::alone(&path).world;
        let (_, report) =
            inspect_with(&path, world.as_deref(), &mut |_| {}).map_err(CliError::failed)?;
        return crate::print(&report.to_string());
    }
    // Places whose ids are not known yet are what `check` helps with.
    let mut project =
        project::read_unfinished(&path).map_err(|error| CliError::failed(error.to_string()))?;
    give_secrets(&mut project);
    let mut text = describe(&project);
    if let Some(path) = project.translations_path() {
        placewright_packager::translations::read(&path).map_err(CliError::failed)?;
    }
    let mut reports = Vec::new();
    for place in &project.places {
        let (_, report) =
            placewright_packager::inspect_entry(&project, place).map_err(CliError::failed)?;
        let _ = write!(text, "\n{}: {report}", named(place));
        if let Some(stated) = place_ids::stated_otherwise(&project, place, &report) {
            let _ = writeln!(text, "warning: {stated}");
        }
        reports.push(report);
    }
    let ids = place_ids::report(&project, &reports);
    if !ids.is_empty() {
        let _ = write!(text, "\n{ids}");
    }
    let sold = placewright_packager::purchases::of_project(&reports);
    for missing in placewright_packager::purchases::missing(&project, &sold) {
        let _ = writeln!(text, "\npurchases: {missing}");
    }
    let (list, files) =
        assets::of_project(&project, &reports, &mut Seen::default()).map_err(CliError::failed)?;
    let _ = writeln!(
        text,
        "\nassets: {}, their files in {}",
        list.len(),
        project.assets_folder().display()
    );
    for asset in &list {
        let _ = writeln!(text, "  {asset}");
    }
    for name in &files.unnamed {
        let _ = writeln!(text, "  {name}: not a file an asset can be, so not used");
    }
    for note in files.notes() {
        let _ = writeln!(text, "warning: {note}");
    }
    for made in files.made() {
        let _ = writeln!(text, "{}: {made}", made.what());
    }
    for number in files.refused() {
        let _ = writeln!(text, "not taken as an asset id: {number}");
    }
    crate::print(&text)
}

/// A place by its id, or as one that has none yet.
fn named(place: &PlaceEntry) -> String {
    match place.id {
        project::NO_ID => "place with no id".to_owned(),
        id => format!("place {id}"),
    }
}

/// What a project file says, a line a field.
fn describe(project: &Project) -> String {
    let mut text = format!(
        "{}: the game `{}`, id {}\n",
        project.path.display(),
        project.name,
        project.game_id
    );
    let key = project.key_folder();
    let made = key.join("game-key.pem").is_file();
    let _ = writeln!(
        text,
        "game key: {} ({})",
        key.display(),
        if made {
            "made"
        } else {
            "not made yet: the first build of a hosted output makes it"
        }
    );
    for place in &project.places {
        let _ = writeln!(
            text,
            "{}: {}{}{}, at most {} players a server",
            named(place),
            place.file.display(),
            place
                .world
                .as_ref()
                .map(|world| format!(" over the world in {}", world.display()))
                .unwrap_or_default(),
            if place.start { ", the start place" } else { "" },
            place.max_players
        );
    }
    let o = project.outputs;
    let mut outputs = Vec::new();
    // An output made for all the computers' platforms and no other does not say which.
    let made = |name: &str, windows: bool, linux: bool, android: bool| {
        if (windows, linux, android) == (true, true, false) {
            return name.to_owned();
        }
        let all = [(windows, "Windows"), (linux, "Linux"), (android, "Android")];
        let named = all.into_iter().filter_map(|(on, name)| on.then_some(name));
        format!("{name} for {}", named.collect::<Vec<_>>().join(" and "))
    };
    let (alone_on_android, client_on_android) = o.for_android();
    if o.standalone {
        let (windows, linux) = (o.standalone_windows, o.standalone_linux);
        let name = made("single player", windows, linux, alone_on_android);
        let attached = if o.attach { " (pack attached)" } else { "" };
        outputs.push(format!("{name}{attached}"));
    }
    if o.client {
        let (windows, linux) = (o.client_windows, o.client_linux);
        outputs.push(made("client", windows, linux, client_on_android));
    }
    if o.server {
        outputs.push(made("server", o.server_windows, o.server_linux, false));
    }
    if o.browser {
        outputs.push("browser".to_owned());
    }
    let _ = writeln!(text, "outputs: {}", outputs.join(", "));
    if alone_on_android || client_on_android {
        describe_android(project, &mut text);
    }
    if o.standalone && !project.purchases.sells_alone {
        let _ = writeln!(text, "purchases: none in the single-player game");
    }
    for (ids, what) in [
        (&project.extra_ids, "asset ids added by hand"),
        (&project.skipped_ids, "possible asset ids left out"),
    ] {
        if !ids.is_empty() {
            let ids: Vec<String> = ids.iter().map(u64::to_string).collect();
            let _ = writeln!(text, "{what}: {}", ids.join(", "));
        }
    }
    if !project.fallback_fonts.is_empty() {
        let fonts = project.fallback_fonts.iter();
        let fonts: Vec<String> = fonts.map(|font| font.display().to_string()).collect();
        let _ = writeln!(text, "fallback fonts: {}", fonts.join(", "));
    }
    let _ = writeln!(text, "compression: {}", project.compression.text());
    if o.client || o.server {
        let joined = project.coordinator.as_deref().unwrap_or("not given");
        let _ = writeln!(text, "players join at: {joined}");
        match project.hosting {
            Hosting::Run => {
                let _ = writeln!(text, "hosting: one machine (`placewright-server run`)");
            }
            Hosting::Agents => {
                let _ = writeln!(
                    text,
                    "hosting: many machines (`placewright-server coordinator` on one, `agent` \
                     on each host machine), the hosts joining at {}",
                    project.hosts_join().unwrap_or("not given")
                );
            }
        }
        let _ = writeln!(
            text,
            "server saves: {} in the server's folder",
            project.saves_folder()
        );
    }
    let _ = writeln!(
        text,
        "icon: {}",
        project
            .icon
            .as_ref()
            .map_or_else(|| "none".to_owned(), |icon| icon.display().to_string())
    );
    if let Some(file) = &project.translations {
        let _ = writeln!(text, "translations: {}", file.display());
    }
    let _ = writeln!(text, "version: {}", project.version());
    let player_saves = match &project.player_saves {
        None => format!(
            "in the player's application data, in a folder named `{}`",
            project.name
        ),
        Some(Saves::Data(folder)) => {
            format!("in the player's application data, in `{folder}`")
        }
        Some(Saves::Beside(folder)) => format!("beside the game's exe, in `{folder}`"),
    };
    let _ = writeln!(text, "player saves: {player_saves}");
    let _ = writeln!(
        text,
        "core menu: {}",
        if project.options.hide_core_menu {
            "hidden"
        } else {
            "shown"
        }
    );
    let _ = writeln!(
        text,
        "starts: {}",
        if project.options.fullscreen {
            "fullscreen"
        } else {
            "in a window"
        }
    );
    let _ = writeln!(
        text,
        "a phone in fullscreen: {}",
        if project.options.landscape {
            "held in landscape"
        } else {
            "as it is held"
        }
    );
    let has = |on: bool| if on { "yes" } else { "no" };
    let _ = writeln!(text, "chat: {}", has(project.options.chat));
    let _ = writeln!(text, "player list: {}", has(project.options.player_list));
    let _ = writeln!(text, "login: {}", project.logins.words().join(", "));
    if project.locked_down {
        let _ = writeln!(text, "locked down: yes");
    }
    if project.outputs.server {
        let _ = match project.admin_panel {
            true => writeln!(text, "admin panel: on port {}", project.admin_port()),
            false => writeln!(text, "admin panel: off"),
        };
    }
    for limit in project.locked_down_limits() {
        let _ = writeln!(text, "warning: {limit}");
    }
    if let Some(why) = project.steam_refuses() {
        let _ = writeln!(text, "warning: {why}");
    }
    for note in &project.notes {
        let why = if note.later {
            "kept for a later version, not acted on yet"
        } else {
            "not a field this version knows; kept as written. Check its spelling"
        };
        let _ = writeln!(text, "note: line {}: `{}` is {why}", note.line, note.field);
    }
    text
}

/// What the outputs for Android are made with.
fn describe_android(project: &Project, text: &mut String) {
    let android = &project.android;
    let (alone, client) = project.outputs.for_android();
    for (asked, what, id) in [
        (alone, "single player", &android.standalone_id),
        (client, "client", &android.client_id),
    ] {
        if let (true, Some(id)) = (asked, id) {
            let _ = writeln!(text, "Android app id, {what}: {id}");
        }
    }
    let _ = writeln!(text, "Android build number: {}", android.build);
    let folder = project.android_key_folder();
    let stands = match project.check_android_key() {
        Ok(Some(prints)) => format!(
            "made; back it up and keep it private)\n  SHA-1 {}\n  SHA-256 {}",
            prints.sha1, prints.sha256
        ),
        Ok(None) => "not made yet: the first build for Android makes it)".to_owned(),
        Err(why) => format!("it cannot be used: {why})"),
    };
    let _ = writeln!(text, "Android signing key: {} ({stands}", folder.display());
    if let Some(what) = project.google_login_on_android() {
        let _ = writeln!(text, "{what}");
    }
}

/// Runs `build`.
pub(crate) fn build(args: &[String]) -> Result<(), CliError> {
    let (path, folders) = arguments("build", args, true)?;
    if !is_project(&path) {
        return Err(CliError::usage(format!(
            "build: `{}` is not a project file; give a {}",
            path.display(),
            project::FILE_NAME
        )));
    }
    let mut project = read_project(&path)?;
    give_secrets(&mut project);
    let out = folders.out.unwrap_or_else(|| project.out_folder());
    let runtimes = match folders.runtimes {
        Some(folder) => Runtimes { folder },
        None => Runtimes::beside_this_program(),
    };
    runtimes.check(BUILD_ID).map_err(CliError::failed)?;
    if folders.free_number {
        let key = crate::upload::key(folders.key.as_deref())?;
        let free = crate::upload::free_number(&project, &key)?;
        if free != project.android.build {
            eprintln!(
                "Google Play has build {}: this one is number {free}",
                free - 1
            );
            project.android.build = free;
        }
    }
    let mut say = |progress: Progress<'_>| {
        if progress.is_begun() {
            eprintln!("{progress}");
        }
    };
    let effort = Effort::Small;
    let built = placewright_packager::build_for(&project, BUILD_ID, effort, &out, &mut say)
        .map_err(CliError::failed)?;
    let written = outputs::write_with(&project, &built, &runtimes, &out, &mut |writing| {
        eprintln!("{}", writing.what);
    })
    .map_err(CliError::failed)?;
    let mut text = String::new();
    for line in outputs::report(&built, &written) {
        let _ = writeln!(text, "{line}");
    }
    crate::print(&text)?;
    // After the report and beside it, as an error is, for it is read by few to its end.
    if let Some(why) = project.steam_refuses() {
        eprintln!("\nplacewright: warning: {why}");
    }
    let sold = placewright_packager::purchases::of_project(&built.places);
    let missing = placewright_packager::purchases::missing(&project, &sold);
    if !missing.is_empty() {
        eprintln!("\nplacewright: warning: the game is built, but not all it sells can be bought:");
        for why in missing {
            eprintln!("  - {why}");
        }
    }
    // Once some are written down, the developer has looked at them; `check` still lists them.
    let (_, untold) = placewright_packager::player_keys::of_project(&project, &built.places);
    let uses = placewright_packager::store_page::Uses::of(&project, &built.places);
    if uses.can_delete() && project.player_data.is_empty() && !untold.is_empty() {
        eprintln!("\nplacewright: warning: some saved data has a key that cannot be told:");
        for at in untold {
            eprintln!("  - {at}");
        }
        eprintln!("  {}", placewright_packager::player_keys::WHAT_TO_DO);
    }
    Ok(())
}
