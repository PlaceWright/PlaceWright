//! The assets step of the packager: finding what a project's places and scripts name,
//! the files supplied for it, and those reaching the packs. Every id and file is made
//! up.

use crate::common;

use std::path::Path;

use common::{find, load, look, supply, BUILD};
use placewright_pack::{ids, image, Kind, Side};
use placewright_packager::assets::{self, FileType, Seen, Status};
use placewright_packager::{inspect, project, AssetKind, Project};
use placewright_testkit::animations::{GRAPH, RAISE};
use placewright_testkit::files;

const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="W">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="F">
      <Properties><string name="Name">Floor</string></Properties>
      <Item class="Texture" referent="T">
        <Properties>
          <Content name="Texture"><url>rbxassetid://6372755229</url></Content>
        </Properties>
      </Item>
      <Item class="Decal" referent="D">
        <Properties>
          <Content name="Texture"><url>http://www.roblox.com/asset/?id=501</url></Content>
        </Properties>
      </Item>
      <Item class="Sound" referent="S">
        <Properties>
          <string name="Name">Ding</string>
          <Content name="SoundId"><url>rbxassetid://502</url></Content>
        </Properties>
      </Item>
    </Item>
    <Item class="Script" referent="C">
      <Properties>
        <string name="Name">Main</string>
        <ProtectedString name="Source"><![CDATA[local decal = workspace.Floor.Decal
decal.Texture = "rbxassetid://501"
local model = game:GetService("InsertService"):LoadAsset(503)
local score = 1234567890
decal.Texture = "rbxassetid://" .. pick(score)]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
</roblox>
"#;

/// A project of one place, in a folder of its own under the build folder.
fn project_in(name: &str, more: &str) -> Project {
    common::project_in(&common::folder("assets", name), PLACE, "", more)
}

fn png() -> Vec<u8> {
    image::encode_png(2, 2, &[200; 16]).unwrap()
}

/// One second of quiet at 100 samples a second, 8 bits each.
fn wav() -> Vec<u8> {
    let mut out = b"RIFF\x88\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    out.extend(100u32.to_le_bytes());
    out.extend(100u32.to_le_bytes());
    out.extend(b"\x01\0\x08\0data\x64\0\0\0");
    out.extend([128; 100]);
    out
}

fn build(project: &Project) -> Result<placewright_packager::Built, String> {
    placewright_packager::build_with(project, BUILD, image::Effort::Bare, &mut |_| {})
}

#[test]
fn each_asset_is_listed_once_with_every_use() {
    let project = project_in("list", "");
    let list = look(&project);
    let ids: Vec<_> = list.iter().map(|asset| asset.id().unwrap()).collect();
    assert_eq!(ids, [501, 502, 503, 6372755229]);

    // Written two ways, in a property and in a script: one asset.
    let decal = find(&list, 501);
    assert_eq!(decal.status, Status::Missing);
    assert_eq!(decal.kinds.iter().collect::<Vec<_>>(), [&AssetKind::Image]);
    assert_eq!(
        decal.uses_text(),
        "used by Workspace.Floor.Decal.TextureContent, script Workspace.Main:2"
    );
    assert!(!decal.is_possible());
    let model = find(&list, 503);
    assert!(model.is_possible() && model.kinds.contains(&AssetKind::Model));
    assert!(matches!(find(&list, 6372755229).status, Status::Ours(_)));

    let report = inspect(&project.place_path(&project.places[0])).unwrap().1;
    assert_eq!(
        report.made[0].to_string(),
        "Workspace.Main:5: the id is a result of `pick`, which is only known as the game runs"
    );
    let text = report.to_string();
    assert!(
        text.contains("  possible: rbxassetid://503 (script Workspace.Main:3)\n"),
        "{text}"
    );
}

#[test]
fn files_named_for_ids_are_picked_up_by_what_they_hold() {
    let project = project_in("folder", "\n[assets]\nfolder = \"files\"\n");
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert!(project.assets_folder().ends_with("files"));
    // A wrong extension, none, one no place names, one named for no id, and no asset.
    supply(&project, "501.jpg", &png());
    supply(&project, "502", &wav());
    supply(&project, "777.png", &png());
    supply(&project, "logo.png", &png());
    supply(&project, "logo.txt", b"mine");
    supply(&project, "503.png.replaced", &png());
    let list = look(&project);
    let Status::Supplied(file) = &find(&list, 501).status else {
        panic!("{list:?}");
    };
    assert_eq!(file.file_type, FileType::Png);
    assert_eq!(find(&list, 501).packed(), Some(Ok(Kind::Image)));
    assert_eq!(find(&list, 502).packed(), Some(Ok(Kind::Sound)));
    assert_eq!(find(&list, 503).status, Status::Missing);
    assert_eq!(find(&list, 777).uses_text(), "no place names it");
    assert_eq!(find(&list, 777).packed(), Some(Ok(Kind::Image)));
    let files = assets::Files::read(&project.assets_folder(), &mut Seen::default()).unwrap();
    assert_eq!(files.unnamed, ["logo.txt"]);
    assert!(files.by_path.contains_key("logo.png"));
}

#[test]
fn a_supplied_image_and_sound_reach_the_clients_pack() {
    let project = project_in("pack", "");
    supply(&project, "501.png", &png());
    supply(&project, "502.wav", &wav());
    supply(&project, "503.rbxm", b"<roblox!made up");
    let built = build(&project).unwrap();
    // Under every way the place writes it, and the way a script may make it.
    for reference in ["http://www.roblox.com/asset/?id=501", "rbxassetid://501"] {
        assert_eq!(
            load(&built.client, Side::Client, reference),
            png(),
            "{reference}"
        );
    }
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://502"), wav());
    assert!(built.server.index.resolve("rbxassetid://501").is_none());
    assert!(built.client.index.resolve("rbxassetid://503").is_none());
    let lines = assets::report(&built.assets);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("not used: rbxassetid://503 (possible model;"));
    assert_eq!(lines[1], "assets: 2 of the project's own in the pack");

    // The same files build the same game; another file, another.
    let id = |built: &placewright_packager::Built| built.game.index.build.clone();
    assert_eq!(id(&built), id(&build(&project).unwrap()));
    supply(
        &project,
        "501.png",
        &image::encode_png(1, 1, &[9; 4]).unwrap(),
    );
    assert_ne!(id(&built), id(&build(&project).unwrap()));
}

#[test]
fn a_supplied_mesh_reaches_both_packs_and_a_damaged_one_does_not() {
    let project = project_in("mesh", "");
    let good = b"version 1.00\n1\n[0,0,0][0,0,1][0,0,0][2,0,0][0,0,1][1,0,0][0,2,0][0,0,1][0,1,0]";
    supply(&project, "777", good);
    supply(&project, "778", &good[..40]);
    supply(&project, "779", b"<roblox>\n<texturepack_version>1");
    let list = look(&project);
    assert_eq!(find(&list, 777).packed(), Some(Ok(Kind::Mesh)));
    let why = |id| find(&list, id).packed().unwrap().unwrap_err();
    assert!(why(778).contains("cut short"), "{}", why(778));
    assert!(why(779).contains("only lists the images"), "{}", why(779));
    let built = build(&project).unwrap();
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://777"), good);
    assert_eq!(load(&built.server, Side::Server, "rbxassetid://777"), good);
    assert!(built.client.index.resolve("rbxassetid://778").is_none());
}

#[test]
fn a_supplied_animation_reaches_both_packs_and_a_default_one_is_ours() {
    let project = project_in("animation", "");
    let script = project.folder().join("Test.rbxlx");
    let place = PLACE.replace(
        "local score",
        "animation.AnimationId = \"rbxassetid://42\"\n\
         animation.AnimationId = \"rbxassetid://507771019\"\nlocal score",
    );
    std::fs::write(script, place).unwrap();
    supply(&project, "42.rbxmx", RAISE.as_bytes());
    let part = r#"<roblox version="4"><Item class="Part" referent="P"></Item></roblox>"#;
    supply(&project, "503.rbxmx", part.as_bytes());
    let list = look(&project);
    assert_eq!(find(&list, 42).packed(), Some(Ok(Kind::Animation)));
    assert_eq!(
        find(&list, 507771019).status,
        Status::Ours("placewright://animations/dance")
    );
    // A part is a model, and is taken as one where a model is asked for.
    assert_eq!(find(&list, 503).packed(), Some(Ok(Kind::Model)));

    let built = build(&project).unwrap();
    let classes = std::rc::Rc::new(placewright_classdata::class_db());
    for (pack, side) in [(&built.client, Side::Client), (&built.server, Side::Server)] {
        let read = |reference| {
            let bytes = load(pack, side, reference);
            placewright_simulation::animations::read(&bytes, &classes).unwrap()
        };
        let raise = read("rbxassetid://42");
        assert_eq!((&*raise.clip.name, raise.clip.length), ("Raise", 1.0));
        assert!(raise.clip.markers.iter().any(|m| m.name == "Strike"));
        let (model, sequence) = raise.tree.unwrap()().unwrap();
        assert_eq!(&*model.class_name(sequence).unwrap(), "KeyframeSequence");
        assert_eq!(model.children(sequence).unwrap().len(), 3);
        assert_eq!(read("rbxassetid://507771019").clip.name, "dance");
    }
}

#[test]
fn an_animation_graph_asks_for_the_animations_it_plays() {
    let project = project_in("graph", "");
    supply(&project, "43.rbxmx", GRAPH.as_bytes());
    let list = look(&project);
    assert_eq!(find(&list, 43).packed(), Some(Ok(Kind::Animation)));
    let clip = find(&list, 42);
    assert_eq!(clip.status, Status::Missing);
    assert_eq!(
        clip.uses_text(),
        "used by the model rbxassetid://43: Lifting.Raise.AnimationId"
    );
    // A graph kept in the place asks for its own.
    let graph = GRAPH.replace(
        "<roblox version=\"4\">",
        "<Item class=\"ReplicatedStorage\" referent=\"R\">",
    );
    let graph = graph.replace("</roblox>", "</Item></roblox>");
    let place = PLACE.replacen("</roblox>", &graph, 1);
    std::fs::write(project.folder().join("Test.rbxlx"), place).unwrap();
    std::fs::remove_file(project.assets_folder().join("43.rbxmx")).unwrap();
    let list = look(&project);
    assert_eq!(find(&list, 42).status, Status::Missing);
}

#[test]
fn files_that_cannot_be_used_say_why() {
    let project = project_in("cannot", "");
    supply(&project, "501.png", &png()[..30]);
    supply(&project, "502.png", &png());
    let list = look(&project);
    let why = |id| find(&list, id).packed().unwrap().unwrap_err();
    assert!(why(501).starts_with("the file cannot be read: "));
    assert_eq!(why(502), "it is used as sound, and the file is a PNG image");
    // The build goes on without them, and says so.
    let built = build(&project).unwrap();
    assert!(built.client.index.resolve("rbxassetid://501").is_none());
    assert_eq!(
        assets::report(&built.assets)
            .iter()
            .filter(|line| line.starts_with("not used: "))
            .count(),
        2
    );

    // Two files for one asset: which is meant is not guessed.
    supply(&project, "501.ogg", b"OggS");
    let why = build(&project).unwrap_err();
    assert!(why.contains("501.ogg, 501.png. Keep one"), "{why}");
}

#[test]
fn an_mp3_file_is_packed_as_it_is_and_a_flac_file_as_a_wav() {
    const DEATH_MP3: &[u8] = include_bytes!("../../../sound/tests/death.mp3");
    let project = project_in("mp3", "");
    supply(&project, "502.mp3", DEATH_MP3);
    let built = build(&project).unwrap();
    assert_eq!(
        load(&built.client, Side::Client, "rbxassetid://502"),
        DEATH_MP3
    );
    // A server has no sound, but knows how long each is, under every way to name it.
    let lengths = load(&built.server, Side::Server, ids::SOUND_LENGTHS);
    let lengths = placewright_sound::read_lengths(&lengths);
    let of = |id: &str| lengths.iter().find(|(known, _)| known == id).unwrap().1;
    let seconds = placewright_sound::seconds(DEATH_MP3).unwrap();
    assert_eq!(of("rbxassetid://502"), seconds);
    assert!(of(placewright_sound::DEATH) > 0.1);

    let project = project_in("flac", "");
    let samples: Vec<i32> = (0..16).map(|n| n * 1000).collect();
    supply(&project, "502.flac", &files::flac(&samples, 16));
    let built = build(&project).unwrap();
    let wav = load(&built.client, Side::Client, "rbxassetid://502");
    assert_eq!(FileType::of(&wav), FileType::Wav);
    supply(&project, "502.flac", b"fLaC");
    let why = find(&look(&project), 502).packed().unwrap().unwrap_err();
    assert!(why.starts_with("the file cannot be read: "), "{why}");
}

#[test]
fn a_file_attached_is_copied_under_its_id_and_the_old_one_kept_aside() {
    let project = project_in("attach", "");
    let folder = project.assets_folder();
    let picture = project.folder().join("my picture.dat");
    std::fs::write(&picture, png()).unwrap();
    let attached = assets::attach(&folder, 501, &picture).unwrap();
    assert_eq!(attached, folder.join("501.png"));
    // Attached again, or from the folder itself: nothing more is made.
    assets::attach(&folder, 501, &picture).unwrap();
    assets::attach(&folder, 501, &attached).unwrap();
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

    let plain = project.folder().join("plain.xyz");
    for text in ["one", "two"] {
        std::fs::write(&plain, text).unwrap();
        let attached = assets::attach(&folder, 501, &plain).unwrap();
        assert_eq!(attached, folder.join("501.xyz"));
    }
    assert_eq!(
        std::fs::read(folder.join("501.png.replaced")).unwrap(),
        png()
    );
    assert_eq!(
        std::fs::read(folder.join("501.xyz.replaced")).unwrap(),
        b"one"
    );
    assert!(matches!(
        find(&look(&project), 501).status,
        Status::Supplied(_)
    ));

    std::fs::write(&plain, "").unwrap();
    assert!(assets::attach(&folder, 501, &plain).is_err());
    let default = assets::attach(&folder, 6372755229, &picture).unwrap_err();
    assert!(default.contains("one of the defaults"), "{default}");
}

#[test]
fn the_assets_folder_is_kept_in_the_project_file() {
    let mut project = project_in("field", "");
    let text = project.to_toml();
    assert!(!text.contains("[assets]"), "a default is not written");
    project.assets = "art/files".into();
    let text = project.to_toml();
    assert!(text.contains("[assets]\nfolder = \"art/files\""), "{text}");
    let back = project::parse(&project.path, &text).unwrap();
    assert_eq!(back.assets, Path::new("art/files"));
    assert_eq!(back.to_toml(), text);
    let empty = text.replace("art/files", " ");
    let error = project::parse(&project.path, &empty).unwrap_err();
    assert!(error.message.starts_with("assets.folder is empty"));
}

#[test]
fn ids_added_by_hand_are_listed_and_packed_like_any_other() {
    let mut project = project_in(
        "extra",
        "\n[assets]\n# from the shop's server\nextra-ids = [ 777, 501, 777 ] # mine\nskipped-ids = [503, 502]\n",
    );
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert_eq!(project.extra_ids, [777, 501]);
    let list = look(&project);
    let extra = find(&list, 777);
    assert_eq!((extra.added, &extra.status), (true, &Status::Missing));
    assert_eq!(extra.uses_text(), "added by hand");
    assert!(!extra.is_possible());
    assert!(find(&list, 501)
        .uses_text()
        .starts_with("added by hand; used by Workspace.Floor.Decal"));
    // Only what is no more than possible can be left out.
    assert_eq!(find(&list, 503).status, Status::Skipped);
    assert_eq!(find(&list, 502).status, Status::Missing);
    assert!(!assets::report(&list)
        .iter()
        .any(|line| line.contains("503")));

    supply(&project, "777.png", &png());
    let built = build(&project).unwrap();
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://777"), png());

    // Written back, what has not changed is as it was.
    let text = project.to_toml();
    assert!(
        text.contains("extra-ids = [ 777, 501, 777 ] # mine"),
        "{text}"
    );
    project.extra_ids = vec![501, 888];
    project.skipped_ids.clear();
    let text = project.to_toml();
    let back = project::parse(&project.path, &text).unwrap();
    assert_eq!(back.extra_ids, [501, 888]);
    assert!(text.contains("# from the shop's server") && text.contains("# mine"));
    assert!(!text.contains("skipped-ids"), "{text}");

    // A list with what is not an id in it says which, and why.
    for (value, why) in [
        ("[0]", "0 is never an asset id"),
        ("[5, -3]", "-3 is below 0"),
        ("[1.5]", "1.5 is not a whole number"),
        ("[1000000000000000]", "1000000000000000 is out of range"),
        ("[\"sword\"]", "sword is not a number"),
        ("5", "must be a list of asset ids"),
    ] {
        let text = format!("{}extra-ids = {value}\n", text.replace("extra-ids", "# "));
        let error = project::parse(&project.path, &text).unwrap_err();
        assert!(error.message.contains(why), "{value}: {error}");
        assert!(error.line.is_some());
    }
}

#[test]
fn an_image_reference_with_a_space_after_it_is_aliased_without_it() {
    let place = r#"<roblox version="4">
  <Item class="StarterGui" referent="G">
    <Properties><string name="Name">StarterGui</string></Properties>
    <Item class="ImageLabel" referent="I">
      <Properties>
        <Content name="Image"><url>http://www.roblox.com/asset/?id=501 </url></Content>
      </Properties>
    </Item>
  </Item>
</roblox>
"#;
    let project = common::project_in(&common::folder("assets", "spaced-alias"), place, "", "");
    supply(&project, "501.png", &png());
    let built = build(&project).unwrap();
    let trimmed = "http://www.roblox.com/asset/?id=501";
    let spaced = "http://www.roblox.com/asset/?id=501 ";
    assert!(
        built.client.index.aliases.contains_key(trimmed),
        "{:?}",
        built.client.index.aliases
    );
    assert_eq!(load(&built.client, Side::Client, spaced), png());
}

#[test]
fn a_blank_asset_reference_creates_no_empty_alias() {
    let place = r#"<roblox version="4">
  <Item class="StarterGui" referent="G">
    <Properties><string name="Name">StarterGui</string></Properties>
    <Item class="ImageLabel" referent="I">
      <Properties>
        <Content name="Image"><url>   </url></Content>
      </Properties>
    </Item>
    <Item class="ImageLabel" referent="J">
      <Properties>
        <Content name="Image"><url>http://www.roblox.com/asset/?id=502</url></Content>
      </Properties>
    </Item>
  </Item>
</roblox>
"#;
    let project = common::project_in(&common::folder("assets", "blank-alias"), place, "", "");
    supply(&project, "502.png", &png());
    let built = build(&project).unwrap();
    assert!(!built.client.index.aliases.contains_key(""));
}

#[test]
fn a_projects_own_fonts_for_the_characters_others_lack_are_packed_with_a_list_of_what_they_have() {
    use placewright_text::{Face, Fonts, Request, FALLBACK_LIST};

    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let folder = common::folder("assets", "fallback-fonts");
    std::fs::copy(fonts.join("Kalam.ttf"), folder.join("a.ttf")).unwrap();
    std::fs::copy(fonts.join("Kalam-Bold.ttf"), folder.join("b.ttf")).unwrap();
    let more = "\n[assets]\nfallback-fonts = [ \"a.ttf\", \"b.ttf\" ] # Hindi\n";
    let project = common::project_in(&folder, PLACE, "", more);
    assert!(project.notes.is_empty(), "{:?}", project.notes);
    assert!(project.to_toml().contains(more.trim()), "kept as it was");
    let built = common::bake_whole(&project);

    // The client lays words out with what the pack has, and asks for no more than it needs.
    let mut drawn = Fonts::new();
    let has = |id: &str| built.client.index.assets.contains_key(id);
    drawn.expect_fallback(has);
    let face = Face::from_name("GothamSSm");
    let mut asked = Vec::new();
    for text in ["Ag", "हिन्दी"] {
        while drawn.layout(&Request::new(text, &face, 20.0)).pending {
            for id in drawn.take_wanted() {
                let bytes = load(&built.client, Side::Client, &id);
                drawn.supply(&id, bytes.into()).unwrap();
                asked.push(id.to_string());
            }
        }
    }
    assert_eq!(asked[1..], [FALLBACK_LIST, &format!("{FALLBACK_LIST}/1")]);
    assert!(!built.server.index.assets.contains_key(FALLBACK_LIST));

    // None is packed for a game that names none, and one that is no font is told of.
    let plain = build(&project_in("no-fallback-fonts", "")).unwrap();
    assert!(!plain.client.index.assets.contains_key(FALLBACK_LIST));
    std::fs::write(folder.join("b.ttf"), "no font").unwrap();
    let error = build(&project).unwrap_err();
    assert!(error.contains("b.ttf is not a font"), "{error}");
    std::fs::remove_file(folder.join("b.ttf")).unwrap();
    let error = project::read(&project.path).unwrap_err();
    assert!(error
        .message
        .contains("the fallback font `b.ttf` is not there"));
    assert!(error.line.is_some());
    let wrong = project.to_toml().replace("\"b.ttf\"", "5");
    let error = project::parse(&project.path, &wrong).unwrap_err();
    assert!(error.message.contains("must be a list of files"), "{error}");
}
