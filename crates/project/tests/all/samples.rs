//! The sample projects of `fixtures/projects`: what we read from each is the place Rojo
//! built from it, kept beside its folder. To build one again after a change:
//! `rojo build fixtures/projects/<name> -o fixtures/projects/<name>.rbxlx`.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use placewright_core::{DataModel, Value};
use placewright_place::load;
use placewright_project::{read, Loaded};
use placewright_testkit::places::classes;
use placewright_testkit::text::{differences, lines};

use crate::round_trip::exported;

/// Each sample, and where its project is in its folder.
pub const SAMPLES: [(&str, &str); 6] = [
    ("files", ""),
    ("nested", "places/main"),
    ("references", ""),
    ("rules", ""),
    ("terrain", ""),
    ("values", ""),
];

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/projects")
}

pub fn sample(name: &str) -> Loaded {
    let (_, within) = SAMPLES.iter().find(|(known, _)| *known == name).unwrap();
    let project = read(&fixtures().join(name).join(within)).unwrap_or_else(|why| panic!("{why}"));
    project.into_place(&classes()).unwrap()
}

/// Every reference in a tree, as the numbers of both instances in the tree's order: two
/// instances of one name are not told apart by their names.
pub fn references(model: &DataModel) -> Vec<String> {
    let all = model.descendants(model.root()).unwrap();
    let numbers: HashMap<_, _> = all.iter().enumerate().map(|(at, id)| (*id, at)).collect();
    let mut found = Vec::new();
    for (at, id) in all.iter().enumerate() {
        for (name, value) in model.properties(*id).unwrap() {
            if let Value::Instance(Some(to)) = value {
                found.push(format!("{at:05} {name} -> {}", numbers[to]));
            }
        }
    }
    found.sort_unstable();
    found
}

/// How two trees differ: in their instances, in order, and every property and reference.
fn different(left: &DataModel, right: &DataModel) -> Vec<String> {
    let mut found = differences(&lines(left, true), &lines(right, true));
    found.extend(differences(&references(left), &references(right)));
    found
}

#[test]
fn a_sample_is_the_place_rojo_builds() {
    for (name, _) in SAMPLES {
        let built = fs::read(fixtures().join(name).with_extension("rbxlx")).unwrap();
        let different = different(&load(&built, &classes()).unwrap(), &sample(name).model);
        assert!(
            different.is_empty(),
            "{name}: Rojo's place is left, what we read is right\n{}",
            different.join("\n")
        );
    }
}

#[test]
fn a_sample_is_the_same_place_in_one_file() {
    for (name, within) in SAMPLES {
        let project = fixtures().join(name).join(within);
        let different = exported(read(&project).unwrap(), &sample(name).model);
        assert!(different.is_empty(), "{name}:\n{}", different.join("\n"));
    }
}

#[test]
fn every_sample_is_in_the_list() {
    let entries = fs::read_dir(fixtures()).unwrap().map(Result::unwrap);
    // A whole game is no sample of Rojo's format, but of ours: its places are its own test's.
    let folders = entries.filter(|entry| {
        let path = entry.path();
        path.is_dir() && !path.join("placewright.toml").is_file()
    });
    let mut names: Vec<_> = folders.map(|entry| entry.file_name()).collect();
    names.sort_unstable();
    assert_eq!(names, SAMPLES.map(|(name, _)| name));
}
