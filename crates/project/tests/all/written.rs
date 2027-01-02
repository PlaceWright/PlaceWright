//! How a tree is laid out as files.

use std::collections::BTreeMap;
use std::fs;

use placewright_core::DataModel;
use placewright_place::{load, write_dom, Format};
use placewright_project::{Folder, Options};
use placewright_testkit::places::classes;
use rbx_dom_weak::{InstanceBuilder, WeakDom};
use rbx_types::{Attributes, CFrame, Enum, Matrix3, Ref, SharedString, Variant, Vector3};

use crate::round_trip::{differences, empty, laid_out, options, read_back};

fn new(class: &str, name: &str) -> InstanceBuilder {
    InstanceBuilder::new(class).with_name(name)
}

fn place(services: impl IntoIterator<Item = InstanceBuilder>) -> Vec<u8> {
    let dom = WeakDom::new(new("DataModel", "Place").with_children(services));
    write_dom(&dom, dom.root().children(), Format::Xml).unwrap()
}

fn files(folder: &Folder) -> BTreeMap<String, String> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let files = folder.files();
    files
        .map(|(path, bytes)| (path.to_str().unwrap().replace('\\', "/"), text(bytes)))
        .collect()
}

/// Lays out a place, wants the files of `Workspace` to be these, and the same tree when
/// they are read again.
#[track_caller]
fn makes(name: &str, bytes: &[u8], expected: &[&str]) -> BTreeMap<String, String> {
    let folder = laid_out(bytes, &options(name));
    let to = empty(name);
    folder.write(&to, false).unwrap();
    let place: DataModel = load(bytes, &classes()).unwrap();
    let different = differences(&place, &read_back(&to));
    assert!(different.is_empty(), "{}", different.join("\n"));
    let files = files(&folder);
    let within = |path: &String| path.strip_prefix("world/Workspace/").map(str::to_owned);
    let found: Vec<String> = files.keys().filter_map(within).collect();
    assert_eq!(found, expected);
    files
}

#[test]
fn names_that_no_file_can_have_are_kept_inside() {
    let script = |class: &str, name: &str| new(class, name).with_property("Source", "return 1\n");
    let bytes = place([new("Workspace", "Workspace").with_children([
        new("Part", "Coin").with_property("Transparency", 0.25_f32),
        new("Part", "Coin").with_property("Transparency", 0.5_f32),
        new("Part", "coin").with_child(new("Decal", "Decal")),
        script("Script", "Coin"),
        new("Folder", "Coin").with_child(script("ModuleScript", "a")),
        script("ModuleScript", "Main.server"),
        script("LocalScript", "init"),
        new("Part", "CON"),
        new("Part", "what? / why: <b>"),
        new("Part", ""),
        new("Part", ".git"),
        new("Part", "end. "),
        new("Part", "é ~2 $x"),
        new("Part", &"long ".repeat(50)),
        new("Folder", "Inner").with_children([
            new("Part", "Same"),
            new("Part", "Same"),
            new("Part", "a/b"),
        ]),
    ])]);
    let long = format!("{}_.project.json", "long ".repeat(50)[..79].trim_end());
    let files = makes(
        "names",
        &bytes,
        &[
            "Coin.model.json",
            "Coin~2.project.json",
            "Coin~4/Coin.server.luau",
            "Coin~4/default.project.json",
            "Coin~5/Coin/a.luau",
            "Coin~5/default.project.json",
            "Inner.model.json",
            "Main.server_/Main.server_.luau",
            "Main.server_/default.project.json",
            "_.git.project.json",
            "_.project.json",
            "_CON.project.json",
            "_init/_init.client.luau",
            "_init/default.project.json",
            "coin~3/coin.model.json",
            "coin~3/default.project.json",
            "end._.project.json",
            &long,
            "what_ _ why_ _b_.project.json",
            "é ~2 $x.model.json",
        ],
    );
    assert_eq!(
        files["world/Workspace/Coin~2.project.json"],
        "{\n  \"name\": \"Coin\",\n  \"tree\": {\n    \"$className\": \"Part\",\n    \
         \"$properties\": {\n      \"Transparency\": 0.5\n    }\n  }\n}\n"
    );
    assert_eq!(
        files["world/Workspace/Coin~4/default.project.json"],
        "{\n  \"name\": \"Coin\",\n  \"tree\": {\n    \"$path\": \"Coin.server.luau\"\n  }\n}\n"
    );
}

#[test]
fn a_model_with_scripts_is_a_folder_and_one_without_is_a_file() {
    let script = |class: &str| new(class, class).with_property("Source", "print(1)\r\n");
    let plain = new("Model", "Plain").with_child(new("Folder", "F").with_child(new("Part", "P")));
    let plugin = Enum::from_u32(3);
    let bytes = place([new("Workspace", "Workspace").with_children([
        plain,
        new("Folder", "Empty"),
        new("Model", "Door").with_children([
            new("Part", "Panel"),
            script("Script").with_child(script("ModuleScript")),
            script("LocalScript").with_property("Disabled", true),
            script("Script")
                .with_name("Tool")
                .with_property("RunContext", plugin),
            script("Script")
                .with_name("There")
                .with_property("RunContext", Enum::from_u32(2)),
        ]),
    ])]);
    let files = makes(
        "scripts",
        &bytes,
        &[
            "Door/LocalScript.client.luau",
            "Door/LocalScript.meta.json",
            "Door/Panel.model.json",
            "Door/Script/ModuleScript.luau",
            "Door/Script/init.server.luau",
            "Door/There.meta.json",
            "Door/There.server.luau",
            "Door/Tool.plugin.luau",
            "Door/init.meta.json",
            "Empty.model.json",
            "Plain.model.json",
        ],
    );
    let text = |path: &str| files[&format!("world/Workspace/Door/{path}")].as_str();
    assert_eq!(text("LocalScript.client.luau"), "print(1)\n");
    assert_eq!(text("init.meta.json"), "{\n  \"className\": \"Model\"\n}\n");
    assert_eq!(
        text("There.meta.json"),
        "{\n  \"properties\": {\n    \"RunContext\": \"Client\"\n  }\n}\n"
    );
}

/// References of every kind: to a service, to the top of a file and to a child in one, in
/// a binary file and out of it, and to an instance that had an id already.
#[test]
fn references_are_made_by_ids() {
    let id = |id: &str| Variant::from(Attributes::new().with("Rojo_Id", id));
    let union = new("UnionOperation", "Union").with_property("Anchored", true);
    let part = new("Part", "Part").with_property("Attributes", id("mine"));
    let copy = new("Part", "Copy").with_property("Attributes", id("twice"));
    let twin = new("Part", "Twin").with_property("Attributes", id("twice"));
    let weld = |name: &str, a: Ref, b: Ref| {
        new("Weld", name)
            .with_property("Part0", Variant::Ref(a))
            .with_property("Part1", Variant::Ref(b))
    };
    let point =
        |name: &str, to: Ref| new("ObjectValue", name).with_property("Value", Variant::Ref(to));
    let (u, p, c) = (union.referent(), part.referent(), copy.referent());
    let inner = new("Part", "Inner");
    let i = inner.referent();
    let workspace = new("Workspace", "Workspace");
    let w = workspace.referent();
    let binary = new("Model", "Binary");
    let b = binary.referent();
    let stale = Attributes::new()
        .with("Rojo_Target_Value", "gone")
        .with("Kept", 1.5);
    let bytes = place([workspace.with_children([
        part,
        copy,
        twin,
        binary
            .with_property("PrimaryPart", Variant::Ref(i))
            .with_children([
                union,
                inner,
                weld("Within", u, i),
                weld("Out", u, p),
                point("Top", b),
            ]),
        point("In", i),
        point("Service", w),
        point("None", Ref::none()).with_property("Attributes", Variant::from(stale)),
        weld("Ours", p, c),
    ])]);
    let files = makes(
        "references",
        &bytes,
        &[
            "Binary.rbxm",
            "Copy.model.json",
            "In.model.json",
            "None.model.json",
            "Ours.model.json",
            "Part.model.json",
            "Service.model.json",
            "Twin.model.json",
        ],
    );
    let text = |name: &str| files[&format!("world/Workspace/{name}.model.json")].as_str();
    assert!(text("Ours").contains("\"Rojo_Target_Part0\": \"mine\""));
    assert!(!text("Copy").contains("twice") && text("Twin").contains("twice"));
    assert!(!text("None").contains("Rojo_Target"));
    assert!(files["default.project.json"].contains("\"$id\": "));
}

#[test]
fn numbers_are_short_and_what_json_cannot_say_is_binary() {
    let mut frame = CFrame::new(Vector3::new(0.1, -0.0, 1e30), Matrix3::identity());
    frame.orientation.x.x = 0.333_333_34;
    let part = |name: &str| new("Part", name);
    let bytes = place([new("Workspace", "Workspace").with_children([
        part("Number").with_property("CFrame", frame),
        part("NoNumber").with_property("Transparency", f32::NAN),
        new("MeshPart", "Mesh").with_property(
            "PhysicalConfigData",
            SharedString::new(b"CSGPHS\0\0\0\0BLOCK".to_vec()),
        ),
        new("IntValue", "Large").with_property("Value", i64::MAX),
        new("NumberValue", "Fine").with_property("Value", 0.1_f64 + 0.2),
        new("StringValue", "Text").with_property("Value", "a\"\\\né"),
    ])]);
    let expected = [
        "Fine.model.json",
        "Large.model.json",
        "Mesh.model.json",
        "NoNumber.rbxm",
        "Number.model.json",
        "Text.model.json",
    ];
    let files = makes("numbers", &bytes, &expected);
    assert!(files["world/Workspace/Number.model.json"]
        .contains("\"CFrame\": [0.1, -0, 1e+30, 0.33333334, 0, 0, 0, 1, 0, 0, 0, 1]"));
    assert!(files["world/Workspace/Fine.model.json"].contains("0.30000000000000004"));
    assert!(files["world/Workspace/Large.model.json"].contains("9223372036854775807"));
}

#[test]
fn a_very_deep_model_is_binary() {
    let mut deep = new("Part", "P");
    for _ in 0..400 {
        deep = new("Model", "M").with_child(deep);
    }
    let bytes = place([new("Workspace", "Workspace").with_child(deep)]);
    makes("deep", &bytes, &["M.rbxm"]);
}

#[test]
fn loose_parts_are_counted_and_grouped_only_when_asked() {
    let parts = (0..3).map(|at| new("Part", "Part").with_property("Transparency", at as f32 / 4.0));
    let holder = new("Part", "Holder").with_child(new("Script", "Script"));
    let first = new("Model", "parts");
    let all = parts.chain([holder, first]);
    let bytes = place([new("Workspace", "Workspace").with_children(all)]);
    let plain = laid_out(&bytes, &options("Place"));
    assert_eq!(plain.loose_parts, 3);
    assert!(files(&plain).contains_key("world/Workspace/Part~3.project.json"));
    let grouped = Options {
        group_loose_parts: true,
        ..options("Place")
    };
    let grouped = laid_out(&bytes, &grouped);
    assert_eq!(grouped.loose_parts, 0);
    let files = files(&grouped);
    let model = &files["world/Workspace/Parts2.model.json"];
    assert_eq!(model.matches("\"Transparency\"").count(), 2);
    assert!(files.contains_key("world/Workspace/Holder/Script.server.luau"));
    assert!(!files.keys().any(|path| path.contains('~')));
}

#[test]
fn a_folder_with_anything_in_it_is_left_alone_unless_told() {
    let bytes = place([new("Workspace", "Workspace").with_child(new("Part", "Part"))]);
    let folder = laid_out(&bytes, &options("Place"));
    let to = empty("not-empty");
    let (part, other) = (
        to.join("world/Workspace/Part.model.json"),
        to.join("src/Other.luau"),
    );
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "return 1").unwrap();
    let problem = folder.write(&to, false).unwrap_err();
    assert!(problem.to_string().contains("not empty"), "{problem}");
    assert!(!part.exists());
    assert_eq!(folder.changes(&to).len(), 2);
    assert_eq!(
        folder.write(&to, true).unwrap(),
        std::slice::from_ref(&other)
    );
    assert!(part.exists() && other.exists());
    assert!(folder.changes(&to).is_empty());
    let left = fs::read_dir(part.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1, "nothing is left beside what was written");
}
