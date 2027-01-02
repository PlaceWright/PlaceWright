//! A change goes to the file that states what is changed, and changes nothing else there.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use placewright_classdata::class_db;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_place::{write_dom, Format};
use placewright_project::{read, Changes, Loaded, Problem};
use placewright_testkit::places::{self, classes};
use placewright_testkit::text::{at, get, lines};
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{Attributes, CFrame, Color3, Enum, Matrix3, Ref, Tags, Variant, Vector3};

use crate::problems::project;
use crate::round_trip::{empty, laid_out, options};
use crate::samples::{fixtures, SAMPLES};

fn load(folder: &Path) -> Loaded {
    let project = read(folder).unwrap_or_else(|why| panic!("{why}"));
    project.into_place(&classes()).unwrap()
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to.join(entry.file_name()));
        } else {
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

/// Every file in a folder, and what is in it.
fn contents(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(contents(&path));
        } else {
            let bytes = fs::read(&path).unwrap();
            found.insert(path, bytes);
        }
    }
    found
}

/// Makes one change to the instance at a path.
fn change(
    folder: &Path,
    path: &str,
    make: impl FnOnce(&mut Changes<'_>, &Loaded, InstanceId, &str) -> Result<(), Problem>,
) -> Result<Vec<PathBuf>, Problem> {
    let (loaded, classes) = (load(folder), class_db());
    let id = at(&loaded.model, path);
    let class = loaded.model.class_name(id).unwrap().to_string();
    let mut changes = Changes::new(&classes);
    make(&mut changes, &loaded, id, &class)?;
    changes.write()
}

fn set(
    folder: &Path,
    path: &str,
    name: &str,
    value: impl Into<Variant>,
) -> Result<Vec<PathBuf>, Problem> {
    let value = value.into();
    change(folder, path, |changes, loaded, id, class| {
        changes.set(&loaded.sources[&id], class, name, &value)
    })
}

/// The lines of a file that are not in the other version of it.
fn changed_lines(old: &str, new: &str) -> Vec<String> {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let ends = old[same..].iter().rev().zip(new[same..].iter().rev());
    let after = ends.take_while(|(a, b)| a == b).count();
    let lines = &new[same..new.len() - after];
    lines.iter().map(|line| line.trim().to_owned()).collect()
}

#[test]
fn moving_a_part_changes_only_its_lines() {
    let bytes = places::bytes("19-car-driving/CarDriving.rbxlx");
    let folder = empty("moved");
    laid_out(&bytes, &options("Cars"))
        .write(&folder, false)
        .unwrap();
    let before = contents(&folder);
    let path = "Workspace.Cars.Red Car.Chassis";
    let old = match get(&load(&folder).model, path, "CFrame") {
        Value::CFrame(frame) => frame,
        other => panic!("{other:?}"),
    };
    let row = |row: [f32; 3]| Vector3::new(row[0], row[1], row[2]);
    let [x, y, z] = old.rotation.map(row);
    let frame = |at| CFrame::new(at, Matrix3::new(x, y, z));
    let moved = set(
        &folder,
        path,
        "CFrame",
        frame(Vector3::new(1.5, 2.0, -3.25)),
    )
    .unwrap();
    let [file] = moved.as_slice() else {
        panic!("{moved:?}");
    };
    assert!(file.ends_with("world/Workspace/Cars/Red Car.model.json"));
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    let after = contents(&folder);
    let changed: Vec<_> = after
        .iter()
        .filter(|(path, bytes)| before.get(*path) != Some(*bytes))
        .collect();
    let [(path_of, new)] = changed.as_slice() else {
        panic!("{} files", changed.len());
    };
    let lines = changed_lines(&text(&before[*path_of]), &text(new));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("\"CFrame\": [1.5, 2, -3.25, "));
    // What is there is what importing the moved part would have written.
    set(&folder, path, "CFrame", frame(row(old.position))).unwrap();
    assert_eq!(contents(&folder), before);
}

/// Each instance of each sample is given tags and then its own again, one at a time: the
/// tags are read back on it, and the files end as they were.
#[test]
fn every_instance_of_the_samples_can_be_changed_and_changed_back() {
    let tags = |model: &DataModel, id| {
        let value = model
            .properties(id)
            .unwrap()
            .find(|(name, _)| *name == "Tags");
        let value = value.and_then(|(_, value)| placewright_core::tags::Tags::of(value).cloned());
        let value = value.iter().flat_map(|tags| tags.iter());
        value.map(|tag| tag.to_string()).collect::<Vec<String>>()
    };
    let (mut done, mut refused) = (0, Vec::new());
    for (name, within) in SAMPLES {
        let folder = empty(&format!("changed-{name}"));
        copy(&fixtures().join(name), &folder);
        let mut before = contents(&folder);
        let open = || load(&folder.join(within));
        let loaded = open();
        let before_lines = lines(&loaded.model, true);
        let all = loaded.model.descendants(loaded.model.root()).unwrap();
        let classes = class_db();
        for (index, id) in all.iter().enumerate() {
            let path = loaded.model.full_name(*id).unwrap();
            let class = loaded.model.class_name(*id).unwrap().to_string();
            let own = tags(&loaded.model, *id);
            let mut changes = Changes::new(&classes);
            let new = Variant::from(Tags::from(vec!["New".to_owned()]));
            match changes.set(&loaded.sources[id], &class, "Tags", &new) {
                Ok(()) => {}
                Err(why) => {
                    refused.push(format!("{name} {path}: {}", why.what));
                    continue;
                }
            }
            assert_eq!(changes.files().len(), 1, "{name} {path}");
            changes.write().unwrap();
            let again = open();
            let there = again.model.descendants(again.model.root()).unwrap();
            assert_eq!(tags(&again.model, there[index]), ["New"], "{name} {path}");
            let mut changes = Changes::new(&classes);
            let own_count = own.len();
            let own = Variant::from(Tags::from(own));
            let source = &again.sources[&there[index]];
            changes.set(source, &class, "Tags", &own).unwrap();
            changes.write().unwrap();
            if own_count == 0 {
                assert_eq!(contents(&folder), before, "{name} {path}");
            } else {
                // A list of another length is written anew, in our layout.
                assert_eq!(lines(&open().model, true), before_lines, "{name} {path}");
                before = contents(&folder);
            }
            done += 1;
        }
    }
    assert!(done > 100, "{done}");
    let whys = [".jsonc", "models in XML", "none of its files"];
    for line in &refused {
        assert!(whys.iter().any(|why| line.contains(why)), "{line}");
    }
}

const WORKSPACE: &str = r#"{"name": "P", "tree": {
    "$className": "DataModel",
    "Workspace": {
        "$path": "src",
        "$properties": {"Gravity": 50},
        "Node": {"$className": "Part"}
    }}}
"#;

/// A project whose `Workspace` is the folder `src` with one file.
fn one(name: &str, file: &str, text: &str) -> PathBuf {
    let src = format!("src/{file}");
    let name = &format!("change-{name}");
    project(name, &[("default.project.json", WORKSPACE), (&src, text)])
}

/// What a file of `one` is after a change.
#[track_caller]
fn becomes(name: &str, text: &str, property: &str, value: impl Into<Variant>, expected: &str) {
    let folder = one(name, "A.model.json", text);
    set(&folder, "Workspace.A", property, value).unwrap();
    let new = fs::read_to_string(folder.join("src/A.model.json")).unwrap();
    assert_eq!(new, expected);
    load(&folder);
}

#[test]
fn a_file_keeps_its_layout_and_what_is_not_known() {
    // Tabs, `\r\n`, a comment, a field nobody knows, its order, and a list of many lines.
    let text = "\u{feff}{\r\n\t\"Foo\": [1,2],\r\n\t// a comment\r\n\t\"Properties\": \
                {\r\n\t\t\"Size\": [\r\n\t\t\t1.0,\r\n\t\t\t2.0,\r\n\t\t\t3.0\r\n\t\t],\r\n\t\t\
                \"Anchored\": true\r\n\t},\r\n\t\"ClassName\": \"Part\"\r\n}";
    let size = Vector3::new(1.0, 2.5, 3.0);
    let expected = text.replace("2.0,", "2.5,");
    becomes("layout-1", text, "Size", size, &expected);
    // A new property goes to its place in the order where there is one, or to the end.
    let expected = text.replace("true\r\n", "true,\r\n\t\t\"Transparency\": 0.5\r\n");
    becomes("layout-2", text, "Transparency", 0.5_f32, &expected);
    // One that has its default is no longer stated.
    let expected = text.replace(",\r\n\t\t\"Anchored\": true", "");
    becomes("layout-3", text, "Anchored", false, &expected);
    // The value it has already changes nothing.
    becomes("layout-4", text, "Size", Vector3::new(1.0, 2.0, 3.0), text);
}

#[test]
fn fields_are_put_where_import_puts_them() {
    let bare = "{\"className\": \"Part\"}";
    let stated = "{\"className\": \"Part\", \"properties\": {\n  \"Anchored\": true\n}}";
    becomes("field-1", bare, "Anchored", true, stated);
    becomes("field-2", stated, "Anchored", false, bare);
    let text = "{\n  \"className\": \"Part\",\n  \"children\": []\n}\n";
    let expected = "{\n  \"className\": \"Part\",\n  \"properties\": {\n    \"Anchored\": \
                    true\n  },\n  \"children\": []\n}\n";
    becomes("field-3", text, "Anchored", true, expected);
    let typed = "{\"className\": \"Part\", \"properties\": {\"Size\": {\"Vector3\": [1, 2, 3]}}}";
    let expected = typed.replace("2,", "7,");
    becomes(
        "field-4",
        typed,
        "Size",
        Vector3::new(1.0, 7.0, 3.0),
        &expected,
    );
    let text = "{\"className\": \"Part\", \"properties\": {\"Color\": [0.5, 0.5, 0.5]}}";
    let expected = text.replace("0.5, 0.5]", "1, 0.5]");
    becomes(
        "field-5",
        text,
        "Color",
        Color3::new(0.5, 1.0, 0.5),
        &expected,
    );
}

#[test]
fn attributes_keep_those_that_did_not_change() {
    let text = "{\n  \"className\": \"Part\",\n  \"attributes\": {\n    \"B\": {\"Float64\": \
                1.0},\n    \"A\": \"x\"\n  }\n}\n";
    let all = Attributes::new().with("A", "y").with("B", 1.0);
    becomes(
        "attributes-1",
        text,
        "Attributes",
        all,
        &text.replace("\"x\"", "\"y\""),
    );
    let less = Attributes::new().with("B", 1.0);
    let expected = text.replace(",\n    \"A\": \"x\"", "");
    becomes("attributes-2", text, "Attributes", less, &expected);
    let none = "{\n  \"className\": \"Part\"\n}\n";
    becomes("attributes-3", text, "Attributes", Attributes::new(), none);
    let some = Attributes::new().with("B", 2.0);
    let expected = "{\n  \"className\": \"Part\",\n  \"attributes\": {\n    \"B\": 2\n  }\n}\n";
    becomes("attributes-4", none, "Attributes", some, expected);
}

#[test]
fn a_service_and_a_node_are_changed_in_the_project_file() {
    let folder = one("nodes", "A.luau", "return 1");
    let file = folder.join("default.project.json");
    set(&folder, "Workspace", "Gravity", 60.0_f32).unwrap();
    let expected = WORKSPACE.replace("50", "60");
    assert_eq!(fs::read_to_string(&file).unwrap(), expected);
    set(&folder, "Workspace.Node", "Anchored", true).unwrap();
    let expected = expected.replace(
        "\"Node\": {\"$className\": \"Part\"}",
        "\"Node\": {\"$className\": \"Part\", \"$properties\": {\n            \"Anchored\": \
         true\n        }}",
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), expected);
}

#[test]
fn a_script_is_changed_in_its_text_and_beside_it() {
    let folder = one("script", "A.server.luau", "print(1)\r\nprint(2)\r\n");
    let file = folder.join("src/A.server.luau");
    let (path, meta) = ("Workspace.A", folder.join("src/A.meta.json"));
    set(&folder, path, "Source", "print(1)\nprint(3)\n").unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"print(1)\r\nprint(3)\r\n");
    assert!(set(&folder, path, "Source", "print(1)\nprint(3)\n")
        .unwrap()
        .is_empty());
    set(&folder, path, "Disabled", true).unwrap();
    let text = fs::read_to_string(&meta).unwrap();
    assert_eq!(
        text,
        "{\n  \"properties\": {\n    \"Disabled\": true\n  }\n}\n"
    );
    set(&folder, path, "Disabled", false).unwrap();
    assert!(!meta.exists(), "a meta file that says nothing is removed");
    // Its ending says where it runs, and a meta file says otherwise.
    let plugin = one("plugin", "A.plugin.luau", "");
    set(&plugin, path, "RunContext", Enum::from_u32(0)).unwrap();
    let context = |folder: &Path| get(&load(folder).model, path, "RunContext");
    assert_eq!(context(&plugin), Value::enum_item("RunContext", 0));
    let data = one("data", "A.json", "{\"a\": 1}");
    let problem = set(&data, path, "Source", "return 2").unwrap_err();
    assert!(problem.to_string().contains("made from what"), "{problem}");
}

#[test]
fn files_that_cannot_be_kept_as_they_are_are_refused() {
    for (file, text, words) in [
        ("A.model.jsonc", "{\"className\": \"Part\"}", "comments"),
        (
            "A.rbxmx",
            "<roblox version=\"4\"><Item class=\"Part\" referent=\"a\"><Properties/></Item></roblox>",
            "anew",
        ),
    ] {
        let folder = one("refused", file, text);
        let problem = set(&folder, "Workspace.A", "Anchored", true).unwrap_err();
        assert!(problem.file.ends_with(file), "{problem}");
        assert!(problem.to_string().contains(words), "{problem}");
        assert_eq!(fs::read_to_string(folder.join("src").join(file)).unwrap(), text);
    }
}

#[test]
fn a_file_that_was_changed_meanwhile_is_not_written_over() {
    let folder = one("meanwhile", "A.model.json", "{\"className\": \"Part\"}");
    let (loaded, classes) = (load(&folder), class_db());
    let id = at(&loaded.model, "Workspace.A");
    let mut changes = Changes::new(&classes);
    let yes = Variant::from(true);
    changes
        .set(&loaded.sources[&id], "Part", "Anchored", &yes)
        .unwrap();
    let file = folder.join("src/A.model.json");
    assert_eq!(changes.files().len(), 1);
    assert!(matches!(changes.content(changes.files()[0]), Some(Some(_))));
    fs::write(&file, "{\"className\": \"Model\"}").unwrap();
    let problem = changes.write().unwrap_err();
    assert!(problem.to_string().contains("something else"), "{problem}");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "{\"className\": \"Model\"}"
    );
}

/// A project with an instance in every kind of file.
fn kinds(name: &str) -> PathBuf {
    let text = "{\n  \"className\": \"Model\",\n  \"children\": [\n    {\n      \"name\": \
                \"Part\",\n      \"className\": \"Part\"\n    },\n    {\"className\": \
                \"Decal\"}\n  ]\n}\n";
    let folder = one(name, "Json.model.json", text);
    let model = InstanceBuilder::new("Model").with_child(InstanceBuilder::new("Part"));
    let dom = WeakDom::new(InstanceBuilder::new("Folder").with_child(model));
    let bytes = write_dom(&dom, dom.root().children(), Format::Binary).unwrap();
    fs::write(folder.join("src/Binary.rbxm"), bytes).unwrap();
    fs::write(folder.join("src/Script.luau"), "return 1").unwrap();
    fs::create_dir_all(folder.join("src/Folder")).unwrap();
    fs::write(folder.join("src/Folder/Value.txt"), "x").unwrap();
    folder
}

const PLACES: [&str; 9] = [
    "Workspace",
    "Workspace.Node",
    "Workspace.Json",
    "Workspace.Json.Part",
    "Workspace.Binary",
    "Workspace.Binary.Part",
    "Workspace.Script",
    "Workspace.Folder",
    "Workspace.Folder.Value",
];

#[test]
fn a_reference_is_made_and_taken_back_from_any_file_to_any() {
    let folder = kinds("refer");
    let classes = class_db();
    let pointers = [
        "Workspace",
        "Workspace.Json",
        "Workspace.Json.Part",
        "Workspace.Binary",
        "Workspace.Folder",
    ];
    for from in pointers {
        for (number, to) in PLACES.iter().enumerate() {
            let before = lines(&load(&folder).model, true);
            let point = |to: Option<&str>| {
                let loaded = load(&folder);
                let source = |path: &str| &loaded.sources[&at(&loaded.model, path)];
                let id = at(&loaded.model, from);
                let class = loaded.model.class_name(id).unwrap();
                let new = format!("id-{number}");
                let mut changes = Changes::new(&classes);
                let to = to.map(|to| (source(to), new.as_str()));
                // Any property will do that is a reference for a part, a model and a folder.
                let has_primary = ["Model", "Workspace"].contains(&&*class);
                let name = if has_primary { "PrimaryPart" } else { "Link" };
                changes.refer(source(from), &class, name, to).unwrap();
                changes.write().unwrap();
                name
            };
            let name = point(Some(to));
            let loaded = load(&folder);
            assert!(
                loaded.warnings.is_empty(),
                "{from} {to}: {}",
                loaded.warnings[0]
            );
            let mut stated = loaded.model.properties(at(&loaded.model, from)).unwrap();
            let found = stated.find(|(found, _)| *found == name);
            let found = found.map(|(_, value)| value.clone());
            let wanted = Value::Instance(Some(at(&loaded.model, to)));
            // A property no class has is there, and not as a reference.
            let is_it = if name == "Link" {
                found.is_some()
            } else {
                found == Some(wanted)
            };
            assert!(is_it, "{from} {to}: {found:?}");
            drop(stated);
            point(None);
            let after = lines(&load(&folder).model, true);
            let left = |lines: &[String]| -> Vec<String> {
                let lines = lines.iter().filter(|line| !line.contains("Attributes = "));
                lines.cloned().collect()
            };
            assert_eq!(left(&after), left(&before), "{from} {to}");
        }
    }
}

#[test]
fn an_instance_is_renamed_where_its_name_is_kept() {
    let folder = kinds("rename");
    let rename = |path: &str, name: &str| {
        change(&folder, path, |changes, loaded, id, _| {
            changes.rename(&loaded.sources[&id], name)
        })
    };
    rename("Workspace.Node", "A \"new\" node").unwrap();
    rename("Workspace.Json.Part", "Wheel").unwrap();
    rename("Workspace.Json.Decal", "Picture").unwrap();
    rename("Workspace.Binary.Part", "Wheel").unwrap();
    let model = load(&folder).model;
    for path in [
        "Workspace.A \"new\" node",
        "Workspace.Json.Wheel",
        "Workspace.Json.Picture",
        "Workspace.Binary.Wheel",
    ] {
        at(&model, path);
    }
    for path in ["Workspace.Json", "Workspace.Script", "Workspace.Folder"] {
        let problem = rename(path, "Other").unwrap_err();
        assert!(problem.to_string().contains("Rename the file"), "{problem}");
    }
    let reference = Variant::Ref(Ref::none());
    assert!(set(&folder, "Workspace.Json", "PrimaryPart", reference).is_err());
}
