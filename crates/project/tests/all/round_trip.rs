//! Every fixture place written as a folder and read again is the same tree.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use placewright_classdata::{class_db, other_variant};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::{load, read_dom, Format};
use placewright_project::{read, Folder, Loaded, Options, Project};
use placewright_testkit::places::{self, classes};
use placewright_testkit::process::folder;
use placewright_testkit::text::{self, describe, lines};
use rbx_types::{Attributes, Variant};

use crate::samples::references;

/// An empty folder of a test's own.
pub fn empty(name: &str) -> PathBuf {
    folder(env!("CARGO_TARGET_TMPDIR"), "folders", name)
}

/// Every place of `fixtures/places`, by its path there.
fn fixtures() -> Vec<String> {
    let mut found = Vec::new();
    for folder in fs::read_dir(places::path("")).unwrap() {
        let folder = folder.unwrap();
        if !folder.file_type().unwrap().is_dir() {
            continue;
        }
        for file in fs::read_dir(folder.path()).unwrap() {
            let name = file.unwrap().file_name().into_string().unwrap();
            if name.ends_with(".rbxlx") {
                let folder = folder.file_name().into_string().unwrap();
                found.push(format!("{folder}/{name}"));
            }
        }
    }
    found.sort_unstable();
    found
}

pub fn options(name: &str) -> Options {
    Options {
        name: name.to_owned(),
        ..Options::default()
    }
}

pub fn laid_out(bytes: &[u8], options: &Options) -> Folder {
    Folder::of_place(read_dom(bytes).unwrap(), &class_db(), options)
}

pub fn read_back(folder: &Path) -> Loaded {
    let project = read(folder).unwrap_or_else(|why| panic!("{why}"));
    let loaded = project.into_place(&classes()).unwrap();
    let warnings: Vec<String> = loaded.warnings.iter().map(ToString::to_string).collect();
    assert!(warnings.is_empty(), "{}", warnings.join("\n"));
    loaded
}

/// Whether an instance's children have files or nodes of their own, which are read in the
/// order of their names and not in that of the place.
fn is_split(loaded: &Loaded, id: InstanceId) -> bool {
    let source = &loaded.sources[&id];
    let origins = source.origins().iter();
    source.folder.is_some()
        || origins
            .map(|origin| origin.file.to_string_lossy())
            .any(|file| file.ends_with("default.project.json"))
}

/// A value as text, without the attributes that make references and give ids.
fn told(model: &DataModel, name: &str, value: &Value) -> Option<String> {
    if let (Value::Other(other), "Attributes") = (value, name) {
        if let Some(Variant::Attributes(attributes)) = other_variant(other) {
            let own = attributes
                .iter()
                .filter(|(name, _)| *name != "Rojo_Id" && !name.starts_with("Rojo_Target_"));
            let own: Attributes = own
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            return (!own.is_empty()).then(|| format!("{own:?}"));
        }
    }
    // A script's lines end in `\n` alone, in a folder.
    match (name, value) {
        ("Source", Value::String(text)) => Some(text.replace("\r\n", "\n")),
        // A binary file has a number for each turn by right angles, without the sign of a 0.
        (_, Value::CFrame(_)) => {
            let told = describe(model, value);
            Some(told.replace("-0.0,", "0.0,").replace("-0.0]", "0.0]"))
        }
        _ => Some(describe(model, value)),
    }
}

/// How two trees differ. Compared are the instances, each with its class and its name, by
/// their place in the tree; every property; and every reference, to the same instance. The
/// children of one in `loaded` whose children are files are matched by name, and those of
/// one name by their order; all others by their order alone.
pub fn differences(place: &DataModel, loaded: &Loaded) -> Vec<String> {
    let ours = &loaded.model;
    let mut pairs: Vec<(InstanceId, InstanceId)> = Vec::new();
    let mut found = Vec::new();
    let services = |model: &DataModel| -> BTreeMap<String, InstanceId> {
        let services = model.children(model.root()).unwrap();
        let class = |id: &InstanceId| model.class_name(*id).unwrap().to_string();
        services.iter().map(|id| (class(id), *id)).collect()
    };
    let (theirs, mine) = (services(place), services(ours));
    if theirs.keys().ne(mine.keys()) {
        found.push(format!("services {:?} {:?}", theirs.keys(), mine.keys()));
    }
    let mut left: Vec<_> = theirs
        .iter()
        .filter_map(|(class, id)| Some((*id, *mine.get(class)?)))
        .collect();
    while let Some((a, b)) = left.pop() {
        pairs.push((a, b));
        let (path, other) = (place.full_name(a).unwrap(), ours.full_name(b).unwrap());
        let (class, name) = (place.class_name(a).unwrap(), place.name(a).unwrap());
        // Studio saves no name for some services, and a project file needs one.
        let nameless = &*name == "Instance" && place.parent(a).unwrap() == Some(place.root());
        let named = name == ours.name(b).unwrap() || nameless;
        if class != ours.class_name(b).unwrap() || !named {
            found.push(format!("{class} {path} is {other}"));
            continue;
        }
        let mut theirs = place.children(a).unwrap();
        let mut mine = ours.children(b).unwrap();
        if is_split(loaded, b) {
            theirs.sort_by_key(|id| place.name(*id).unwrap().to_string());
            mine.sort_by_key(|id| ours.name(*id).unwrap().to_string());
        }
        if theirs.len() != mine.len() {
            found.push(format!("{path} has {} and {}", theirs.len(), mine.len()));
        }
        left.extend(theirs.into_iter().zip(mine));
    }
    let same: HashMap<_, _> = pairs.iter().copied().collect();
    for (a, b) in pairs {
        let path = place.full_name(a).unwrap();
        let properties = |model: &DataModel, id| -> BTreeMap<String, String> {
            let properties = model.properties(id).unwrap();
            properties
                .filter_map(|(name, value)| {
                    let told = match value {
                        // By the number of the instance in our tree.
                        Value::Instance(Some(to)) if std::ptr::eq(model, place) => {
                            format!("{:?}", same.get(to))
                        }
                        // No reference, which is what one that is not stated is too.
                        Value::Instance(None) => return None,
                        Value::Instance(to) => format!("{to:?}"),
                        value => told(model, name, value)?,
                    };
                    Some((name.to_owned(), told))
                })
                .collect()
        };
        let (theirs, mine) = (properties(place, a), properties(ours, b));
        for name in theirs.keys().chain(mine.keys()) {
            let (a, b) = (theirs.get(name), mine.get(name));
            if a != b {
                found.push(format!("{path}.{name}: {a:.300?} and {b:.300?}"));
            }
        }
    }
    found.dedup();
    found
}

/// A value in the sound place that is of the wrong type, which a binary file cannot hold.
const WRONG_TYPE: &str = "Expected AudioGate.Threshold to be of type NumberRange";

/// How the place files made of a project differ from the tree read from it. Not compared
/// are references to nothing, and the sign of a zero.
pub fn exported(mut project: Project, tree: &DataModel) -> Vec<String> {
    let before = project.warnings.len();
    let mut found = Vec::new();
    for format in [Format::Binary, Format::Xml] {
        let bytes = match project.place_file(&classes(), format) {
            Ok(bytes) => bytes,
            Err(why) if format == Format::Binary && why.what.contains(WRONG_TYPE) => continue,
            Err(why) => {
                found.push(format!("{format:?}: {why}"));
                continue;
            }
        };
        let place = load(&bytes, &classes()).unwrap();
        let tidy = |model: &DataModel| {
            let mut all = lines(model, true);
            all.retain(|line| !line.ends_with(" = Instance(None)"));
            all.extend(references(model));
            if format == Format::Binary {
                // That of a ViewportFrame is not saved.
                if let Some(warning) = project.warnings.get(before) {
                    assert!(
                        warning.what.contains("CurrentCamera of this ViewportFrame"),
                        "{warning}"
                    );
                    all.retain(|line| !line.contains(" CurrentCamera "));
                }
                // All of a class have a property that one has, and the samples' own, such as
                // `NotAProperty`, have no default that could be told from one stated.
                all.retain(|line| !line.trim_start().starts_with("Not"));
            }
            all.iter()
                .map(|line| line.replace("-0.0", "0.0"))
                .collect::<Vec<_>>()
        };
        let different = text::differences(&tidy(tree), &tidy(&place));
        found.extend(different.iter().map(|what| format!("{format:?}: {what}")));
    }
    found
}

/// Checks every fixture place, and wants nothing found in any.
pub fn on_every_fixture(check: impl Fn(&str, usize) -> Vec<String> + Sync) {
    let fixtures = fixtures();
    assert!(fixtures.len() > 50);
    // Each place takes a while, and none needs another.
    let workers = std::thread::available_parallelism().map_or(1, |count| count.get().min(8));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(file) = fixtures.get(at) else { break };
                let mut found = check(file, at);
                let count = found.len();
                found.truncate(12);
                if count > 0 {
                    let mut wrong = wrong.lock().unwrap();
                    wrong.push(format!("{file}: {count}\n  {}", found.join("\n  ")));
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_fixture_place_is_the_same_tree_again() {
    on_every_fixture(|file, at| {
        let bytes = places::bytes(file);
        let folder = laid_out(&bytes, &options("Place"));
        let again = laid_out(&bytes, &options("Place"));
        let same = folder.files().eq(again.files());
        let to = empty(&format!("place-{at}"));
        folder.write(&to, false).unwrap();
        let place = load(&bytes, &classes()).unwrap();
        let loaded = read_back(&to);
        let mut different = differences(&place, &loaded);
        different.extend(exported(read(&to).unwrap(), &loaded.model));
        if !same {
            different.push("the second time other files".to_owned());
        }
        different
    });
}
