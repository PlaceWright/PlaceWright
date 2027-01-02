//! A project laid over a place file, as Rojo syncs one into an open place.

use std::fs;
use std::path::{Path, PathBuf};

use placewright_core::{DataModel, Value};
use placewright_project::{alone, open_over, Opened, Place, Problem};
use placewright_testkit::places::{self, classes, find, BASEPLATE};
use placewright_testkit::process::folder;
use placewright_testkit::text::{at, differences, get, lines};

use crate::round_trip::{exported, on_every_fixture};
use crate::samples::fixtures;

/// A world with something of each kind in it.
const WORLD: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="W"><Properties>
      <string name="Name">Workspace</string><float name="Gravity">50</float></Properties>
    <Item class="Terrain" referent="T"><Properties>
        <string name="Name">Terrain</string></Properties></Item>
    <Item class="Part" referent="P"><Properties>
        <string name="Name">Floor</string>
        <bool name="Anchored">true</bool>
        <float name="Transparency">0.5</float>
        <CoordinateFrame name="CFrame"><X>1</X><Y>2</Y><Z>3</Z>
          <R00>0</R00><R01>0</R01><R02>1</R02><R10>0</R10><R11>1</R11><R12>0</R12>
          <R20>-1</R20><R21>0</R21><R22>0</R22></CoordinateFrame></Properties>
      <Item class="Decal" referent="D"><Properties>
          <string name="Name">Paint</string></Properties></Item></Item>
    <Item class="ObjectValue" referent="O"><Properties>
        <string name="Name">ToOld</string><Ref name="Value">X</Ref></Properties></Item>
    <Item class="ObjectValue" referent="O2"><Properties>
        <string name="Name">ToFloor</string><Ref name="Value">P</Ref></Properties></Item>
  </Item>
  <Item class="ReplicatedStorage" referent="R"><Properties>
      <string name="Name">ReplicatedStorage</string></Properties>
    <Item class="Folder" referent="S"><Properties>
        <string name="Name">Shared</string></Properties>
      <Item class="ModuleScript" referent="X"><Properties>
          <string name="Name">Old</string><string name="Source">return 1</string>
        </Properties></Item>
      <Item class="ModuleScript" referent="M"><Properties>
          <string name="Name">Kept</string><string name="Source">return "world"</string>
        </Properties></Item>
      <Item class="Folder" referent="N"><Properties>
          <string name="Name">New</string></Properties></Item>
    </Item>
    <Item class="Folder" referent="A"><Properties>
        <string name="Name">Art</string></Properties></Item>
  </Item>
</roblox>"#;

/// A folder with the world, a project whose `tree` this is, and some files.
fn project(name: &str, tree: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = folder(env!("CARGO_TARGET_TMPDIR"), "over", name);
    let root = format!(r#"{{ "name": "over", "tree": {tree} }}"#);
    let own = [
        ("World.rbxlx", WORLD),
        ("default.project.json", root.as_str()),
    ];
    for (file, text) in own.iter().chain(files) {
        let file = dir.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    dir
}

fn laid(dir: &Path) -> Opened {
    opened(dir, &dir.join("World.rbxlx")).unwrap_or_else(|why| panic!("{why}"))
}

fn opened(project: &Path, world: &Path) -> Result<Opened, Problem> {
    open_over(project, Some(world), &classes())
}

fn world() -> DataModel {
    placewright_place::load(WORLD.as_bytes(), &classes()).unwrap()
}

/// The sample game `code-only`: the tree of its place file, with these lines more.
#[test]
fn code_over_a_place_adds_the_code_and_leaves_the_world() {
    let found = alone(&fixtures().join("code-only"));
    let opened = found.open(&classes()).unwrap_or_else(|why| panic!("{why}"));
    assert!(opened.warnings.is_empty(), "{:?}", opened.warnings);

    let mut found = lines(&opened.model, true);
    let mut expected = lines(&places::load(BASEPLATE), true);
    let line = |lines: &[String], text: &str| lines.iter().position(|line| line == text);
    // The project states one property of a part of the world.
    let part = line(&found, "  [Part] Baseplate").unwrap();
    let stated = "    Transparency = Number(0.25)";
    found.remove(part + line(&found[part..], stated).expect("the property"));
    for (service, folder, count) in [
        ("ReplicatedStorage", "Shared", 1),
        ("ServerScriptService", "Code", 1),
    ] {
        // The code is last in its service, and is what the files hold.
        let added = line(&found, &format!("  [Folder] {folder}")).unwrap();
        let code = &found[added..];
        let end = code.iter().position(|line| line.starts_with('['));
        let code = &code[..end.unwrap_or(code.len())];
        let scripts = code.iter().filter(|line| line.contains("Script] "));
        assert_eq!(scripts.count(), count, "{code:?}");
        assert!(code.iter().any(|line| line.contains("Source = ")));
        let head = line(&expected, &format!("[{service}] {service}")).unwrap() + 1;
        let next = expected[head..].iter().position(|l| l.starts_with('['));
        let at = next.map_or(expected.len(), |next| head + next);
        expected.splice(at..at, code.iter().cloned());
    }
    assert!(
        found == expected,
        "{}",
        differences(&expected, &found).join("\n")
    );
}

#[test]
fn a_project_of_nothing_leaves_the_place_as_it_is() {
    let dir = project("nothing", r#"{ "$className": "DataModel" }"#, &[]);
    for file in [
        BASEPLATE,
        places::TERRAIN,
        "08-constraints/Constraints.rbxlx",
    ] {
        let opened = opened(&dir, &places::path(file)).unwrap();
        let (left, right) = (lines(&places::load(file), true), lines(&opened.model, true));
        assert!(
            left == right,
            "{file}: {}",
            differences(&left, &right).join("\n")
        );
    }
}

/// How the place files made of a project over its world differ from the place that is
/// opened.
fn as_files(project: &Path, world: &Path) -> Vec<String> {
    let opened = opened(project, world).unwrap_or_else(|why| panic!("{why}"));
    let mut found = alone(project);
    found.world = Some(world.to_owned());
    exported(found.read(&classes()).unwrap(), &opened.model)
}

fn is_exported(project: &Path, world: &Path) {
    let different = as_files(project, world);
    assert!(different.is_empty(), "{}", different.join("\n"));
}

#[test]
fn the_sample_is_exported_with_its_world() {
    let game = fixtures().join("code-only");
    is_exported(&game, &places::path(BASEPLATE));
}

#[test]
fn every_place_is_exported_as_the_world_of_a_project() {
    let dir = project(
        "exported",
        r#"{ "$className": "DataModel",
            "Workspace": { "$properties": { "Gravity": 90 } },
            "ServerStorage": { "Rules": { "$className": "Folder" } } }"#,
        &[],
    );
    on_every_fixture(|file, _| as_files(&dir, &places::path(file)));
}

/// References of each side to what is only on the other, or on both.
#[test]
fn references_across_the_two_are_kept() {
    let dir = project(
        "across",
        r#"{ "$className": "DataModel",
            "Workspace": {
                "Floor": { "$className": "Part", "$id": "floor",
                    "New": { "$className": "Attachment", "$id": "new" } },
                "ToFloor": { "$className": "ObjectValue" },
                "ToOld": { "$className": "ObjectValue",
                    "$attributes": { "Rojo_Target_Value": "new" } },
                "Mine": { "$className": "ObjectValue",
                    "$attributes": { "Rojo_Target_Value": "floor" } } } }"#,
        &[],
    );
    let world = dir.join("World.rbxlx");
    let model = laid(&dir).model;
    let leads = |from: &str, to: &str| {
        let to = Value::Instance(Some(at(&model, to)));
        assert_eq!(get(&model, from, "Value"), to, "{from}");
    };
    leads("Workspace.ToFloor", "Workspace.Floor");
    leads("Workspace.ToOld", "Workspace.Floor.New");
    leads("Workspace.Mine", "Workspace.Floor");
    is_exported(&dir, &world);
}

/// What the project states by one property and the world by another that is the same.
#[test]
fn one_value_has_one_property_whichever_side_states_it() {
    let dir = project(
        "views",
        r#"{ "$className": "DataModel", "Workspace": {
            "Part": { "$className": "Part", "$properties": {
                "Position": [7, 8, 9], "BrickColor": { "BrickColor": 23 },
                "AssemblyLinearVelocity": [0, 5, 0] },
                "Decal": { "$className": "Decal", "$properties": {
                    "Texture": "rbxassetid://2" } } },
            "Code": { "$className": "Script", "$properties": { "Enabled": false } },
            "Corner": { "$className": "UICorner", "$properties": {
                "CornerRadius": { "UDim": [0, 3] } } } } }"#,
        &[],
    );
    let item = |class: &str, name: &str, states: &str, holds: &str| {
        format!(
            r#"<Item class="{class}" referent="{name}"><Properties>
                <string name="Name">{name}</string>{states}</Properties>{holds}</Item>"#
        )
    };
    let decal = r#"<Content name="TextureContent"><uri>rbxassetid://1</uri></Content>"#;
    let decal = item("Decal", "Decal", decal, "");
    let part = r#"<CoordinateFrame name="CFrame"><X>1</X><Y>2</Y><Z>3</Z>
          <R00>0</R00><R01>0</R01><R02>1</R02><R10>0</R10><R11>1</R11><R12>0</R12>
          <R20>-1</R20><R21>0</R21><R22>0</R22></CoordinateFrame>
          <Color3uint8 name="Color3uint8">4278190080</Color3uint8>
          <Vector3 name="Velocity"><X>1</X><Y>1</Y><Z>1</Z></Vector3>"#;
    let corner = r#"<UDim name="TopLeftRadius"><S>0</S><O>1</O></UDim>"#;
    let inside = [
        item("Part", "Part", part, &decal),
        item(
            "Script",
            "Code",
            r#"<bool name="Disabled">false</bool>"#,
            "",
        ),
        item("UICorner", "Corner", corner, ""),
    ]
    .concat();
    let world = dir.join("World.rbxlx");
    let workspace = item("Workspace", "Workspace", "", &inside);
    fs::write(
        &world,
        format!(r#"<roblox version="4">{workspace}</roblox>"#),
    )
    .unwrap();
    let model = laid(&dir).model;
    let of = |name| get(&model, "Workspace.Part", name);
    assert_eq!(of("Position"), Value::Vector3([7.0, 8.0, 9.0]));
    assert_eq!(
        of("AssemblyLinearVelocity"),
        Value::Vector3([0.0, 5.0, 0.0])
    );
    let Value::CFrame(frame) = of("CFrame") else {
        panic!()
    };
    assert_eq!(frame.rotation[0], [0.0, 0.0, 1.0]);
    let Value::Color3([_, _, blue]) = of("Color") else {
        panic!()
    };
    assert!(blue > 0.5);
    let texture = get(&model, "Workspace.Part.Decal", "TextureContent");
    assert_eq!(texture, Value::Content(Some("rbxassetid://2".into())));
    assert_eq!(get(&model, "Workspace.Code", "Disabled"), Value::Bool(true));
    let radius = get(&model, "Workspace.Corner", "TopLeftRadius");
    let Value::UDim(radius) = radius else {
        panic!()
    };
    assert_eq!(radius.offset, 3);
    is_exported(&dir, &world);
}

#[test]
fn what_the_project_does_not_know_goes_under_a_path_and_stays_elsewhere() {
    let dir = project(
        "unknown",
        r#"{ "$className": "DataModel",
            "ReplicatedStorage": { "Shared": { "$path": "shared" } } }"#,
        &[("shared/Kept.luau", "return 'project'")],
    );
    let opened = laid(&dir);
    let model = &opened.model;
    assert!(find(model, "ReplicatedStorage.Art").is_some());
    assert!(find(model, "ReplicatedStorage.Shared.Old").is_none());
    assert!(find(model, "ReplicatedStorage.Shared.New").is_none());
    assert_eq!(
        get(model, "ReplicatedStorage.Shared.Kept", "Source"),
        Value::String("return 'project'".into())
    );
    // A reference to what is gone is none, and another still leads where it did.
    assert_eq!(
        get(model, "Workspace.ToOld", "Value"),
        Value::Instance(None)
    );
    let floor = Value::Instance(Some(at(model, "Workspace.Floor")));
    assert_eq!(get(model, "Workspace.ToFloor", "Value"), floor);

    let [warning] = opened.warnings.as_slice() else {
        panic!("{:?}", opened.warnings);
    };
    let text = warning.to_string();
    assert!(text.contains(r#"left out: "Old", "New""#), "{text}");
    assert!(text.contains("$ignoreUnknownInstances"), "{text}");
}

#[test]
fn what_a_file_states_of_unknown_instances_is_done() {
    let node = |states: &str| {
        format!(
            r#"{{ "$className": "DataModel",
                "ReplicatedStorage": {{ "$ignoreUnknownInstances": false,
                    "Shared": {{ "$path": "shared"{states} }} }} }}"#
        )
    };
    let module = ("shared/Rules.luau", "return {}");
    let keeps = r#", "$ignoreUnknownInstances": true"#;
    let meta = (
        "shared/init.meta.json",
        r#"{ "ignoreUnknownInstances": true }"#,
    );
    for (name, states, files) in [
        ("stated", keeps, &[module][..]),
        ("meta", "", &[module, meta][..]),
    ] {
        let opened = laid(&project(name, &node(states), files));
        let model = &opened.model;
        assert!(find(model, "ReplicatedStorage.Shared.Old").is_some());
        assert!(find(model, "ReplicatedStorage.Shared.Rules").is_some());
        assert!(find(model, "ReplicatedStorage.Art").is_none());
        // It was asked for, so nothing is said of it.
        assert!(opened.warnings.is_empty(), "{:?}", opened.warnings);
    }
}

#[test]
fn a_service_and_the_terrain_are_never_taken_away() {
    let dir = project(
        "services",
        r#"{ "$className": "DataModel", "$ignoreUnknownInstances": false,
            "Workspace": { "$ignoreUnknownInstances": false } }"#,
        &[],
    );
    let model = laid(&dir).model;
    assert!(find(&model, "ReplicatedStorage.Shared.Old").is_some());
    let workspace = model.service("Workspace").unwrap();
    assert_eq!(model.children(workspace).unwrap().len(), 1);
    places::terrain(&model);
}

#[test]
fn a_nested_project_with_no_path_keeps_what_it_does_not_know() {
    let dir = project(
        "nested",
        r#"{ "$className": "DataModel",
            "ReplicatedStorage": { "Shared": { "$path": "inner" } } }"#,
        &[(
            "inner/default.project.json",
            r#"{ "name": "inner", "tree": { "$className": "Folder",
                "Rules": { "$className": "Folder" } } }"#,
        )],
    );
    let model = laid(&dir).model;
    assert!(find(&model, "ReplicatedStorage.Shared.Old").is_some());
    assert!(find(&model, "ReplicatedStorage.Shared.Rules").is_some());
}

#[test]
fn what_both_have_is_the_places_with_what_the_project_states() {
    let dir = project(
        "both",
        r#"{ "$className": "DataModel",
            "Workspace": { "$properties": { "Gravity": 90 },
                "Floor": { "$className": "Part",
                    "$properties": { "Position": [7, 8, 9], "Transparency": 0 } } } }"#,
        &[],
    );
    let opened = laid(&dir);
    let model = &opened.model;
    assert_eq!(get(model, "Workspace", "Gravity"), Value::Number(90.0));
    let of = |name| get(model, "Workspace.Floor", name);
    assert_eq!(of("Anchored"), Value::Bool(true));
    assert_eq!(of("Transparency"), Value::Number(0.0));
    assert!(find(model, "Workspace.Floor.Paint").is_some());
    // The position is the project's, and the way it faces the place's.
    let was = world();
    let (Value::CFrame(now), Value::CFrame(before)) =
        (of("CFrame"), get(&was, "Workspace.Floor", "CFrame"))
    else {
        panic!("no CFrame");
    };
    assert_eq!(now.position, [7.0, 8.0, 9.0]);
    assert_eq!(now.rotation, before.rotation);

    // It has both files, and each property is where it is stated.
    let source = &opened.sources[&at(model, "Workspace.Floor")];
    let file = |property: &str| {
        let origin = source.of(property).unwrap();
        origin.file.file_name().unwrap().to_owned()
    };
    assert_eq!(file("Anchored"), "World.rbxlx");
    assert_eq!(file("Transparency"), "default.project.json");
    assert_eq!(source.origins()[0].place, Place::Model(vec![0, 1]));
    let paint = &opened.sources[&at(model, "Workspace.Floor.Paint")];
    assert_eq!(paint.origins()[0].place, Place::Model(vec![0, 1, 0]));
    assert!(opened
        .files
        .iter()
        .any(|file| file.ends_with("World.rbxlx")));
}

#[test]
fn one_of_another_class_is_another_instance_and_alike_ones_pair_in_order() {
    let value = |text: &str| {
        format!(
            r#"{{ "ClassName": "StringValue", "Name": "Same",
                "Properties": {{ "Value": "{text}" }} }}"#
        )
    };
    let children = format!(
        r#"{{ "ClassName": "Folder", "Children": [{}, {}, {}] }}"#,
        value("a"),
        value("b"),
        value("c")
    );
    let dir = project(
        "alike",
        r#"{ "$className": "DataModel",
            "ReplicatedStorage": {
                "Art": { "$className": "Model" },
                "Alike": { "$path": "alike.model.json" } } }"#,
        &[("alike.model.json", &children)],
    );
    let item = |n: u32| {
        format!(
            r#"<Item class="StringValue" referent="V{n}"><Properties>
                <string name="Name">Same</string><string name="Value">{n}</string>
                </Properties><Item class="Folder" referent="F{n}"><Properties>
                <string name="Name">In{n}</string></Properties></Item></Item>"#
        )
    };
    let world = format!(
        r#"<roblox version="4"><Item class="ReplicatedStorage" referent="R"><Properties>
            <string name="Name">ReplicatedStorage</string></Properties>
            <Item class="Folder" referent="A"><Properties><string name="Name">Art</string>
            </Properties></Item>
            <Item class="Folder" referent="B"><Properties><string name="Name">Alike</string>
            </Properties>{}{}</Item></Item></roblox>"#,
        item(1),
        item(2)
    );
    fs::write(dir.join("World.rbxlx"), world).unwrap();
    let model = laid(&dir).model;
    let storage = model.service("ReplicatedStorage").unwrap();
    let names: Vec<(String, String)> = model
        .children(storage)
        .unwrap()
        .into_iter()
        .map(|id| {
            (
                model.class_name(id).unwrap().to_string(),
                model.name(id).unwrap().to_string(),
            )
        })
        .collect();
    let expected = [("Folder", "Art"), ("Folder", "Alike"), ("Model", "Art")];
    assert_eq!(names, expected.map(|(a, b)| (a.to_owned(), b.to_owned())));
    let alike = model
        .children(at(&model, "ReplicatedStorage.Alike"))
        .unwrap();
    let values: Vec<Value> = alike
        .iter()
        .map(|id| model.get(*id, "Value").unwrap())
        .collect();
    assert_eq!(values, ["a", "b", "c"].map(|v| Value::String(v.into())));
}

#[test]
fn what_cannot_be_a_world_says_so() {
    let dir = project("refused", r#"{ "$className": "DataModel" }"#, &[]);
    fs::write(dir.join("Notes.rbxlx"), "notes").unwrap();
    fs::write(
        dir.join("model.project.json"),
        r#"{ "name": "m", "tree": { "$className": "Folder" } }"#,
    )
    .unwrap();
    let here = "default.project.json";
    for (project, world, at, words) in [
        (here, "None.rbxlx", "None.rbxlx", "cannot be read"),
        (
            here,
            "Notes.rbxlx",
            "Notes.rbxlx",
            "the world cannot be taken",
        ),
        (
            here,
            "model.project.json",
            "model.project.json",
            "this is a project",
        ),
        (
            "World.rbxlx",
            "World.rbxlx",
            "World.rbxlx",
            "holds its own world",
        ),
        (
            "model.project.json",
            "World.rbxlx",
            "model.project.json",
            "is a model",
        ),
    ] {
        let Err(problem) = opened(&dir.join(project), &dir.join(world)) else {
            panic!("{project} was laid over {world}");
        };
        assert!(problem.to_string().contains(words), "{problem}");
        assert!(problem.file.ends_with(at), "{problem}");
    }
}

#[test]
fn a_place_played_by_itself_has_the_world_its_game_gives_it() {
    let dir = project("alone", r#"{ "$className": "DataModel" }"#, &[]);
    fs::write(
        dir.join("placewright.toml"),
        "name = \"A\"\n[[places]]\nfile = \"default.project.json\"\nworld = \"World.rbxlx\"\n",
    )
    .unwrap();
    let found = alone(&dir);
    assert_eq!(found.world, Some(dir.join("World.rbxlx")));
    let opened = found.open(&classes()).unwrap();
    assert!(find(&opened.model, "Workspace.Floor.Paint").is_some());
}

/// A project that scales a text the world has unwrapped, as Rojo's sets it in Studio.
#[test]
fn what_a_property_sets_along_with_it_is_set_over_the_world() {
    let dir = project(
        "pulls",
        r#"{ "$className": "DataModel", "ReplicatedStorage": {
            "Scaled": { "$className": "TextLabel", "$properties": { "TextScaled": true } },
            "Plain": { "$className": "TextLabel", "$properties": { "TextWrapped": false } } } }"#,
        &[],
    );
    let label = |name: &str, on: bool| {
        format!(
            r#"<Item class="TextLabel" referent="{name}"><Properties>
                <string name="Name">{name}</string><bool name="TextScaled">{on}</bool>
                <bool name="TextWrapped">{on}</bool></Properties></Item>"#
        )
    };
    let world = format!(
        r#"<roblox version="4"><Item class="ReplicatedStorage" referent="R"><Properties>
            <string name="Name">ReplicatedStorage</string></Properties>{}{}</Item></roblox>"#,
        label("Scaled", false),
        label("Plain", true),
    );
    let file = dir.join("World.rbxlx");
    fs::write(&file, world).unwrap();
    let model = laid(&dir).model;
    for (name, is) in [("Scaled", true), ("Plain", false)] {
        for property in ["TextScaled", "TextWrapped"] {
            let path = format!("ReplicatedStorage.{name}");
            assert_eq!(get(&model, &path, property), Value::Bool(is), "{path}");
        }
    }
    is_exported(&dir, &file);
}
