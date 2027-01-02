//! A copy of a place for the program that plays it: the same place again, with the scripts
//! that have files as those are by then.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::Unions;
use placewright_project::{alone, Copying, Opened};

use crate::round_trip::{empty, on_every_fixture};

/// Copies a place and opens the copy. `each` is told of each time the copying rests.
fn copied(opened: &Opened, place: &Path, to: &Path, mut each: impl FnMut()) -> Opened {
    let mut copying = Copying::new(&opened.model, place);
    let copied = loop {
        let source = |id| opened.sources.get(&id);
        let done = copying.go_on(&opened.model, source, || false).unwrap();
        each();
        if let Some(done) = done {
            break done;
        }
    };
    std::fs::write(to, copied.bytes(&Unions::default())).unwrap();
    let mut alone = alone(place);
    alone.copy = Some(to.to_owned());
    alone.open(opened.model.class_db()).unwrap()
}

/// The tree in words, an instance on each line, with what it names by their lines.
fn lines(model: &DataModel) -> Vec<String> {
    let mut all = model.descendants(model.root()).unwrap();
    // Two readings may have the services in two orders.
    let top = |id: InstanceId| {
        let mut at = id;
        while let Ok(Some(above)) = model
            .parent(at)
            .map(|it| it.filter(|it| *it != model.root()))
        {
            at = above;
        }
        model.name(at).unwrap()
    };
    all.sort_by_key(|id| top(*id));
    let at: HashMap<InstanceId, usize> = all.iter().enumerate().map(|(n, id)| (*id, n)).collect();
    let line = |id: &InstanceId| {
        let mut stored: Vec<String> = model
            .properties(*id)
            .unwrap()
            .map(|(name, value)| match value {
                Value::Instance(to) => format!("{name}={:?}", to.and_then(|to| at.get(&to))),
                value => format!("{name}={value:?}"),
            })
            .collect();
        stored.sort();
        let parent = model.parent(*id).unwrap();
        let (class, name) = (model.class_name(*id).unwrap(), model.name(*id).unwrap());
        let parent = parent.and_then(|parent| at.get(&parent));
        let stored = stored
            .join(", ")
            .replace("-0.0,", "0.0,")
            .replace("-0.0]", "0.0]");
        format!("{class} {name} in {parent:?}: {stored}")
    };
    all.iter().map(line).collect()
}

#[test]
fn a_copy_of_every_fixture_place_is_the_same_place() {
    let classes = || Rc::new(placewright_classdata::class_db());
    on_every_fixture(|name, _| {
        let place = placewright_testkit::places::path(name);
        let opened = alone(&place).open(&classes()).unwrap();
        let file = empty(&format!("copy-{}", name.replace(['/', '.'], "-"))).join("tree");
        let again = copied(&opened, &place, &file, || ());
        std::fs::remove_file(&file).unwrap();
        let (ours, theirs) = (lines(&opened.model), lines(&again.model));
        assert_eq!(again.numbers.len(), ours.len());
        let differs = ours.iter().zip(&theirs).filter(|(a, b)| a != b);
        let differs = differs.map(|(a, b)| format!("{name}: {a:.400}\n  is {b:.400}"));
        let count = (ours.len() != theirs.len())
            .then(|| format!("{name}: {} are {}", ours.len(), theirs.len()));
        count.into_iter().chain(differs).take(10).collect()
    });
}

/// A project of a script, a part of a model file, and a module made of JSON.
fn project(name: &str) -> PathBuf {
    let folder = empty(name);
    std::fs::create_dir_all(folder.join("src")).unwrap();
    let write = |file: &str, text: &str| std::fs::write(folder.join(file), text).unwrap();
    write(
        "default.project.json",
        r#"{ "name": "p", "tree": { "$className": "DataModel",
            "ServerScriptService": { "$path": "src" },
            "Workspace": { "Door": { "$path": "Door.model.json" } } } }"#,
    );
    write("src/Main.server.luau", "print('one')\r\n");
    write("src/list.json", "[1]");
    write("Door.model.json", r#"{ "ClassName": "Part" }"#);
    folder
}

#[test]
fn a_script_in_a_copy_is_as_its_file_is_and_all_else_as_it_was_copied() {
    let folder = project("copy-of-project");
    let classes = Rc::new(placewright_classdata::class_db());
    let mut opened = alone(&folder).open(&classes).unwrap();
    let find = |model: &DataModel, class: &str| model.instances_of(class).next().unwrap();
    // What is changed and not saved.
    let door = find(&opened.model, "Part");
    opened
        .model
        .set(door, "Transparency", Value::Number(0.5))
        .unwrap();
    let file = folder.join("copy");
    let first = copied(&opened, &folder, &file, || ());
    let text = |opened: &Opened, class: &str| {
        let id = find(&opened.model, class);
        opened.model.get(id, "Source").unwrap()
    };
    assert_eq!(text(&first, "Script"), "print('one')\n".into());
    // Then files are written, of which the script's alone counts.
    std::fs::write(folder.join("src/Main.server.luau"), "print('two')").unwrap();
    std::fs::write(
        folder.join("Door.model.json"),
        r#"{ "ClassName": "Model" }"#,
    )
    .unwrap();
    let mut from = alone(&folder);
    from.copy = Some(file);
    let again = from.open(&classes).unwrap();
    assert_eq!(text(&again, "Script"), "print('two')".into());
    assert_eq!(text(&again, "ModuleScript"), text(&opened, "ModuleScript"));
    let copy = find(&again.model, "Part");
    let seen = again.model.get(copy, "Transparency");
    assert_eq!(seen.unwrap(), Value::Number(0.5));
    assert_eq!(again.numbers[&copy], door.number() as u64);
    // Each still has its file, and it is the script's that is to be watched.
    let script = folder.join("src/Main.server.luau");
    let script = placewright_project::whole(&script);
    assert_eq!(again.files.iter().collect::<Vec<_>>(), [&script]);
    let at = again.sources[&find(&again.model, "Script")].of("Source");
    assert_eq!(*at.unwrap().file, *script);
    assert!(again.sources[&copy].origins()[0]
        .file
        .ends_with("Door.model.json"));
    std::fs::remove_dir_all(folder).unwrap();
}
