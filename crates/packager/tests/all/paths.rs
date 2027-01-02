//! Assets named by their paths in the assets folder: what the places and the scripts name,
//! what each file is listed as, and that each is found in every pack.

use crate::common;

use common::{bake, load, look, supply};
use placewright_native::asset_lock::{self, Lock, Sent, To, Uploaded};
use placewright_pack::{ids, image, Kind, Side};
use placewright_packager::assets::{self, Asset, Files, Key, Seen, Status};
use placewright_packager::Project;

const MP4: &[u8] = include_bytes!("../../../video/tests/clips/h264.mp4");
const WEBM: &[u8] = include_bytes!("../../../video/tests/clips/colours.webm");

const PLACE: &str = r#"<roblox version="4">
  <Item class="Workspace" referent="W">
    <Properties><string name="Name">Workspace</string></Properties>
    <Item class="Part" referent="F">
      <Properties><string name="Name">Floor</string></Properties>
      <Item class="Decal" referent="D">
        <Properties>
          <string name="Name">Decal</string>
          <Content name="Texture"><url>asset://images/Front door.png</url></Content>
        </Properties>
      </Item>
      <Item class="Sound" referent="S">
        <Properties>
          <string name="Name">Ding</string>
          <Content name="SoundId"><url>ASSET://sounds/ding.wav</url></Content>
        </Properties>
      </Item>
      <Item class="Decal" referent="E">
        <Properties>
          <string name="Name">Wrong</string>
          <Content name="Texture"><url>asset://images/front door.png</url></Content>
        </Properties>
      </Item>
    </Item>
    <Item class="Script" referent="C">
      <Properties>
        <string name="Name">Main</string>
        <ProtectedString name="Source"><![CDATA[local decal = workspace.Floor.Decal
decal.Texture = "asset://images/it\'s mine.png"
local FOLDER = "asset://images/"
decal.Texture = FOLDER .. "small" .. ".png"
decal.Texture = FOLDER .. pick(1) .. ".png"
decal.Texture = ("asset://images/%s.png"):format(pick(2))
decal.Texture = `asset://images/{pick(3)}.png`
decal.Texture = "asset://../secret.png"
decal.Texture = "asset://12.png"
decal.Texture = "asset://gone.png"
decal.Texture = "asset://rbxasset/a.png"
print("see asset://images/small.png, and no more")]]></ProtectedString>
      </Properties>
    </Item>
  </Item>
</roblox>
"#;

fn png(shade: u8) -> Vec<u8> {
    image::encode_png(2, 2, &[shade; 16]).unwrap()
}

/// A second of quiet.
fn wav() -> Vec<u8> {
    let mut out = b"RIFF\x88\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    out.extend(100u32.to_le_bytes());
    out.extend(100u32.to_le_bytes());
    out.extend(b"\x01\0\x08\0data\x64\0\0\0");
    out.extend([128; 100]);
    out
}

fn project(name: &str) -> Project {
    let project = common::project_in(&common::folder("paths", name), PLACE, "", "");
    supply(&project, "images/Front door.png", &png(1));
    supply(&project, "images/it's mine.png", &png(2));
    supply(&project, "images/small.png", &png(3));
    supply(&project, "images/unused.png", &png(4));
    supply(&project, "sounds/ding.wav", &wav());
    supply(&project, "12.png", &png(5));
    supply(&project, "notes.txt", b"mine");
    project
}

fn at<'a>(list: &'a [Asset], path: &str) -> &'a Asset {
    let key = Key::Other(format!("asset://{path}"));
    list.iter()
        .find(|asset| asset.key == key)
        .unwrap_or_else(|| panic!("{path}: {list:#?}"))
}

#[test]
fn files_named_by_their_paths_are_listed_with_what_uses_each() {
    let project = project("list");
    let list = look(&project);
    let door = at(&list, "images/Front door.png");
    assert_eq!(
        door.uses_text(),
        "used by Workspace.Floor.Decal.TextureContent"
    );
    assert_eq!(door.packed(), Some(Ok(Kind::Image)));
    assert!(at(&list, "sounds/ding.wav")
        .uses_text()
        .contains("Floor.Ding"));
    // The escape in the script is not in the name.
    assert_eq!(
        at(&list, "images/it's mine.png").uses_text(),
        "used by script Workspace.Main:2"
    );
    // One put together of pieces that are written out, and one within other words.
    assert_eq!(
        at(&list, "images/small.png").uses_text(),
        "used by script Workspace.Main:4 (put together there), script Workspace.Main:12"
    );
    assert!(at(&list, "images/unused.png").uses.is_empty());
    // A file named for an id is that asset, by its path too.
    let twelve = common::find(&list, 12);
    assert_eq!(twelve.uses_text(), "used by script Workspace.Main:9");

    let why = |path: &str| match &at(&list, path).status {
        Status::NoFile(why) => why.clone(),
        other => panic!("{path}: {other:?}"),
    };
    assert!(why("images/front door.png").contains("write asset://images/Front door.png"));
    assert!(why("../secret.png").contains("no `.` or `..`"));
    assert!(why("gone.png").contains("no file gone.png"));
    assert!(why("rbxasset/a.png").contains("other references"));

    let report = placewright_packager::inspect(&project.place_path(&project.places[0]))
        .unwrap()
        .1;
    let lines: Vec<_> = report
        .made
        .iter()
        .map(|made| (&*made.at, made.path))
        .collect();
    assert_eq!(
        lines,
        [
            ("Workspace.Main:5", true),
            ("Workspace.Main:6", true),
            ("Workspace.Main:7", true)
        ]
    );
    let (_, files) = assets::of_project(&project, &[report], &mut Seen::default()).unwrap();
    assert_eq!(files.unnamed, ["notes.txt"]);
    assert!(files.notes().is_empty());
}

#[test]
fn files_named_by_their_paths_are_in_every_pack() {
    let project = project("packs");
    let built = bake(&project);
    for pack in [&built.client, built.browser(), &built.game] {
        for (path, shade) in [
            ("asset://images/Front door.png", 1),
            ("ASSET://images/it's mine.png", 2),
            // What a script puts together as it runs.
            ("asset://images/unused.png", 4),
            ("asset://12.png", 5),
            ("rbxassetid://12", 5),
        ] {
            assert_eq!(load(pack, Side::Client, path), png(shade), "{path}");
        }
        assert_eq!(load(pack, Side::Client, "asset://sounds/ding.wav"), wav());
        assert!(pack
            .index
            .resolve("asset://images/front door.png")
            .is_none());
        assert!(pack.index.resolve("asset://notes.txt").is_none());
    }
    // The server knows how long the sound is, by the name the place has for it.
    let lengths = load(&built.server, Side::Server, ids::SOUND_LENGTHS);
    let lengths = String::from_utf8_lossy(&lengths).into_owned();
    assert!(lengths.contains("asset://sounds/ding.wav"), "{lengths}");
    let said = assets::report(&built.assets);
    let missing = said.iter().filter(|line| line.starts_with("unresolved: "));
    assert_eq!(missing.count(), 4, "{said:#?}");
    assert!(!said.iter().any(|line| line.contains("notes.txt")));
}

/// A project whose source names the ids its files were uploaded under builds with the files.
#[test]
fn an_uploaded_files_ids_find_it() {
    let project = project("uploaded");
    let sent = Sent {
        file: "images/Front door.png".to_owned(),
        to: To::Group(4),
        from: None,
        kind: "Image".to_owned(),
        sha256: "0".repeat(64),
    };
    let lock = Lock {
        uploaded: vec![Uploaded {
            sent,
            id: 9001,
            model: None,
            was: vec![9000, 12],
            reviewing: false,
        }],
        attempts: vec![],
    };
    let file = asset_lock::beside(&project.path);
    lock.write(&file).unwrap();
    let place = project.place_path(&project.places[0]);
    let text = std::fs::read_to_string(&place).unwrap();
    let text = text.replace("asset://images/Front door.png", "rbxassetid://9000");
    std::fs::write(&place, text).unwrap();

    let list = look(&project);
    let door = at(&list, "images/Front door.png");
    assert_eq!(door.uses.len(), 1);
    assert_eq!(door.uploaded, [9000, 9001]);
    assert!(!list.iter().any(|asset| asset.id() == Some(9000)));
    let built = bake(&project);
    for name in ["rbxassetid://9000", "rbxassetid://9001"] {
        assert_eq!(load(&built.client, Side::Client, name), png(1), "{name}");
    }
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://12"), png(5));

    std::fs::write(&file, "<<<<<<< ours").unwrap();
    let damaged = Files::of(&project, &mut Seen::default()).unwrap_err();
    assert!(damaged.contains("assets.lock.toml"), "{damaged}");
}

/// A project keeps the MP4 that Roblox takes beside the WebM the game plays.
#[test]
fn the_mp4_beside_a_webm_is_not_converted() {
    let project = project("video");
    supply(&project, "film.mp4", MP4);
    supply(&project, "film.webm", WEBM);
    let mut files = Files::of(&project, &mut Seen::default()).unwrap();
    assert_eq!(files.unconverted(), 0);
    let list = look(&project);
    assert_eq!(at(&list, "film.webm").packed(), Some(Ok(Kind::Video)));
    let why = at(&list, "film.mp4").packed().unwrap().unwrap_err();
    assert!(why.contains("asset://film.webm"), "{why}");
}
