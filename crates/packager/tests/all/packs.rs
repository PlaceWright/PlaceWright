//! The packager's checks: M8 slices 2 to 4. A place baked into a pack plays as the
//! place file does, Roblox's defaults are mapped to our originals, and each side's
//! pack holds only what that side may.

use crate::common;

use std::path::{Path, PathBuf};

use common::{bake, load, load_all, BUILD};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::{Kind, Pack, Side};
use placewright_packager::{project, Resolution};
use placewright_script::User;
use placewright_testkit::places::{baseplate_file, classes, BASEPLATE_VARIABLE};
use placewright_testkit::unions;
use placewright_testkit::world::World;

/// A place with a script of each kind, a module, a part that falls, a default
/// texture and a reference nothing stands for.
const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="W">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="F">
      <Properties>
        <string name="Name">Floor</string>
        <bool name="Anchored">true</bool>
        <Vector3 name="size"><X>64</X><Y>1</Y><Z>64</Z></Vector3>
      </Properties>
      <Item class="Texture" referent="T">
        <Properties>
          <Content name="Texture"><url>rbxassetid://6372755229</url></Content>
        </Properties>
      </Item>
      <Item class="Decal" referent="D">
        <Properties>
          <Content name="Texture"><url>rbxassetid://123456</url></Content>
        </Properties>
      </Item>
    </Item>
    <Item class="Part" referent="B">
      <Properties>
        <string name="Name">Box</string>
        <CoordinateFrame name="CFrame">
          <X>0</X><Y>20</Y><Z>0</Z>
          <R00>1</R00><R01>0</R01><R02>0</R02>
          <R10>0</R10><R11>1</R11><R12>0</R12>
          <R20>0</R20><R21>0</R21><R22>1</R22>
        </CoordinateFrame>
      </Properties>
    </Item>
    <Item class="Script" referent="WS">
      <Properties>
        <string name="Name">Spinner</string>
        <ProtectedString name="Source"><![CDATA[
local floor = workspace.Floor
task.wait(0.5)
floor.Color = Color3.new(1, 0, 0)
print("spun", workspace.Box.Position.Y < 20)
]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
  <Item class="ReplicatedStorage" referent="RS">
    <Properties><string name="Name">ReplicatedStorage</string></Properties>
    <Item class="ModuleScript" referent="M">
      <Properties>
        <string name="Name">Words</string>
        <ProtectedString name="Source"><![CDATA[return { hello = "hello from a module" }]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
  <Item class="ServerScriptService" referent="SSS">
    <Properties><string name="Name">ServerScriptService</string></Properties>
    <Item class="Script" referent="S">
      <Properties>
        <string name="Name">Secret</string>
        <ProtectedString name="Source"><![CDATA[
local words = require(game:GetService("ReplicatedStorage").Words)
print(words.hello)
game:GetService("Players").PlayerAdded:Connect(function(player)
    print("joined", player.Name)
end)
local marker = Instance.new("Part")
marker.Name = "Marker"
marker.Anchored = true
marker.Parent = workspace
]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
  <Item class="StarterPlayer" referent="SP">
    <Properties><string name="Name">StarterPlayer</string></Properties>
    <Item class="StarterPlayerScripts" referent="SPS">
      <Properties><string name="Name">StarterPlayerScripts</string></Properties>
      <Item class="LocalScript" referent="L">
        <Properties>
          <string name="Name">Hello</string>
          <ProtectedString name="Source"><![CDATA[print("client side")]]></ProtectedString>
        </Properties>
      </Item>
    </Item>
  </Item>
  <Item class="Players" referent="P">
    <Properties><string name="Name">Players</string></Properties>
  </Item>
  <Item class="Lighting" referent="LI">
    <Properties><string name="Name">Lighting</string></Properties>
  </Item>
</roblox>
"#;

/// A folder of its own for a test.
fn folder(name: &str) -> PathBuf {
    common::folder("packager", name)
}

/// A project of one place, read back from its file.
fn project_for(place: &Path, name: &str) -> project::Project {
    let dir = folder(name);
    let file = dir.join(project::FILE_NAME);
    let place = place.to_string_lossy().replace('\\', "/");
    std::fs::write(
        &file,
        format!(
            "[game]\nname = \"{name}\"\n\n[[places]]\nid = 7\nfile = \"{place}\"\n\n\
             [outputs]\nstandalone = true\nclient = true\nserver = true\n"
        ),
    )
    .unwrap();
    project::read(&file).unwrap()
}

/// The test place, in a folder of the test's own: tests run at once.
fn test_place(test: &str) -> PathBuf {
    let path = folder(&format!("place-{test}")).join("Test.rbxlx");
    std::fs::write(&path, PLACE).unwrap();
    path
}

/// Plays a place as `placewright run` does, with its one player joining, and gives
/// what it printed and the tree it ended with.
fn play(model: DataModel) -> (Vec<String>, Vec<String>) {
    let world = World::over(model);
    let runtime = &world.runtime;
    placewright_simulation::attach(runtime, |_, _| true);
    runtime.start_scripts();
    runtime.add_local_player(&User::default()).unwrap();
    world.steps(90);
    let dump = dump(&world.model.borrow());
    let output = world.output.borrow();
    let lines = output
        .iter()
        .map(|(level, text)| format!("{level:?}: {text}"))
        .collect();
    (lines, dump)
}

/// Every instance and every property it holds, by full name, with references by
/// full name and a script's source left out: it is text in one tree and bytecode in
/// the other.
fn dump(model: &DataModel) -> Vec<String> {
    let name = |id: InstanceId| model.full_name(id).unwrap_or_default();
    let mut lines = Vec::new();
    for id in model.descendants(model.root()).unwrap() {
        let class = model.class_name(id).unwrap();
        let mut properties: Vec<String> = model
            .properties(id)
            .unwrap()
            .filter(|(property, _)| *property != "Source")
            .map(|(property, value)| {
                let value = match value {
                    Value::Instance(target) => format!("-> {:?}", target.map(name)),
                    Value::Other(other) => {
                        format!("{:?}", placewright_classdata::wire::encode_other(other))
                    }
                    value => format!("{value:?}"),
                };
                format!("{property} = {value}")
            })
            .collect();
        properties.sort();
        lines.push(format!("{} ({class}) {}", name(id), properties.join("; ")));
    }
    lines
}

/// Whether any script in a tree holds source text.
fn has_source_text(model: &DataModel) -> Vec<String> {
    model
        .descendants(model.root())
        .unwrap()
        .into_iter()
        .filter(|&id| {
            model
                .properties(id)
                .unwrap()
                .any(|(property, value)| property == "Source" && matches!(value, Value::String(_)))
        })
        .map(|id| model.full_name(id).unwrap())
        .collect()
}

fn plays_the_same(place: &Path, name: &str) {
    let project = project_for(place, name);
    let built = bake(&project);
    let raw = placewright_place::load(&std::fs::read(place).unwrap(), &classes()).unwrap();
    let baked = load(
        &built.server,
        Side::Server,
        &placewright_assets::content::place_id(7),
    );
    let baked = placewright_assets::content::read_place(&baked, &classes()).unwrap();
    assert_eq!(dump(&raw), dump(&baked), "the baked place is the place");
    assert!(
        has_source_text(&baked).is_empty(),
        "every script is bytecode"
    );
    let (raw_output, raw_end) = play(raw);
    let (baked_output, baked_end) = play(baked);
    assert_eq!(raw_output, baked_output);
    assert_eq!(raw_end, baked_end);
    assert!(
        !raw_output.iter().any(|line| line.starts_with("Error")),
        "{raw_output:?}"
    );
}

#[test]
fn a_baked_place_plays_as_its_place_file_does() {
    plays_the_same(&test_place("plays"), "plays");
}

#[test]
fn the_baked_baseplate_plays_as_its_place_file_does() {
    plays_the_same(
        &baseplate_file(std::env::var_os(BASEPLATE_VARIABLE)),
        "baseplate-plays",
    );
}

/// The project's CSV file is a table in the place, asked after the place's own.
#[test]
fn the_games_translations_are_a_table_in_each_place() {
    let mut project = project_for(&test_place("translated"), "translated");
    let sheet = "Key,Source,de\nHi,Hello,Hallo\nBye,Goodbye,Tschüss\n";
    let file = folder("translated").join("words.csv");
    std::fs::write(&file, sheet).unwrap();
    project.translations = Some("words.csv".into());
    let built = bake(&project);
    let id = placewright_assets::content::place_id(7);
    let baked = load(&built.server, Side::Server, &id);
    let baked = placewright_assets::content::read_place(&baked, &classes()).unwrap();
    let world = World::over(baked);
    world.runtime.run_source(
        "test",
        r#"
        local service = game:GetService("LocalizationService")
        local own = Instance.new("LocalizationTable")
        own:SetEntry("Hi", "de", "Servus")
        own.Parent = service
        local all = service:GetTranslatorForLocaleAsync("de")
        print(all:FormatByKey("Bye"), all:Translate(game, "Goodbye"), #service:GetChildren())
        "#,
    );
    world.steps(3);
    let output = world.output.borrow();
    let last = output.last().map(|(_, text)| text.as_str());
    assert_eq!(last, Some("Tschüss Tschüss 2"), "{output:?}");

    std::fs::write(&file, "nothing here").unwrap();
    let error = placewright_packager::build(&project, BUILD, &mut |_| {}).unwrap_err();
    assert!(error.contains("no column named Key or Source"), "{error}");
}

/// The other tests bake quickly: a build for players is the same game, made smaller.
#[test]
fn a_build_for_players_is_a_quick_bake_made_smaller() {
    let project = project_for(&test_place("small"), "small");
    let quick = bake(&project);
    let small = placewright_packager::build(&project, BUILD, &mut |_| {}).unwrap();
    for (small, quick, side) in [
        (&small.client, &quick.client, Side::Client),
        (&small.server, &quick.server, Side::Server),
    ] {
        let (index, other) = (&small.index, &quick.index);
        assert_eq!(index.aliases, other.aliases);
        assert!(index.assets.keys().eq(other.assets.keys()));
        let size = |pack: &Pack| pack.pieces.values().map(Vec::len).sum::<usize>();
        assert!(size(small) < size(quick), "{side:?}");
        let (small, quick) = (load_all(small, side), load_all(quick, side));
        for ((id, asset), (small, quick)) in index.assets.iter().zip(small.iter().zip(&quick)) {
            if asset.kind == Kind::Image {
                let decode = |bytes: &[u8]| placewright_pack::image::decode(bytes).unwrap();
                assert!(decode(small) == decode(quick), "{id}");
            } else {
                assert!(small == quick, "{id}");
            }
        }
    }
}

#[test]
fn the_test_place_prints_what_its_scripts_say() {
    let raw = placewright_place::load(PLACE.as_bytes(), &classes()).unwrap();
    let (output, _) = play(raw);
    assert_eq!(
        output,
        [
            "Print: hello from a module",
            "Print: joined Player",
            "Print: spun true"
        ]
    );
}

#[test]
fn the_baseplate_needs_nothing_of_roblox() {
    let project = project_for(
        &baseplate_file(std::env::var_os(BASEPLATE_VARIABLE)),
        "baseplate-defaults",
    );
    let built = bake(&project);
    let report = &built.places[0];
    assert_eq!(report.unresolved().count(), 0, "{report}");
    assert!(report.not_carried.is_empty(), "{report}");
    // Every default it names is mapped to our own image.
    let replaced: Vec<_> = report
        .references
        .iter()
        .filter(|r| matches!(r.resolution, Resolution::Replaced(_)))
        .collect();
    assert_eq!(replaced.len(), 7, "{report}");
    for reference in replaced {
        let Resolution::Replaced(id) = reference.resolution else {
            unreachable!()
        };
        assert_eq!(
            built.client.index.resolve(&reference.reference).unwrap().0,
            id
        );
    }
    for pack in [&built.game, &built.client, &built.server] {
        assert!(placewright_packager::build::check(&pack.index).is_empty());
    }
}

#[test]
fn a_reference_nothing_stands_for_is_reported() {
    let built = bake(&project_for(&test_place("unresolved"), "unresolved"));
    let unresolved: Vec<_> = built.places[0].unresolved().collect();
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].reference, "rbxassetid://123456");
    assert_eq!(
        unresolved[0].used_by,
        ["Workspace.Floor.Decal.TextureContent"]
    );
    assert!(built.client.index.resolve("rbxassetid://123456").is_none());
    assert!(built
        .client
        .index
        .resolve("rbxassetid://6372755229")
        .is_some());
}

#[test]
fn the_server_pack_has_no_images_or_sounds_and_the_client_pack_no_server_scripts() {
    let built = bake(&project_for(&test_place("sides"), "sides"));
    let kinds =
        |pack: &Pack| -> Vec<Kind> { pack.index.assets.values().map(|asset| asset.kind).collect() };
    let server = kinds(&built.server);
    assert!(!server
        .iter()
        .any(|k| matches!(k, Kind::Image | Kind::Sound | Kind::Font)));
    assert!(server.contains(&Kind::Place));
    let client = kinds(&built.client);
    assert!(!client
        .iter()
        .any(|k| matches!(k, Kind::ServerScript | Kind::Place)));
    assert!(client.contains(&Kind::Image));
    assert!(client.contains(&Kind::Font));
    for pack in [&built.game, &built.client, &built.server] {
        assert!(placewright_packager::build::check(&pack.index).is_empty());
    }

    // The client's view of the place holds no server script's code, and no source
    // text at all: its one client script is bytecode.
    let view = load(
        &built.client,
        Side::Client,
        &placewright_assets::content::place_view_id(7),
    );
    let view = placewright_assets::content::read_place(&view, &classes()).unwrap();
    assert!(view.service("ServerScriptService").is_none());
    let names: Vec<String> = view
        .descendants(view.root())
        .unwrap()
        .into_iter()
        .filter(|&id| view.properties(id).unwrap().any(|(p, _)| p == "Source"))
        .map(|id| view.full_name(id).unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "ReplicatedStorage.Words",
            "StarterPlayer.StarterPlayerScripts.Hello"
        ]
    );
    assert!(has_source_text(&view).is_empty());
    // Nor does any piece of the client pack hold the server script, whose bytecode
    // would carry its names as they are written.
    for bytes in built.client.pieces.values() {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains("PlayerAdded") && !text.contains("Marker"));
    }
}

#[test]
fn a_script_that_does_not_compile_stops_the_build_and_is_named() {
    let path = folder("broken").join("Broken.rbxlx");
    std::fs::write(
        &path,
        PLACE.replace("print(\"client side\")", "print(\"client side\""),
    )
    .unwrap();
    let project = project_for(&path, "broken-project");
    let error = placewright_packager::build(&project, BUILD, &mut |_| {}).unwrap_err();
    assert!(
        error.contains("StarterPlayer.StarterPlayerScripts.Hello does not compile"),
        "{error}"
    );
}

#[test]
fn a_union_becomes_a_mesh_on_both_sides_and_one_that_cannot_is_told_of() {
    let dir = folder("place-unions");
    let place = dir.join("Test.rbxl");
    std::fs::write(&place, unions::place()).unwrap();
    let project = project_for(&place, "unions");
    let assets = project.assets_folder();
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("777.rbxm"), unions::asset()).unwrap();
    let built = bake(&project);
    assert_eq!(built.boxes.len(), 1, "{:?}", built.boxes);
    assert!(built.boxes[0].starts_with("place 7: Workspace.Lost is drawn"));
    let start = "placewright://unions/";
    let named = |pack: &Pack| -> Vec<String> {
        let ids = pack.index.assets.keys().filter(|id| id.starts_with(start));
        ids.cloned().collect()
    };
    // The two are of the same parts, so they are one mesh.
    let ids = named(&built.game);
    assert_eq!(ids.len(), 1);
    for (pack, side) in [(&built.client, Side::Client), (&built.server, Side::Server)] {
        assert_eq!(named(pack), ids);
        assert!(!load(pack, side, &ids[0]).is_empty());
    }
    // The file of parts itself goes to nobody, and is not called one nobody uses.
    assert!(built.game.index.resolve("rbxassetid://777").is_none());
    let said = placewright_packager::assets::report(&built.assets).join("\n");
    assert!(!said.contains("777"), "{said}");
}
