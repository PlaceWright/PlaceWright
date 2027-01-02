//! `placewright-cli assets upload <placewright.toml>`: sends the files a game names by
//! their paths to Roblox, as assets of the developer's own. It says what it would send, and
//! sends it only with `--yes`.
//!
//! `placewright-cli assets write-ids <placewright.toml>`: puts the ids in place of the
//! paths in the game's source files. An export does so in the place it writes, by
//! [`put_ids`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::slice::Iter;
use std::sync::atomic::AtomicBool;

use placewright_download::keys;
use placewright_download::{NamedKey, OpenCloud, UPLOAD_SCOPES};
use placewright_native::asset_lock;
use placewright_packager::assets::{Files, Seen};
use placewright_packager::naming::{self, Form, Turn, Where};
use placewright_packager::{project, Project};
use placewright_upload::{
    counts, items, run, Event, Ids, Item, Job, Lock, Pace, Service, State, Summary, Sums, To,
};

use crate::{flags, CliError};

/// Where the key may be given, in place of one the wizard keeps.
const KEY: &str = "PLACEWRIGHT_ROBLOX_API_KEY";

/// Gives the keys, or the one of a name.
type Keys<'a> = dyn Fn(Option<&str>) -> Result<Vec<NamedKey>, String> + 'a;

/// What an upload works with, which a test has its own of.
struct Means<'a> {
    service: &'a dyn Service,
    keys: &'a Keys<'a>,
    pace: Pace,
    say: &'a (dyn Fn(&str) + Sync),
}

/// The developer's keys: the one in the environment, or those the wizard keeps.
fn keys(name: Option<&str>) -> Result<Vec<NamedKey>, String> {
    if let Some(given) = std::env::var_os(KEY).filter(|given| !given.is_empty()) {
        let given = given.into_string();
        let given = given.map_err(|_| format!("{KEY} holds something that is not a key"))?;
        let key = NamedKey::new(KEY, &given);
        return key
            .map(|key| vec![key])
            .map_err(|_| format!("{KEY} holds something that is not a key"));
    }
    let store = keys::of_user(keys::API_KEYS);
    let mut keys = store.load()?;
    if let Some(name) = name {
        keys.retain(|key| key.name == name);
        if keys.is_empty() {
            return Err(format!("no key is kept under the name `{name}`"));
        }
    }
    if keys.is_empty() {
        return Err(format!(
            "give an API key of your own account with the scopes {}: add it in the wizard, which \
             keeps it {}, or set {KEY}",
            UPLOAD_SCOPES.join(" and "),
            store.place()
        ));
    }
    Ok(keys)
}

/// Takes `--user <id>` or `--group <id>`, if `arg` is one.
pub(crate) fn owner(
    command: &str,
    arg: &str,
    rest: &mut Iter<'_, String>,
    to: &mut Option<To>,
) -> Result<bool, CliError> {
    let of: fn(u64) -> To = match arg {
        "--user" => To::User,
        "--group" => To::Group,
        _ => return Ok(false),
    };
    let needs = format!("{command}{arg} needs the id of one on Roblox");
    let id = flags::value(rest, &needs)?.parse().ok();
    let id = id.filter(|id| *id > 0);
    if to
        .replace(of(id.ok_or_else(|| CliError::usage(&needs))?))
        .is_some()
    {
        return Err(CliError::usage(format!("{command}give one owner")));
    }
    Ok(true)
}

/// Whose assets are meant: the owner given, or the only one the project has uploaded to.
fn whose(given: Option<To>, lock: &Lock) -> Result<Option<To>, CliError> {
    let owners = lock.owners();
    match (given, owners.len()) {
        (Some(to), _) => Ok(Some(to)),
        (None, 0) => Ok(None),
        (None, 1) => Ok(owners.first().copied()),
        (None, _) => {
            let owners: Vec<String> = owners.iter().map(To::to_string).collect();
            Err(CliError::usage(format!(
                "the project has uploaded to {}: say whose assets are meant, with --user <id> or \
                 --group <id>",
                owners.join(" and ")
            )))
        }
    }
}

#[derive(Default)]
struct Given {
    path: String,
    to: Option<To>,
    place: Option<u64>,
    files: BTreeSet<String>,
    anew: BTreeSet<String>,
    known: BTreeMap<String, u64>,
    key_name: Option<String>,
    yes: bool,
}

fn arguments(args: &[String]) -> Result<Given, CliError> {
    let mut given = Given::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if owner("assets upload: ", arg, &mut rest, &mut given.to)? {
            continue;
        }
        let mut value =
            |what| flags::value(&mut rest, &format!("assets upload: {arg} needs {what}"));
        match arg.as_str() {
            "--place" => {
                let needs = "assets upload: --place needs the id of a place";
                let id = value("the id of a place")?.parse();
                given.place = Some(id.map_err(|_| CliError::usage(needs))?);
            }
            "--file" => drop(given.files.insert(super::plain(value("a file's path")?))),
            "--anew" => drop(given.anew.insert(super::plain(value("a file's path")?))),
            "--id" => {
                let needs = "a file's path, `=` and the id it has on Roblox";
                let wrong = || CliError::usage(format!("assets upload: --id needs {needs}"));
                let (file, id) = value(needs)?.rsplit_once('=').ok_or_else(wrong)?;
                let id = id.trim_start_matches("rbxassetid://").parse().ok();
                let id = id.filter(|id| *id > 0).ok_or_else(wrong)?;
                given.known.insert(super::plain(file), id);
            }
            "--key-name" => given.key_name = Some(value("the name of a key")?.to_owned()),
            "--yes" => given.yes = true,
            path if given.path.is_empty() && !path.starts_with('-') => given.path = path.to_owned(),
            // It may be a key, so it is not repeated.
            _ => {
                return Err(CliError::usage(format!(
                    "assets upload: there is an argument that it does not know. A key is never \
                     one: set {KEY}, or add the key in the wizard"
                )))
            }
        }
    }
    if given.path.is_empty() {
        let needs = format!("assets upload: give a {}", project::FILE_NAME);
        return Err(CliError::usage(needs));
    }
    Ok(given)
}

/// Runs `assets upload`.
pub(super) fn upload(args: &[String]) -> Result<(), CliError> {
    let means = Means {
        service: &OpenCloud::new(),
        keys: &keys,
        pace: Pace::default(),
        say: &|line| eprintln!("placewright: {line}"),
    };
    let (text, whole) = upload_with(args, &means)?;
    crate::print(&text)?;
    match whole {
        true => Ok(()),
        false => Err(CliError::failed("not every file is uploaded")),
    }
}

/// What it says, and whether all that was asked for was done.
fn upload_with(args: &[String], means: &Means<'_>) -> Result<(String, bool), CliError> {
    let given = arguments(args)?;
    let project = super::read(&given.path)?;
    let path = asset_lock::beside(&project.path);
    let lock = Lock::read(&path).map_err(CliError::failed)?;
    let to = whose(given.to, &lock)?.ok_or_else(|| {
        CliError::usage(
            "assets upload: say who is to own the assets, with --user <id> or --group <id>. The \
             id is in the address of the profile's or the group's page",
        )
    })?;
    let chosen = chosen(&project, &given, &lock, to)?;
    let is_asked = |item: &Item| {
        item.sends.is_ok()
            && (item.is_to_send()
                || (given.anew.contains(&item.file)
                    && !matches!(item.state, State::Uploaded { .. })))
            && !given.known.contains_key(&item.file)
    };
    let sent: Vec<&Item> = chosen.iter().filter(|item| is_asked(item)).collect();
    let mut text = String::new();
    // Writing to a String cannot fail.
    let _ = match sent.len() {
        0 => writeln!(text, "nothing to upload to {to}"),
        count => writeln!(text, "to upload to {to}: {count}"),
    };
    for item in &sent {
        let _ = writeln!(text, "  {}", sending(item));
    }
    for line in counts(sent.iter().copied()) {
        let _ = writeln!(text, "{line}");
    }
    if !sent.is_empty() {
        let _ = writeln!(
            text,
            "An upload that costs Robux is not agreed to, and fails"
        );
    }
    let rest = chosen.iter().filter(|item| !is_asked(item));
    let rest: Vec<&Item> = rest
        .filter(|item| item.state != State::Uploaded { reviewing: false })
        .collect();
    let goes_on = rest.iter().any(|item| {
        matches!(item.state, State::Waiting | State::Uploaded { .. })
            || given.known.contains_key(&item.file)
    });
    if !given.yes {
        for item in &rest {
            let _ = writeln!(text, "{}: {}", item.file, item.state);
        }
        if !sent.is_empty() || goes_on {
            let _ = writeln!(text, "Nothing was sent. Give --yes as well to go on");
        }
        return Ok((text, true));
    }
    (means.say)(text.trim_end());
    let keys = match sent.is_empty() && !goes_on {
        true => Vec::new(),
        false => (means.keys)(given.key_name.as_deref()).map_err(CliError::failed)?,
    };
    let job = Job {
        lock: path,
        to,
        keys,
        items: chosen,
        anew: given.anew,
        known: given.known,
    };
    let said = |event: Event| match event {
        Event::Sending(file) => (means.say)(&format!("sending {file}")),
        Event::Uploaded(file, id) => (means.say)(&format!("{file} is rbxassetid://{id}")),
        Event::Sent(_) | Event::Ended(_) => {}
    };
    let stop = AtomicBool::new(false);
    let summary = run(&job, means.service, means.pace, &stop, &said).map_err(CliError::failed)?;
    Ok((summed_up(&summary, to), summary.is_whole()))
}

/// The files asked for: those named, or those the game's places name.
fn chosen(project: &Project, given: &Given, lock: &Lock, to: To) -> Result<Vec<Item>, CliError> {
    let mut project = project.clone();
    if let Some(id) = given.place {
        project.places.retain(|place| place.id == id);
        if project.places.is_empty() {
            return Err(CliError::failed(format!("the game has no place {id}")));
        }
    }
    let named: BTreeSet<&String> = (given.files.iter())
        .chain(&given.anew)
        .chain(given.known.keys())
        .collect();
    let (all, files) = if given.files.is_empty() {
        let (list, files, _) = super::look(&project)?;
        let used = list.iter().filter(|asset| !asset.uses.is_empty());
        let used = used.filter_map(|asset| asset.path());
        (used.map(str::to_owned).collect(), files)
    } else {
        (BTreeSet::new(), files_of(&project)?)
    };
    let mut chosen = items(&files, lock, to, &mut Sums::default());
    for name in &named {
        if !chosen.iter().any(|item| item.file == **name) {
            return Err(CliError::failed(format!(
                "the assets folder has no file `{name}` that is named by its path"
            )));
        }
    }
    chosen.retain(|item| named.contains(&item.file) || all.contains(&item.file));
    Ok(chosen)
}

fn files_of(project: &Project) -> Result<Files, CliError> {
    Files::of(project, &mut Seen::default()).map_err(CliError::failed)
}

fn sending(item: &Item) -> String {
    let Ok(sends) = &item.sends else {
        return item.file.clone();
    };
    let size = match sends.size {
        0..1_000_000 => format!("{} KB", sends.size.div_ceil(1000)),
        size => format!("{:.1} MB", size as f64 / 1e6),
    };
    let mut line = format!("{}: {}, {size}", item.file, sends.kind.name());
    if let Some(from) = &sends.from {
        let _ = write!(line, ", sent as {from}");
    }
    if sends.converted {
        line.push_str(", made a PNG");
    }
    if item.state != State::NotUploaded {
        let _ = write!(line, " ({})", item.state);
    }
    line
}

fn summed_up(summary: &Summary, to: To) -> String {
    let mut text = String::new();
    let there = summary.uploaded.len();
    let _ = writeln!(text, "uploaded to {to}: {there}");
    for (file, why) in &summary.refused {
        let _ = writeln!(text, "{file}: refused: {why}");
    }
    for (file, why) in &summary.failed {
        let _ = writeln!(text, "{file}: {why}");
    }
    for file in &summary.waiting {
        let _ = writeln!(
            text,
            "{file}: sent, and waiting for Roblox. Run this again later"
        );
    }
    for file in &summary.unsure {
        let _ = writeln!(
            text,
            "{file}: it may be there or may not, and is not sent again by itself. Look for it \
             among your creations on Roblox: if it is there, give --id {file}=<id>, and if not, \
             --anew {file}"
        );
    }
    for file in &summary.left {
        let _ = writeln!(text, "{file}: not sent");
    }
    if let Some(why) = &summary.stopped {
        let _ = writeln!(text, "stopped: {why}");
    }
    text
}

/// Says where each file stands with everybody something was uploaded to.
pub(super) fn stands(project: &Project, files: &Files, text: &mut String) -> Result<(), CliError> {
    let lock = Lock::read(&asset_lock::beside(&project.path)).map_err(CliError::failed)?;
    let mut sums = Sums::default();
    for to in lock.owners() {
        let _ = writeln!(text, "on Roblox, for {to}:");
        for item in items(files, &lock, to, &mut sums) {
            if item.beside.is_some() && item.state == State::NotUploaded {
                continue;
            }
            let id = item.id.map(|id| format!(", rbxassetid://{id}"));
            let _ = writeln!(
                text,
                "  {}: {}{}",
                item.file,
                item.state,
                id.unwrap_or_default()
            );
        }
    }
    Ok(())
}

/// The ids a project's files have with an owner.
fn ids_of(project: &Project, given: Option<To>) -> Result<(Ids, Option<To>), CliError> {
    let lock = Lock::read(&asset_lock::beside(&project.path)).map_err(CliError::failed)?;
    let to = whose(given, &lock)?;
    let ids = Ids::of(&files_of(project)?, &lock, to, &mut Sums::default());
    Ok((ids, to))
}

/// Puts the ids in place of the paths in a place that is written out, and says on standard
/// error what it left.
pub(crate) fn put_ids(
    game: &Path,
    given: Option<To>,
    tree: &mut placewright_project::Project,
) -> Result<(), CliError> {
    // Most places name no path, and then there is nothing to read.
    let look = |_: &str, _: Form| Turn::Stays(String::new());
    if naming::in_tree(tree, &look).1.is_empty() {
        return Ok(());
    }
    let project = super::read(&game.to_string_lossy())?;
    let (ids, to) = ids_of(&project, given)?;
    let (_, left) = naming::in_tree(tree, &|reference, form| ids.turn(reference, form));
    for left in &left {
        eprintln!("placewright: note: left {left}");
    }
    for line in older(&ids) {
        eprintln!("placewright: note: {line}");
    }
    if to.is_none() && !left.is_empty() {
        eprintln!(
            "placewright: note: Studio finds nothing by a path. `assets upload` gives the files ids"
        );
    }
    Ok(())
}

fn older(ids: &Ids) -> Vec<String> {
    let line = |(file, state)| format!("{file} has the id of what it held before: {state}");
    ids.older().into_iter().map(line).collect()
}

/// Runs `assets write-ids`.
pub(super) fn write_ids(args: &[String]) -> Result<(), CliError> {
    let (mut path, mut to, mut yes) = (None, None, false);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if owner("assets write-ids: ", arg, &mut rest, &mut to)? {
            continue;
        }
        match arg.as_str() {
            "--yes" => yes = true,
            other => flags::path("assets write-ids: ", &mut path, other)?,
        }
    }
    let path = path.ok_or_else(|| {
        CliError::usage(format!("assets write-ids: give a {}", project::FILE_NAME))
    })?;
    let project = super::read(path)?;
    let (ids, to) = ids_of(&project, to)?;
    if to.is_none() {
        let why =
            "nothing of this project is uploaded, so its files have no ids. See `assets upload`";
        return Err(CliError::failed(why));
    }
    let turn = |reference: &str, form| ids.turn(reference, form);
    let edits = naming::in_sources(&project, Where::Places, &turn).map_err(CliError::failed)?;
    if yes {
        edits.write().map_err(CliError::failed)?;
    }
    let mut text = String::new();
    let what = if yes { "changed" } else { "would change" };
    for edit in &edits.files {
        let times = super::times(edit.turned);
        let _ = writeln!(text, "{what} {times} in {}", edit.path.display());
    }
    for left in &edits.left {
        let _ = writeln!(text, "left {left}");
    }
    for line in older(&ids) {
        let _ = writeln!(text, "{line}");
    }
    if edits.files.is_empty() {
        let _ = writeln!(
            text,
            "no path in the source files has an id to take its place"
        );
    } else if !yes {
        let _ = writeln!(
            text,
            "Nothing was written. Give --yes as well to write them"
        );
    }
    crate::print(&text)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::time::Duration;

    use placewright_testkit::open_cloud::{self as stand_in, Instead, KEY as MADE_UP};

    use super::*;

    const MAIN: &str = "s.SoundId = \"asset://ding.wav\"\nd.Texture = 'asset://door.png'\n";

    fn game(name: &str) -> PathBuf {
        let target = placewright_testkit::process::build_folder().join("tmp");
        let folder = placewright_testkit::process::folder(target, "cli-upload", name);
        let put = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        put("assets/door.bmp", &placewright_testkit::files::bmp());
        put("assets/wall.tga", &placewright_testkit::files::tga());
        put(
            "src/Main.server.luau",
            MAIN.replace("door.png", "door.bmp").as_bytes(),
        );
        put(
            "default.project.json",
            br#"{"name":"T","tree":{"$className":"DataModel","ServerScriptService":{"$path":"src"}}}"#,
        );
        put(
            project::FILE_NAME,
            b"[game]\nname = \"T\"\n[[places]]\nid = 1\nfile = \"default.project.json\"\n",
        );
        folder.join(project::FILE_NAME)
    }

    /// Runs the command against a stand-in, and gives what it says, on either stream.
    fn upload(
        cloud: &stand_in::OpenCloud,
        game: &Path,
        more: &[&str],
    ) -> (Result<bool, String>, String) {
        let said = Mutex::new(String::new());
        let means = Means {
            service: &OpenCloud::at(&cloud.address),
            keys: &|_| Ok(vec![NamedKey::new("Mine", MADE_UP)?]),
            pace: Pace {
                first: Duration::from_millis(1),
                longest: Duration::from_millis(10),
                rounds: 4,
            },
            say: &|line| {
                let mut said = said.lock().unwrap();
                said.push_str(line);
                said.push('\n');
            },
        };
        let mut args = vec![game.to_string_lossy().into_owned()];
        args.extend(more.iter().map(|arg| (*arg).to_owned()));
        let ended = upload_with(&args, &means);
        let mut said = said.into_inner().unwrap();
        let ended = match ended {
            Ok((text, whole)) => {
                said.push_str(&text);
                Ok(whole)
            }
            Err(why) => Err(why.to_string()),
        };
        assert!(!said.contains(MADE_UP), "{said}");
        (ended, said)
    }

    #[test]
    fn it_says_what_it_would_send_and_sends_it_when_told_to() {
        let (game, cloud) = (game("yes"), stand_in::OpenCloud::start());
        let (ended, _) = upload(&cloud, &game, &[]);
        assert!(ended.unwrap_err().contains("--user <id>"));
        let (ended, said) = upload(&cloud, &game, &["--user", "7"]);
        assert_eq!(ended, Ok(true));
        assert!(
            said.contains("to upload to user 7: 1\n  door.bmp: Image, 1 KB\n"),
            "{said}"
        );
        assert!(!said.contains("wall.tga"), "nothing names it: {said}");
        assert!(said.contains("--yes"), "{said}");
        assert!(cloud.state().requests.is_empty());
        assert!(!game.with_file_name(asset_lock::FILE_NAME).exists());

        let (ended, said) = upload(&cloud, &game, &["--user", "7", "--yes"]);
        assert_eq!(ended, Ok(true), "{said}");
        assert!(said.contains("door.bmp is rbxassetid://"), "{said}");
        assert_eq!(cloud.take_names(), ["door"]);
        // The owner is known from now on.
        let (ended, said) = upload(&cloud, &game, &["--yes"]);
        assert_eq!(ended, Ok(true), "{said}");
        assert!(cloud.take_names().is_empty());
        let (ended, _) = upload(&cloud, &game, &["--file", "asset://wall.tga", "--yes"]);
        assert_eq!(
            (ended, cloud.take_names()),
            (Ok(true), vec!["wall".to_owned()])
        );
        let (ended, _) = upload(&cloud, &game, &["--file", "gone.png"]);
        assert!(ended.unwrap_err().contains("no file `gone.png`"));
    }

    #[test]
    fn a_file_that_may_be_there_is_told_with_what_to_do() {
        let (game, cloud) = (game("unsure"), stand_in::OpenCloud::start());
        cloud.state().instead.push_back(Instead::TakeAndCut);
        let (ended, said) = upload(&cloud, &game, &["--user", "7", "--yes"]);
        assert_eq!(ended, Ok(false));
        assert!(said.contains("--id door.bmp=<id>"), "{said}");
        let id = format!("door.bmp={}", cloud.state().given[0].id);
        let (ended, said) = upload(&cloud, &game, &["--id", &id]);
        assert_eq!(ended, Ok(true));
        assert!(
            said.contains("nothing to upload") && said.contains("--yes"),
            "{said}"
        );
        let (ended, said) = upload(&cloud, &game, &["--id", &id, "--yes"]);
        assert_eq!(ended, Ok(true), "{said}");
        assert_eq!(cloud.take_names(), ["door"]);
    }

    #[test]
    fn a_key_given_as_an_argument_is_not_repeated() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        for given in [
            &["--key", "sEcReT"][..],
            &["--key=sEcReT"],
            &["a.toml", "sEcReT"],
        ] {
            let why = arguments(&args(given)).err().unwrap().to_string();
            assert!(!why.contains("sEcReT") && why.contains(KEY), "{why}");
        }
    }
}
