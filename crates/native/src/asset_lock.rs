//! `assets.lock.toml`: what of a project's assets folder was uploaded to Roblox, to whom,
//! and the id each file was given there. It is kept beside the project file and in git, so
//! that a file is uploaded once for everyone who works on the game. No key is ever in it.
//!
//! It also says which file an id of the game's own stands for, for source files that name
//! their assets by the ids and not by the paths.

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use placewright_core::value::asset::{wrong_path, LARGEST_ID};
use toml_edit::{value, Array, ArrayOfTables, DocumentMut, Item, Table, TableLike};

/// The file's name.
pub const FILE_NAME: &str = "assets.lock.toml";

/// The version this build reads and writes.
const VERSION: i64 = 1;

const HEADER: &str = "\
# The assets this project has uploaded to Roblox, and the id each was given there.
# PlaceWright writes it. Keep it in git: without it, every file is uploaded again.
# It holds no key.
";

/// Whom an asset is uploaded to: they own it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum To {
    User(u64),
    Group(u64),
}

impl fmt::Display for To {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            To::User(id) => write!(f, "user {id}"),
            To::Group(id) => write!(f, "group {id}"),
        }
    }
}

impl std::str::FromStr for To {
    type Err = String;

    fn from_str(text: &str) -> Result<To, String> {
        let wrong = || format!("`{text}` is neither `user` nor `group` with an id after it");
        let (who, id) = text.split_once(' ').ok_or_else(wrong)?;
        let id = id.parse().ok().filter(|id| *id > 0).ok_or_else(wrong)?;
        match who {
            "user" => Ok(To::User(id)),
            "group" => Ok(To::Group(id)),
            _ => Err(wrong()),
        }
    }
}

/// What was sent for a file, to whom.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Sent {
    /// The file the game uses, by its path in the assets folder.
    pub file: String,
    pub to: To,
    /// The file sent in its place, where Roblox takes another: the MP4 of a WebM, the FBX
    /// of a mesh.
    pub from: Option<String>,
    /// What it is there, as the service names it: `Image`, `Audio`.
    pub kind: String,
    /// The SHA-256 of the file that was sent, in hexadecimal.
    pub sha256: String,
}

/// A file that was uploaded.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Uploaded {
    pub sent: Sent,
    pub id: u64,
    /// The model that holds it, where it has its id from one: a mesh.
    pub model: Option<u64>,
    /// The ids the file had before, the newest last. The game may name it by one still.
    pub was: Vec<u64>,
    /// Whether the service was still looking at it when last asked.
    pub reviewing: bool,
}

/// How far a file is that has no id yet for what it holds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// It is being sent, or was when the program stopped: it may have arrived.
    Sending,
    /// It arrived, and this operation of the service's tells what comes of it.
    Waiting(String),
    /// It became this model, and the id of the mesh in it is yet to be read.
    Arrived(u64),
    /// The service refused it, with why.
    Refused(String),
}

/// A file on its way.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Attempt {
    pub sent: Sent,
    pub stage: Stage,
}

/// The whole record.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lock {
    pub uploaded: Vec<Uploaded>,
    pub attempts: Vec<Attempt>,
}

/// Where the record of the project that `project_file` is of is.
pub fn beside(project_file: &Path) -> PathBuf {
    project_file.with_file_name(FILE_NAME)
}

impl Lock {
    /// Reads the record. One that is not there is empty; one that is damaged, as by a merge
    /// left unfinished, is an error: nothing may be written over it.
    pub fn read(path: &Path) -> Result<Lock, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Lock::default())
            }
            Err(error) => return Err(crate::files::cannot_read(path, &error)),
        };
        Lock::parse(&text).map_err(|why| {
            format!(
                "`{}` cannot be read: {why}. If git left a conflict in it, keep the entries of \
                 both sides; or take it back from git",
                path.display()
            )
        })
    }

    fn parse(text: &str) -> Result<Lock, String> {
        let document: DocumentMut = text
            .trim_start_matches('\u{feff}')
            .parse()
            .map_err(|error: toml_edit::TomlError| error.message().trim().to_owned())?;
        match document.get("version").and_then(Item::as_integer) {
            Some(VERSION) => {}
            Some(other) if other > VERSION => {
                return Err("a newer PlaceWright wrote it".to_owned());
            }
            _ => return Err("it does not say its version".to_owned()),
        }
        let mut lock = Lock::default();
        for table in tables(&document, "asset")? {
            let sent = read_sent(table)?;
            let wrong = |what: &str| format!("the entry of `{}` has {what}", sent.file);
            let id = id_of(table, "id").ok_or_else(|| wrong("no id"))?;
            let was = match table.get("was") {
                None => Vec::new(),
                Some(was) => {
                    let was = was
                        .as_array()
                        .ok_or_else(|| wrong("a `was` that is no list"))?;
                    was.iter()
                        .filter_map(|id| as_id(id.as_integer()?))
                        .collect()
                }
            };
            lock.uploaded.push(Uploaded {
                id,
                model: id_of(table, "model"),
                was,
                reviewing: table.get("reviewing").and_then(Item::as_bool) == Some(true),
                sent,
            });
        }
        for table in tables(&document, "attempt")? {
            let sent = read_sent(table)?;
            let text = |key| table.get(key).and_then(Item::as_str).map(str::to_owned);
            let stage = match (id_of(table, "model"), text("operation"), text("refused")) {
                (Some(model), ..) => Stage::Arrived(model),
                (None, Some(operation), _) => Stage::Waiting(operation),
                (None, None, Some(why)) => Stage::Refused(why),
                (None, None, None) => Stage::Sending,
            };
            lock.attempts.push(Attempt { sent, stage });
        }
        let mut seen = std::collections::BTreeSet::new();
        for sent in lock.uploaded.iter().map(|one| &one.sent) {
            if !seen.insert((&sent.file, sent.to)) {
                return Err(format!("`{}` is there twice for {}", sent.file, sent.to));
            }
        }
        Ok(lock)
    }

    /// The record as its file holds it: entries in the order of their files, so that two
    /// people who upload different files rarely change the same lines.
    pub fn to_toml(&self) -> String {
        let mut document = DocumentMut::new();
        document.insert("version", value(VERSION));
        let mut uploaded = self.uploaded.clone();
        uploaded.sort();
        let mut attempts = self.attempts.clone();
        attempts.sort();
        let assets: ArrayOfTables = uploaded
            .iter()
            .map(|one| {
                let mut table = write_sent(&one.sent);
                table.insert("id", value(one.id as i64));
                if let Some(model) = one.model {
                    table.insert("model", value(model as i64));
                }
                if !one.was.is_empty() {
                    let was: Array = one.was.iter().map(|id| *id as i64).collect();
                    table.insert("was", value(was));
                }
                if one.reviewing {
                    table.insert("reviewing", value(true));
                }
                table
            })
            .collect();
        let attempts: ArrayOfTables = attempts
            .iter()
            .map(|one| {
                let mut table = write_sent(&one.sent);
                match &one.stage {
                    Stage::Sending => {}
                    Stage::Waiting(operation) => drop(table.insert("operation", value(operation))),
                    Stage::Arrived(model) => drop(table.insert("model", value(*model as i64))),
                    Stage::Refused(why) => drop(table.insert("refused", value(why))),
                }
                table
            })
            .collect();
        for (key, tables) in [("asset", assets), ("attempt", attempts)] {
            if !tables.is_empty() {
                document.insert(key, Item::ArrayOfTables(tables));
            }
        }
        format!("{HEADER}{document}")
    }

    /// Writes the record, whole or not at all: a copy is on the disk before it takes the
    /// old one's place.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let failed = |error: std::io::Error| crate::files::cannot_write(path, &error);
        let name = format!(".{FILE_NAME}.{}.part", std::process::id());
        let part = path.with_file_name(name);
        let written = std::fs::File::create(&part).and_then(|mut file| {
            file.write_all(self.to_toml().as_bytes())?;
            file.sync_all()
        });
        let placed = written.and_then(|()| std::fs::rename(&part, path));
        if placed.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        placed.map_err(failed)
    }

    /// The upload of a file to somebody.
    pub fn of(&self, file: &str, to: To) -> Option<&Uploaded> {
        let same = |one: &&Uploaded| one.sent.file == file && one.sent.to == to;
        self.uploaded.iter().find(same)
    }

    /// How far a file is on its way to somebody.
    pub fn attempt(&self, file: &str, to: To) -> Option<&Attempt> {
        let same = |one: &&Attempt| one.sent.file == file && one.sent.to == to;
        self.attempts.iter().find(same)
    }

    /// Notes how far a file is, in place of what was noted of it before.
    pub fn attempted(&mut self, sent: Sent, stage: Stage) {
        self.forget_attempt(&sent.file, sent.to);
        self.attempts.push(Attempt { sent, stage });
    }

    pub fn forget_attempt(&mut self, file: &str, to: To) {
        let same = |one: &Attempt| one.sent.file == file && one.sent.to == to;
        self.attempts.retain(|one| !same(one));
    }

    /// Notes that a file was uploaded, and no more that it is on its way. The id it had
    /// before is kept among those it was known by.
    pub fn arrived(&mut self, sent: Sent, id: u64, model: Option<u64>, reviewing: bool) {
        self.forget_attempt(&sent.file, sent.to);
        let same = |one: &Uploaded| one.sent.file == sent.file && one.sent.to == sent.to;
        let mut was = Vec::new();
        if let Some(at) = self.uploaded.iter().position(same) {
            let old = self.uploaded.remove(at);
            was = old.was;
            was.push(old.id);
            was.retain(|old| *old != id);
        }
        self.uploaded.push(Uploaded {
            sent,
            id,
            model,
            was,
            reviewing,
        });
    }

    /// Everyone something was uploaded to or is on its way to.
    pub fn owners(&self) -> std::collections::BTreeSet<To> {
        let on_the_way = self.attempts.iter().map(|one| one.sent.to);
        let there = self.uploaded.iter().map(|one| one.sent.to);
        there.chain(on_the_way).collect()
    }

    /// Each id that stands for a file of the folder, with the file: those it has, and those
    /// it had.
    pub fn ids(&self) -> impl Iterator<Item = (u64, &str)> {
        let now = self
            .uploaded
            .iter()
            .map(|one| (one.id, one.sent.file.as_str()));
        let before = self.uploaded.iter().flat_map(|one| {
            let file = one.sent.file.as_str();
            one.was.iter().map(move |id| (*id, file))
        });
        now.chain(before)
    }

    /// Notes that a file has another path now.
    pub fn rename(&mut self, from: &str, to: &str) {
        let attempts = self.attempts.iter_mut().map(|one| &mut one.sent);
        let all = self.uploaded.iter_mut().map(|one| &mut one.sent);
        for sent in all.chain(attempts) {
            if sent.file == from {
                to.clone_into(&mut sent.file);
            }
            if sent.from.as_deref() == Some(from) {
                sent.from = Some(to.to_owned());
            }
        }
    }
}

fn tables<'d>(document: &'d DocumentMut, key: &str) -> Result<Vec<&'d dyn TableLike>, String> {
    match document.get(key) {
        None => Ok(Vec::new()),
        Some(item) => match item.as_array_of_tables() {
            Some(tables) => Ok(tables.iter().map(|table| table as &dyn TableLike).collect()),
            None => Err(format!("`{key}` is not a list of tables")),
        },
    }
}

fn as_id(id: i64) -> Option<u64> {
    let id = u64::try_from(id).ok()?;
    (1..=LARGEST_ID).contains(&id).then_some(id)
}

fn id_of(table: &dyn TableLike, key: &str) -> Option<u64> {
    as_id(table.get(key)?.as_integer()?)
}

fn read_sent(table: &dyn TableLike) -> Result<Sent, String> {
    let text = |key: &str| table.get(key).and_then(Item::as_str).map(str::to_owned);
    let file = text("file").ok_or("an entry names no file")?;
    let needed =
        |key: &str| text(key).ok_or_else(|| format!("the entry of `{file}` has no `{key}`"));
    let from = text("from");
    for path in [Some(&file), from.as_ref()].into_iter().flatten() {
        if let Some(why) = wrong_path(path) {
            return Err(format!("`{path}` is no file of the assets folder: {why}"));
        }
    }
    let sha256 = needed("sha256")?;
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("the `sha256` of `{file}` is none"));
    }
    Ok(Sent {
        to: needed("to")?.parse()?,
        kind: needed("kind")?,
        sha256: sha256.to_ascii_lowercase(),
        from,
        file,
    })
}

fn write_sent(sent: &Sent) -> Table {
    let mut table = Table::new();
    table.insert("file", value(&sent.file));
    table.insert("to", value(sent.to.to_string()));
    if let Some(from) = &sent.from {
        table.insert("from", value(from));
    }
    table.insert("kind", value(&sent.kind));
    table.insert("sha256", value(&sent.sha256));
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(file: &str, to: To) -> Sent {
        Sent {
            file: file.to_owned(),
            to,
            from: None,
            kind: "Image".to_owned(),
            sha256: "ab".repeat(32),
        }
    }

    #[test]
    fn what_is_written_is_read_back_and_is_in_one_order() {
        let (user, group) = (To::User(7), To::Group(42));
        let upload = |file, to, id| Uploaded {
            sent: sent(file, to),
            id,
            model: None,
            was: vec![],
            reviewing: false,
        };
        let mut lock = Lock {
            uploaded: vec![
                upload("images/a \"b\".png", group, 9),
                Uploaded {
                    sent: Sent {
                        from: Some("m/rock.fbx".to_owned()),
                        ..sent("m/rock.mesh", user)
                    },
                    model: Some(70),
                    was: vec![1, 2],
                    reviewing: true,
                    ..upload("", user, 8)
                },
                upload("images/a \"b\".png", user, 7),
            ],
            attempts: vec![
                Attempt {
                    sent: sent("w.png", user),
                    stage: Stage::Waiting("op-1".to_owned()),
                },
                Attempt {
                    sent: sent("s.png", user),
                    stage: Stage::Sending,
                },
                Attempt {
                    sent: sent("m.fbx", user),
                    stage: Stage::Arrived(71),
                },
                Attempt {
                    sent: sent("r.png", user),
                    stage: Stage::Refused("it is \"bad\"".to_owned()),
                },
            ],
        };
        // A quote is in no path: what is not ours to read is refused, not passed over.
        assert!(Lock::parse(&lock.to_toml()).is_err());
        for one in &mut lock.uploaded {
            one.sent.file = one.sent.file.replace('"', "'");
        }
        let text = lock.to_toml();
        lock.uploaded.sort();
        lock.attempts.sort();
        assert_eq!(Lock::parse(&text).unwrap(), lock);
        assert_eq!(Lock::parse(&text).unwrap().to_toml(), text);
        let ids: Vec<_> = lock.ids().collect();
        assert!(ids.contains(&(1, "m/rock.mesh")) && ids.contains(&(8, "m/rock.mesh")));
        lock.rename("m/rock.fbx", "stone.fbx");
        lock.rename("m/rock.mesh", "stone.mesh");
        let moved = lock.of("stone.mesh", user).unwrap();
        assert_eq!(moved.sent.from.as_deref(), Some("stone.fbx"));
    }

    #[test]
    fn a_damaged_record_is_an_error_and_a_missing_one_is_empty() {
        let good = Lock {
            uploaded: vec![],
            attempts: vec![],
        };
        assert_eq!(Lock::parse(&good.to_toml()).unwrap(), good);
        let entry = |more: &str| format!("version = 1\n[[asset]]\n{more}");
        let hash = "0".repeat(64);
        for text in [
            String::new(),
            "version = 2".to_owned(),
            "version = 1\n<<<<<<< HEAD".to_owned(),
            entry("file = \"a\""),
            entry(&format!(
                "file = \"../a\"\nto = \"user 1\"\nkind = \"Image\"\nsha256 = \"{hash}\"\nid = 1"
            )),
            entry(&format!(
                "file = \"a\"\nto = \"user x\"\nkind = \"Image\"\nsha256 = \"{hash}\"\nid = 1"
            )),
            entry(&format!(
                "file = \"a\"\nto = \"user 1\"\nkind = \"Image\"\nsha256 = \"{hash}\"\nid = 0"
            )),
        ] {
            assert!(Lock::parse(&text).is_err(), "{text}");
        }
        let nowhere = std::env::temp_dir().join("pw-no-such-folder/assets.lock.toml");
        assert_eq!(Lock::read(&nowhere).unwrap(), Lock::default());
        assert!(Lock::default().write(&nowhere).is_err());
    }
}
