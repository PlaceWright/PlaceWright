//! What a save would write, kept in one file: changes that are not in the project's files
//! yet, for the next time if the program ends before they are.
//!
//! The file has a line of JSON for each of the project's files, with what it is called, what
//! is in it now by a hash, and how long what it is to hold is; then an empty line, and what
//! they are to hold, one after another. One with no name is the whole place, where the files
//! cannot hold all that was changed.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use placewright_classdata::names::data_type;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::{write_dom, Format};
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{Ref, Variant};
use sha2::{Digest, Sha256};

use super::changes::changed_by_another;
use super::disk::{self, small};
use super::print::quoted;
use super::variant::variant;
use crate::json::{parse, Json};
use crate::Problem;

/// Changes that were kept and not saved.
pub struct Recovered {
    files: BTreeMap<PathBuf, Kept>,
    place: Option<Vec<u8>>,
}

struct Kept {
    /// The hash of what was in the file when the changes were kept. Empty for no file.
    was: String,
    new: Option<Vec<u8>>,
}

fn hash(bytes: Option<&[u8]>) -> String {
    let hex = |bytes| {
        let hash = Sha256::digest(bytes);
        hash.iter().map(|byte| format!("{byte:02x}")).collect()
    };
    bytes.map(hex).unwrap_or_default()
}

/// A whole place as a place file, with all that one can hold.
///
/// What no class is known to have is left out: a binary file has each property for all the
/// instances of a class or for none, and would give it to the others too.
pub fn whole_place(model: &DataModel) -> Result<Vec<u8>, String> {
    let mut dom = WeakDom::new(InstanceBuilder::new("DataModel"));
    let mut copies: HashMap<InstanceId, Ref> = HashMap::from([(model.root(), dom.root_ref())]);
    let all = model.descendants(model.root()).unwrap_or_default();
    for id in &all {
        let (Ok(class), Ok(name), Ok(Some(parent))) =
            (model.class_name(*id), model.name(*id), model.parent(*id))
        else {
            continue;
        };
        let Some(parent) = copies.get(&parent).copied() else {
            continue;
        };
        let held = model.properties(*id).into_iter().flatten();
        let held = held
            .filter(|(name, _)| data_type(&class, name).is_some())
            .filter_map(|(name, value)| Some((name, variant(&class, name, value)?)));
        let copy = InstanceBuilder::new(&*class).with_name(&*name);
        let copy = dom.insert(parent, copy.with_properties(held));
        copies.insert(*id, copy);
    }
    for id in &all {
        let Some(copy) = copies.get(id).copied() else {
            continue;
        };
        for (name, value) in model.properties(*id).into_iter().flatten() {
            let Value::Instance(Some(to)) = value else {
                continue;
            };
            if let (Some(to), Some(of)) = (copies.get(to), dom.get_by_ref_mut(copy)) {
                of.properties.insert(name.into(), Variant::Ref(*to));
            }
        }
    }
    write_dom(&dom, dom.root().children(), Format::Binary)
}

/// Writes what files are to hold, each with what is in it now, and the whole place where
/// the files cannot hold all of it.
pub(crate) fn keep<'a>(
    to: &Path,
    place: Option<&[u8]>,
    files: impl Iterator<Item = (&'a Path, Option<&'a [u8]>, Option<&'a [u8]>)>,
) -> Result<(), Problem> {
    let (mut head, mut all) = (String::new(), Vec::new());
    if let Some(place) = place {
        head += &format!("[\"\", \"\", {}]\n", place.len());
        all.extend_from_slice(place);
    }
    for (path, was, new) in files {
        let length = new.map_or("null".to_owned(), |new| new.len().to_string());
        let (path, was) = (quoted(&path.to_string_lossy()), hash(was));
        head += &format!("[{path}, \"{was}\", {length}]\n");
        all.extend_from_slice(new.unwrap_or_default());
    }
    let mut bytes = (head + "\n").into_bytes();
    bytes.append(&mut all);
    disk::replace(to, &bytes)
}

impl Recovered {
    /// Reads what was kept. None where there is no such file.
    pub fn read(file: &Path) -> Result<Option<Recovered>, Problem> {
        let Some(bytes) = disk::read(file)? else {
            return Ok(None);
        };
        let found = Recovered::parse(&bytes).ok_or_else(|| {
            Problem::new(
                file,
                None,
                "the changes kept in it cannot be read",
                "Take the file away",
            )
        })?;
        Ok((!found.files.is_empty() || found.place.is_some()).then_some(found))
    }

    fn parse(mut bytes: &[u8]) -> Option<Recovered> {
        let mut heads = Vec::new();
        loop {
            let end = bytes.iter().position(|byte| *byte == b'\n')?;
            let (line, rest) = bytes.split_at(end);
            bytes = &rest[1..];
            if line.is_empty() {
                break;
            }
            let node = parse(std::str::from_utf8(line).ok()?).ok()??;
            let Json::Array(items) = &node.value else {
                return None;
            };
            let [path, was, length] = items.as_slice() else {
                return None;
            };
            let length = match &length.value {
                Json::Number(length) => Some(length.parse::<usize>().ok()?),
                _ => None,
            };
            heads.push((PathBuf::from(path.text()?), was.text()?.to_owned(), length));
        }
        let mut files = BTreeMap::new();
        for (path, was, length) in heads {
            let new = match length {
                Some(length) => {
                    let (new, rest) = bytes.split_at_checked(length)?;
                    bytes = rest;
                    Some(new.to_vec())
                }
                None => None,
            };
            files.insert(path, Kept { was, new });
        }
        // The place is no file of the project's.
        let place = files
            .remove(Path::new(""))
            .and_then(|place: Kept| place.new);
        bytes.is_empty().then_some(Recovered { files, place })
    }

    /// The files that are to be made, changed or removed.
    pub fn files(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }

    /// The whole place, where the files cannot hold all of it. It is made of them and of what
    /// is different in this.
    pub fn place(&self) -> Option<&[u8]> {
        self.place.as_deref()
    }

    /// Writes them. Nothing is written if one of them was changed since.
    pub fn write(&self) -> Result<(), Problem> {
        let mut todo = Vec::new();
        for (path, kept) in &self.files {
            let now = disk::read(path)?;
            // One that was written already, before the program ended, is as it is to be.
            if now == kept.new {
                continue;
            }
            let is_other_case = || {
                // To Windows two names that differ in case are one file.
                let mut others = self.files.iter().filter(|(other, _)| *other != path);
                others.any(|(other, of)| {
                    small(other) == small(path) && hash(now.as_deref()) == of.was
                })
            };
            if hash(now.as_deref()) != kept.was && !(kept.was.is_empty() && is_other_case()) {
                return Err(changed_by_another(path));
            }
            todo.push((path, &kept.new));
        }
        disk::in_order(&mut todo, |new| new.is_some());
        for (path, new) in todo {
            match new {
                Some(new) => disk::replace(path, new)?,
                None => {
                    disk::remove(path)?;
                    // A folder with nothing left in it would be an instance.
                    let above = path.ancestors().skip(1);
                    let _ = above
                        .take_while(|folder| std::fs::remove_dir(folder).is_ok())
                        .count();
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_is_read_as_it_was() {
        let (path, old) = (Path::new("a \"b\"\\c.json"), b"old".as_slice());
        let folder = std::env::temp_dir().join(format!("placewright-kept-{}", std::process::id()));
        let file = folder.join("x.changes");
        let all = [
            (path, Some(old), Some(b"new\n\n".as_slice())),
            (Path::new("gone"), Some(old), None),
            (Path::new("more"), None, Some(b"".as_slice())),
        ];
        keep(&file, Some(b"place\n"), all.into_iter()).unwrap();
        let read = Recovered::read(&file).unwrap().unwrap();
        assert_eq!(read.place(), Some(b"place\n".as_slice()));
        assert_eq!(read.files().count(), 3);
        for (path, was, new) in all {
            let kept = &read.files[path];
            assert_eq!(kept.was, hash(was));
            assert_eq!(kept.new.as_deref(), new);
        }
        let mut bytes = std::fs::read(&file).unwrap();
        bytes.pop();
        assert!(Recovered::parse(&bytes).is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
