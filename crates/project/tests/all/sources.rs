//! Each instance and each property knows the file it came from, and where in it.

use std::collections::BTreeSet;
use std::fs;

use placewright_core::InstanceId;
use placewright_project::{Loaded, Origin, Place, Step};
use placewright_testkit::text::at;
use serde_json::Value;

use crate::samples::{fixtures, sample, SAMPLES};

/// Where a property is stated, as text: `file`, `file (name)`, `file#a/0/b`, `file@0/1`,
/// with the files as they are in the sample's folder.
fn said(name: &str, loaded: &Loaded, path: &str, property: &str) -> String {
    let id = at(&loaded.model, path);
    let origin = loaded.sources[&id].of(property);
    origin.map_or("nowhere".to_owned(), |origin| written(name, &origin))
}

fn written(name: &str, origin: &Origin) -> String {
    let steps = |steps: &[Step]| {
        let steps = steps.iter().map(|step| match step {
            Step::Field(field) => field.to_string(),
            Step::Item(index) => index.to_string(),
        });
        steps.collect::<Vec<_>>().join("/")
    };
    let root = fs::canonicalize(fixtures().join(name)).unwrap();
    let file = fs::canonicalize(&origin.file).unwrap();
    let file = file.strip_prefix(root).unwrap().to_str().unwrap();
    let file = file.replace('\\', "/");
    match &origin.place {
        Place::File => file,
        Place::FileName => format!("{file} (name)"),
        Place::Json(at) => format!("{file}#{}", steps(at)),
        Place::JsonName(at) => format!("{file}#{} (name)", steps(at)),
        Place::Model(way) => {
            let way: Vec<String> = way.iter().map(usize::to_string).collect();
            format!("{file}@{}", way.join("/"))
        }
    }
}

fn check(name: &str, expected: &[(&str, &str, &str)]) {
    let loaded = sample(name);
    for (path, property, place) in expected {
        let found = said(name, &loaded, path, property);
        assert_eq!(found, *place, "{path}.{property}");
    }
}

#[test]
fn a_property_names_the_file_that_states_it() {
    check(
        "files",
        &[
            // A project file: the name is a field's.
            (
                "Workspace",
                "Gravity",
                "default.project.json#tree/Workspace/$properties/Gravity",
            ),
            (
                "Workspace",
                "Name",
                "default.project.json#tree/Workspace (name)",
            ),
            ("Workspace", "ClassName", "nowhere"),
            (
                "Workspace.zebra",
                "ClassName",
                "default.project.json#tree/Workspace/zebra/$className",
            ),
            // Files of text, and the meta files beside them.
            ("ReplicatedStorage.Plain", "Source", "shared/Plain.lua"),
            ("ReplicatedStorage.Plain", "Name", "shared/Plain.lua (name)"),
            (
                "ReplicatedStorage.Plain",
                "ClassName",
                "shared/Plain.lua (name)",
            ),
            ("ReplicatedStorage.Words", "Contents", "shared/Words.csv"),
            (
                "ReplicatedStorage.Tagged",
                "Tags",
                "shared/Tagged.meta.json#properties/Tags",
            ),
            (
                "ReplicatedStorage.Tagged",
                "Attributes",
                "shared/Tagged.meta.json#attributes",
            ),
            ("ReplicatedStorage.Tagged", "Value", "shared/Tagged.txt"),
            (
                "ReplicatedStorage.Called so",
                "Name",
                "shared/Renamed.meta.json#properties/Name",
            ),
            // A folder that is a script.
            ("ServerScriptService.Boot", "Name", "server/Boot (name)"),
            (
                "ServerScriptService.Boot",
                "Source",
                "server/Boot/init.server.lua",
            ),
            (
                "ServerScriptService.Boot",
                "RunContext",
                "server/Boot/init.server.lua (name)",
            ),
            (
                "ServerScriptService.Package",
                "Tags",
                "server/Package/init.meta.json#properties/Tags",
            ),
            (
                "Workspace.Yard.Shed",
                "ClassName",
                "world/Yard/Shed/init.meta.json#className",
            ),
            // Models, in either way of writing the fields.
            (
                "Workspace.Lamp",
                "ClassName",
                "world/Lamp.model.json#ClassName",
            ),
            (
                "Workspace.Lamp.Post",
                "Size",
                "world/Lamp.model.json#Children/0/Properties/Size",
            ),
            (
                "Workspace.Lamp.Post",
                "Name",
                "world/Lamp.model.json#Children/0/Name",
            ),
            (
                "Workspace.Lamp.Post.PointLight",
                "Range",
                "world/Lamp.model.json#Children/0/Children/0/properties/Range",
            ),
            (
                "Workspace.Lamp.Post.PointLight",
                "Name",
                "world/Lamp.model.json#Children/0/Children/0/className",
            ),
            ("Workspace.Bench", "PrimaryPart", "world/Bench.rbxmx@"),
            (
                "Workspace.Bench",
                "Name",
                "default.project.json#tree/Workspace/Bench (name)",
            ),
            (
                "Workspace.Yard.Old bench",
                "Name",
                "world/Yard/Old bench.rbxmx (name)",
            ),
            (
                "Workspace.Yard.Old bench.Weld",
                "Part0",
                "world/Yard/Old bench.rbxmx@3",
            ),
        ],
    );
}

#[test]
fn the_last_file_to_state_a_property_is_its_origin() {
    check(
        "nested",
        &[
            (
                "ReplicatedStorage.File",
                "Tags",
                "places/main/default.project.json#tree/ReplicatedStorage/File/$properties/Tags",
            ),
            (
                "ReplicatedStorage.Packages.other",
                "Tags",
                "places/main/packages/other.project.json#tree/$properties/Tags",
            ),
            (
                "ReplicatedStorage.Packages.Its own name",
                "Name",
                "places/main/packages/Named/default.project.json#name",
            ),
            (
                "ReplicatedStorage.Packages.Unnamed",
                "Name",
                "places/main/packages/Unnamed/default.project.jsonc (name)",
            ),
            (
                "Workspace",
                "Gravity",
                "places/main/workspace.project.json#tree/$properties/Gravity",
            ),
            // One file has one path, by whichever `$path` it is come to.
            ("ServerStorage.Util", "Source", "shared/Util.luau"),
            (
                "ReplicatedStorage.Shared.Util",
                "Source",
                "shared/Util.luau",
            ),
        ],
    );
    let loaded = sample("nested");
    let file = |path: &str| {
        let source = &loaded.sources[&at(&loaded.model, path)];
        source.of("Source").unwrap().file
    };
    assert_eq!(
        file("ServerStorage.Util"),
        file("ReplicatedStorage.Shared.Util")
    );
}

#[test]
fn a_reference_is_stated_by_its_attribute() {
    check(
        "references",
        &[
            (
                "Workspace.Cart.Axle",
                "Part0",
                "Cart.model.json#children/4/attributes/Rojo_Target_Part0",
            ),
            (
                "ReplicatedStorage.ToProject",
                "Value",
                "default.project.json#tree/ReplicatedStorage/ToProject/$attributes/Rojo_Target_Value",
            ),
            ("Workspace.Crate.Outside", "Value", "Crate.rbxmx@2"),
        ],
    );
}

#[test]
fn an_instance_lists_all_that_made_it() {
    let loaded = sample("files");
    let id = at(&loaded.model, "ServerScriptService.Package");
    let source = &loaded.sources[&id];
    let all: Vec<String> = source
        .origins()
        .iter()
        .map(|origin| written("files", origin))
        .collect();
    assert_eq!(
        all,
        [
            "server/Package",
            "server/Package/init.luau",
            "server/Package/init.meta.json#"
        ]
    );
    let folder = source.folder.as_ref().unwrap();
    assert!(folder.ends_with("files/server/Package"));

    // A new child of a service goes in the folder its `$path` leads to, if it has one.
    let folder = |path: &str| {
        let source = &loaded.sources[&at(&loaded.model, path)];
        source.folder.clone()
    };
    assert!(folder("ReplicatedStorage")
        .unwrap()
        .ends_with("files/shared"));
    assert_eq!(folder("Workspace"), None);

    let keeps = |path: &str| loaded.sources[&at(&loaded.model, path)].keeps_unknown;
    assert_eq!(keeps("Workspace.Yard.Shed"), Some(true));
    assert_eq!(keeps("Workspace.Yard"), None);
}

/// What the steps lead to in a file, if it is JSON without comments.
fn follow(origin: &Origin, steps: &[Step]) -> Option<Value> {
    let text = fs::read_to_string(&origin.file).unwrap();
    let whole: Value = serde_json::from_str(&text).ok()?;
    let found = steps.iter().try_fold(&whole, |value, step| match step {
        Step::Field(name) => value.get(&**name),
        Step::Item(index) => value.get(index),
    });
    Some(
        found
            .unwrap_or_else(|| panic!("nothing at {origin:?}"))
            .clone(),
    )
}

#[test]
fn every_property_of_every_sample_has_a_place_that_is_there() {
    let (mut properties, mut followed) = (0, 0);
    for (name, _) in SAMPLES {
        let loaded = sample(name);
        let all: Vec<InstanceId> = loaded.model.descendants(loaded.model.root()).unwrap();
        for id in all {
            let path = loaded.model.full_name(id).unwrap();
            let source = &loaded.sources[&id];
            assert!(!source.origins().is_empty(), "{name}: {path}");
            for (property, _) in loaded.model.properties(id).unwrap() {
                // Worked out from another, by the place loader.
                let stated = match property {
                    "Color" if source.of(property).is_none() => "BrickColor",
                    "TextureContent" if source.of(property).is_none() => "Texture",
                    "ImageContent" if source.of(property).is_none() => "Image",
                    "AudioContent" if source.of(property).is_none() => "SoundId",
                    "CFrame" if source.of(property).is_none() => "Position",
                    "Material" | "CollisionFidelity" if source.of(property).is_none() => continue,
                    other => other,
                };
                let origin = source
                    .of(stated)
                    .unwrap_or_else(|| panic!("{name}: {path}.{property} is stated nowhere"));
                properties += 1;
                assert!(
                    origin.file.exists(),
                    "{name}: {path}.{property}: {origin:?}"
                );
                if let Place::Json(steps) | Place::JsonName(steps) = &origin.place {
                    followed += usize::from(follow(&origin, steps).is_some());
                }
            }
        }
    }
    assert!(
        properties > 200 && followed > 100,
        "{properties} {followed}"
    );
}

#[test]
fn the_files_that_were_read_are_listed() {
    let loaded = sample("nested");
    let root = fs::canonicalize(fixtures().join("nested")).unwrap();
    let files: BTreeSet<String> = loaded
        .files
        .iter()
        // What was looked for and is not there has no canonical path.
        .filter_map(|file| fs::canonicalize(file).ok())
        .map(|file| {
            file.strip_prefix(&root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/")
        })
        .collect();
    for read in [
        "places/main/default.project.json",
        "places/main/packages",
        "places/main/packages/Named/lib/init.luau",
        "shared",
        "shared/Util.luau",
    ] {
        assert!(files.contains(read), "{read} is not in {files:?}");
    }
    // Left out by a pattern, and beside a project that does not name it.
    for other in [
        "shared/Util.spec.luau",
        "places/main/packages/Named/README.txt",
    ] {
        assert!(!files.contains(other), "{other}");
    }
    let missing = loaded.files.iter().filter(|file| !file.exists());
    let missing: Vec<_> = missing.collect();
    assert_eq!(missing.len(), 1);
    assert!(missing[0].ends_with("places/main/not/there"), "{missing:?}");
}
