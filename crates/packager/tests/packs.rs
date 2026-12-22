//! The packager's checks: M8 slices 2 to 4. A place baked into a pack plays as the
//! place file does, Roblox's defaults are mapped to our originals, and each side's
//! pack holds only what that side may.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use placewright_character::Characters;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::{Kind, Loader, Location, MemoryFetch, Pack, Side};
use placewright_packager::{project, Built, Resolution};
use placewright_physics::Physics;
use placewright_script::{OutputLevel, RaycastHit, Runtime, User};

const BUILD: &str = "test-build";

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

/// A folder of its own for a test, under the build folder.
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("packager")
        .join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// The Baseplate, from `PLACEWRIGHT_BASEPLATE` or the repository's `places` folder,
/// or `None` with a note.
fn baseplate() -> Option<PathBuf> {
    let path = std::env::var_os("PLACEWRIGHT_BASEPLATE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/places/01-baseplate/Baseplate.rbxlx")
        });
    if path.is_file() {
        Some(path)
    } else {
        println!("SKIPPED: no Baseplate at {}", path.display());
        None
    }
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

fn bake(project: &project::Project) -> Built {
    let mut steps = Vec::new();
    let built = placewright_packager::build(project, BUILD, &mut |progress| {
        steps.push((progress.step, progress.steps));
    })
    .unwrap();
    let total = steps[0].1;
    assert_eq!(steps.len(), total, "every step is said");
    assert!(steps
        .iter()
        .enumerate()
        .all(|(i, (step, _))| *step == i + 1));
    built
}

/// Reads one asset out of a pack through the loader, as a game reads it.
fn load(pack: &Pack, side: Side, id: &str) -> Vec<u8> {
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    let mut loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()))
        .expect_build(BUILD)
        .expect_side(side);
    loader.request(id);
    loader.poll(0.0).remove(0).result.unwrap()
}

fn classes() -> Rc<placewright_core::ClassDb> {
    Rc::new(placewright_classdata::class_db())
}

/// Plays a place as `placewright run` does, with its one player joining, and gives
/// what it printed and the tree it ended with.
fn play(model: DataModel) -> (Vec<String>, Vec<String>) {
    let output = Rc::new(RefCell::new(Vec::new()));
    let sink = {
        let output = Rc::clone(&output);
        move |level: OutputLevel, text: &str| {
            output.borrow_mut().push(format!("{level:?}: {text}"));
        }
    };
    let model = Rc::new(RefCell::new(model));
    let runtime = Runtime::new(Rc::clone(&model), sink).unwrap();
    let physics = Rc::new(RefCell::new(Physics::new()));
    let mut characters = Characters::new();
    let world = Rc::clone(&physics);
    runtime.set_simulation(move |model, dt| {
        characters.step(&mut model.borrow_mut(), &mut world.borrow_mut(), dt);
    });
    runtime.set_raycast(move |query| {
        let hit = physics.borrow().cast_ray_with(
            query.origin,
            query.direction,
            query.skip,
            query.ignore_water,
        )?;
        Some(RaycastHit {
            instance: hit.part,
            position: hit.point,
            normal: hit.normal,
            distance: hit.distance,
            material: hit.material,
        })
    });
    runtime.start_scripts();
    runtime.add_local_player(&User::default()).unwrap();
    for _ in 0..90 {
        runtime.step(1.0 / 60.0);
    }
    let dump = dump(&model.borrow());
    drop(runtime);
    let lines = output.borrow().clone();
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
    if let Some(place) = baseplate() {
        plays_the_same(&place, "baseplate-plays");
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
    let Some(place) = baseplate() else {
        return;
    };
    let project = project_for(&place, "baseplate-defaults");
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
