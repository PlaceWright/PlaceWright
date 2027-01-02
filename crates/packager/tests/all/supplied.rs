//! Files of every type an asset may be, supplied to a project and read back from its packs
//! as the game reads them. Every id and file is made up.

use crate::common;

use std::path::Path;
use std::rc::Rc;

use common::{bake, find, load, look, supply};
use placewright_core::Value;
use placewright_pack::{ids, image, FileType, Kind, Side};
use placewright_packager::assets::{self, Asset, Key, Seen, Status};
use placewright_packager::{project, AssetKind, Project};
use placewright_simulation::models::GameModel;
use placewright_testkit::{files, unions};

const FONT: &[u8] = include_bytes!("../../../../assets/fonts/AmaticSC-Bold.ttf");

/// A project of one place with `inside` its workspace.
fn project_with(name: &str, inside: &str, more: &str) -> Project {
    let place = format!(
        "<roblox version=\"4\"><Item class=\"Workspace\" referent=\"W\"><Properties>\
         <string name=\"Name\">Workspace</string></Properties>{inside}</Item></roblox>"
    );
    let icon = image::encode_png(256, 256, &[90; 256 * 256 * 4]).unwrap();
    let folder = common::folder("supplied", name);
    std::fs::write(folder.join("icon.png"), icon).unwrap();
    common::project_in(&folder, &place, more, "")
}

/// An instance with one property.
fn item(class: &str, name: &str, property: &str) -> String {
    format!(
        "<Item class=\"{class}\" referent=\"{name}\"><Properties>\
         <string name=\"Name\">{name}</string>{property}</Properties></Item>"
    )
}

fn content(property: &str, reference: &str) -> String {
    let reference = reference.replace('&', "&amp;");
    format!("<Content name=\"{property}\"><url>{reference}</url></Content>")
}

fn image_label(name: &str, reference: &str) -> String {
    item("ImageLabel", name, &content("Image", reference))
}

fn other<'a>(list: &'a [Asset], reference: &str) -> &'a Asset {
    let key = Key::Other(reference.to_owned());
    list.iter().find(|a| a.key == key).unwrap()
}

fn png(red: u8) -> Vec<u8> {
    image::encode_png(1, 1, &[red, 0, 0, 255]).unwrap()
}

fn model(inside: &str) -> Vec<u8> {
    format!("<roblox version=\"4\">{inside}</roblox>").into_bytes()
}

#[test]
fn an_image_of_every_type_reaches_the_client_as_one_it_draws() {
    let inside = [
        image_label("A", "rbxassetid://1"),
        item("Decal", "B", &content("Texture", "rbxassetid://2")),
        item("Sky", "C", &content("SkyboxBk", "rbxassetid://3")),
        item(
            "ParticleEmitter",
            "D",
            &content("Texture", "rbxassetid://4"),
        ),
        item(
            "SurfaceAppearance",
            "E",
            &content("ColorMap", "rbxassetid://5"),
        ),
    ];
    let project = project_with("images", &inside.concat(), "");
    supply(&project, "1.bmp", &files::bmp());
    supply(&project, "2.tga", &files::tga());
    supply(&project, "3.png", &png(9));
    supply(&project, "4", &files::bmp());
    supply(&project, "5.jpg", &files::tga());
    let list = look(&project);
    assert_eq!(list.len(), 5);
    for asset in &list {
        assert_eq!(asset.packed(), Some(Ok(Kind::Image)), "{asset}");
        assert!(asset.kinds.contains(&AssetKind::Image), "{asset}");
    }
    let built = bake(&project);
    for id in 1..=5 {
        let bytes = load(&built.client, Side::Client, &format!("rbxassetid://{id}"));
        assert_eq!(FileType::of(&bytes), FileType::Png);
        image::decode(&bytes).unwrap();
    }
}

#[test]
fn a_fonts_family_asks_for_its_files_and_both_reach_the_client() {
    let label = item(
        "TextLabel",
        "Title",
        "<Font name=\"FontFace\"><Family><url>rbxassetid://10</url></Family>\
         <Weight>700</Weight><Style>Normal</Style></Font>",
    );
    let project = project_with("fonts", &label, "");
    supply(
        &project,
        "10.json",
        br#"{"name":"Ours","faces":[{"name":"Bold","weight":700,"style":"normal","assetId":"rbxassetid://11"}]}"#,
    );
    let list = look(&project);
    assert_eq!(find(&list, 10).packed(), Some(Ok(Kind::Font)));
    let face = find(&list, 11);
    assert_eq!(face.status, Status::Missing);
    assert_eq!(face.uses_text(), "used by the font family rbxassetid://10");
    supply(&project, "11.ttf", &FONT[..FONT.len() / 200]);
    let why = find(&look(&project), 11).packed().unwrap().unwrap_err();
    assert!(why.starts_with("the file cannot be read: "), "{why}");
    supply(&project, "11.ttf", FONT);
    let built = bake(&project);
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://11"), FONT);
    let family = load(&built.client, Side::Client, "rbxassetid://10");
    assert!(family.starts_with(placewright_place::FONT_FAMILY.as_bytes()));
    assert!(built.server.index.resolve("rbxassetid://11").is_none());
}

#[test]
fn a_model_reaches_the_server_and_what_it_names_reaches_the_game() {
    let script = |source: &str| {
        let source = format!("<ProtectedString name=\"Source\">{source}</ProtectedString>");
        item("Script", "Main", &source)
    };
    let load_it = script("game.InsertService:LoadAsset(20)");
    let project = project_with("model", &load_it, "");
    let inside = [
        item("Decal", "Face", &content("Texture", "rbxassetid://21")),
        script("s.SoundId = 'rbxassetid://22'\nplay('rbxassetid://' .. pick())"),
    ];
    supply(&project, "20.rbxmx", &model(&inside.concat()));
    supply(&project, "21.png", &png(1));
    let list = look(&project);
    assert_eq!(find(&list, 20).packed(), Some(Ok(Kind::Model)));
    assert_eq!(
        find(&list, 21).uses_text(),
        "used by the model rbxassetid://20: Face.TextureContent"
    );
    let sound = find(&list, 22);
    assert_eq!(sound.status, Status::Missing);
    assert_eq!(
        sound.uses_text(),
        "used by script the model rbxassetid://20: Main:1"
    );
    let folder = assets::Files::read(&project.assets_folder(), &mut Seen::default()).unwrap();
    assert_eq!(folder.made().len(), 1);
    assert!(folder.made()[0]
        .at
        .starts_with("the model rbxassetid://20: Main:2"));

    let built = bake(&project);
    let id = placewright_pack::ids::model(20);
    assert!(built.client.index.resolve(&id).is_none());
    let bytes = load(&built.server, Side::Server, &id);
    let classes = Rc::new(placewright_classdata::class_db());
    let read = GameModel::read(&bytes, &classes).unwrap();
    let [face, main] = read.top() else {
        panic!("{:?}", read.top());
    };
    assert_eq!(&*read.tree().class_name(*face).unwrap(), "Decal");
    // Its source is in no pack.
    let source = read.tree().read(*main).stored("Source");
    assert!(matches!(source, Some(Value::Bytes(_))), "{source:?}");
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://21"), png(1));

    // A script of it that does not compile stops the build, as a place's does.
    supply(&project, "20.rbxmx", &model(&script("print(")));
    let built = placewright_packager::build(&project, common::BUILD, &mut |_| {});
    let why = built.unwrap_err();
    assert!(
        why.contains("20.rbxmx") && why.contains("Main does not compile"),
        "{why}"
    );
}

#[test]
fn a_models_unions_are_made_into_meshes() {
    let project = project_with("model-unions", "", "\n[assets]\nextra-ids = [30]\n");
    let file = placewright_testkit::unions::binary(vec![unions::union(
        "UnionOperation",
        [8.0; 3],
        unions::at(0.0, 0.0, 0.0),
        unions::trough(),
    )]);
    supply(&project, "30.rbxm", &file);
    let built = bake(&project);
    assert!(built.boxes.is_empty(), "{:?}", built.boxes);
    for pack in [&built.client, &built.server] {
        let mut ids = pack.index.assets.keys();
        assert!(ids.any(|id| id.starts_with("placewright://unions/")));
    }
}

#[test]
fn a_decals_id_shows_the_image_it_names() {
    let project = project_with(
        "decal",
        &[
            image_label("A", "rbxassetid://40"),
            image_label("B", "rbxthumb://type=Asset&id=40&w=150&h=150"),
            image_label("C", "rbxassetid://43"),
        ]
        .concat(),
        "",
    );
    let decal = |id: u64| {
        let named = content("Texture", &format!("http://www.roblox.com/asset/?id={id}"));
        model(&item("Decal", "Decal", &named))
    };
    supply(&project, "40.rbxmx", &decal(41));
    supply(&project, "43.rbxmx", &model(&item("Part", "P", "")));
    let list = look(&project);
    assert_eq!(find(&list, 40).packed(), Some(Ok(Kind::Image)));
    assert_eq!(find(&list, 40).uses.len(), 2, "its thumbnail is of it");
    // The image is asked for in its turn.
    assert_eq!(find(&list, 41).status, Status::Missing);
    let why = find(&list, 43).packed().unwrap().unwrap_err();
    assert!(why.contains("holds no decal"), "{why}");
    bake(&project);
    // One decal may name another.
    supply(&project, "41.rbxmx", &decal(42));
    supply(&project, "42.png", &png(3));
    let built = bake(&project);
    for reference in [
        "rbxassetid://40",
        "rbxassetid://41",
        "rbxthumb://type=Asset&id=40&w=150&h=150",
        "rbxthumb://type=Asset&id=40&w=420&h=420",
    ] {
        let bytes = load(&built.client, Side::Client, reference);
        assert_eq!(bytes, png(3), "{reference}");
    }
    // Two that name each other show nothing, and stop nothing.
    supply(&project, "42.png", &decal(41));
    assert!(bake(&project)
        .client
        .index
        .resolve("rbxassetid://40")
        .is_none());
}

#[test]
fn a_reference_with_no_id_takes_the_file_named_for_it() {
    let pass = "rbxthumb://type=GamePass&id=5&w=150&h=150";
    let project = project_with(
        "named",
        &[
            image_label("A", "rbxasset://textures/Star.png"),
            image_label("B", "RBXASSET://Textures/star.png"),
            image_label("C", "rbxgameasset://Images/My Potion"),
            image_label("D", pass),
            image_label("E", "rbxasset://textures/Lost.png"),
            image_label("F", "rbxasset://textures/face.png"),
            image_label("Z", "rbxassetid://0"),
        ]
        .concat(),
        "",
    );
    let list = look(&project);
    // Asset 0 stands for no asset, so nothing is asked for it.
    let none = &other(&list, "rbxassetid://0").status;
    assert!(matches!(none, Status::SetAside(_)), "{none:?}");
    let Status::NoFile(why) = &other(&list, "rbxasset://textures/Lost.png").status else {
        panic!("{list:?}");
    };
    assert!(why.contains("rbxasset/textures/Lost,"), "{why}");
    assert!(
        why.contains("files Roblox ships with its own programs"),
        "{why}"
    );
    supply(&project, "rbxasset/textures/Star.png", &png(1));
    supply(&project, "rbxgameasset/Images/My Potion.bmp", &files::bmp());
    supply(&project, "rbxthumb/GamePass-5.png", &png(2));
    supply(&project, "rbxthumb/notes.txt", b"mine");
    // Attached from anywhere, it is kept where it belongs.
    let from = project.folder().join("mine.dat");
    std::fs::write(&from, png(4)).unwrap();
    let lost = "rbxasset://textures/Lost.png";
    let folder = project.assets_folder();
    let kept = assets::attach_named(&folder, lost, &from).unwrap();
    assert_eq!(
        kept,
        folder.join("rbxasset/textures/Lost").with_extension("png")
    );
    std::fs::write(&from, files::bmp()).unwrap();
    assets::attach_named(&folder, lost, &from).unwrap();
    assert!(Path::new(&format!("{}.replaced", kept.display())).is_file());
    assert!(assets::attach_named(&folder, "rbxasset://../a", &from).is_err());

    let list = look(&project);
    assert_eq!(list.len(), 6, "{list:?}");
    let files = assets::Files::read(&folder, &mut Seen::default()).unwrap();
    assert_eq!(files.unnamed, ["rbxthumb/notes.txt"]);
    let built = bake(&project);
    let shown = |reference: &str| load(&built.client, Side::Client, reference);
    assert_eq!(shown("rbxasset://textures/Star.png"), png(1));
    assert_eq!(shown("RBXASSET://Textures/star.png"), png(1));
    assert_eq!(shown(pass), png(2));
    assert_eq!(shown("rbxthumb://type=GamePass&id=5&w=420&h=420"), png(2));
    for converted in ["rbxgameasset://Images/My Potion", lost] {
        assert_eq!(FileType::of(&shown(converted)), FileType::Png);
    }
    // The engine's own stands for one Studio ships that it has.
    image::decode(&shown("rbxasset://textures/face.png")).unwrap();
}

#[test]
fn what_a_character_wears_is_found_by_its_numbers() {
    let number = |name: &str, id: u64| format!("<int64 name=\"{name}\">{id}</int64>");
    let hats = "<string name=\"HatAccessory\">50,51</string>";
    let described = [
        hats,
        &number("Shirt", 52),
        &number("RunAnimation", 53),
        &number("Head", 0),
    ];
    let project = project_with(
        "described",
        &[
            item("HumanoidDescription", "Look", &described.concat()),
            item("CharacterMesh", "Arm", &number("MeshId", 54)),
        ]
        .concat(),
        "",
    );
    let list = look(&project);
    let told: Vec<_> = list
        .iter()
        .map(|asset| (asset.id().unwrap(), asset.kinds_text()))
        .collect();
    let expected = [
        (50, "model"),
        (51, "model"),
        (52, "clothing"),
        (53, "animation"),
        (54, "mesh"),
    ];
    assert_eq!(told, expected.map(|(id, kind)| (id, kind.to_owned())));
    assert_eq!(
        find(&list, 51).uses_text(),
        "used by Workspace.Look.HatAccessory"
    );
    // A shirt's asset is a model with a `Shirt` in it, whose image is another's.
    let shirt = content("ShirtTemplate", "rbxassetid://55");
    supply(
        &project,
        "52.rbxmx",
        &model(&item("Shirt", "Shirt", &shirt)),
    );
    supply(&project, "55.png", &png(7));
    // An animation's may be an `Animation` that names the one it plays.
    let plays = content("AnimationId", "rbxassetid://56");
    supply(
        &project,
        "53.rbxmx",
        &model(&item("Animation", "Run", &plays)),
    );
    let raise = placewright_testkit::animations::RAISE;
    supply(&project, "56.rbxmx", raise.as_bytes());
    let hat = item("Accessory", "Hat", "");
    supply(&project, "50.rbxmx", &model(&hat));
    let built = bake(&project);
    assert_eq!(load(&built.client, Side::Client, "rbxassetid://52"), png(7));
    let [run, played] = [53, 56].map(|id| {
        let reference = format!("rbxassetid://{id}");
        load(&built.server, Side::Server, &reference)
    });
    assert_eq!(run, played);
    let hat = placewright_pack::ids::model(50);
    assert!(built.server.index.resolve(&hat).is_some());
}

/// Outfits, users, bundles and what is said of assets are files too, and with what the
/// project file offers they answer in the game for what Roblox's platform would.
#[test]
fn how_players_look_and_what_is_known_of_assets_reach_both_packs() {
    let avatar = "[avatar]\neveryone = 7\nhair = [60]\nshirts = [61]\n";
    let project = project_with("looks", "", avatar);
    let number = |name: &str, id: u64| format!("<int64 name=\"{name}\">{id}</int64>");
    let look_of = |shirt: u64| {
        model(&item(
            "HumanoidDescription",
            "Look",
            &number("Shirt", shirt),
        ))
    };
    supply(&project, "outfits/7.rbxmx", &look_of(62));
    supply(&project, "users/42.rbxmx", &look_of(63));
    supply(
        &project,
        "bundles/5.json",
        br#"{"Name": "All", "Items": []}"#,
    );
    supply(&project, "details/60.json", br#"{"Name": "Long Hair"}"#);
    supply(&project, "60.rbxmx", &model(&item("Accessory", "Hair", "")));
    for id in [61, 62] {
        supply(&project, &format!("{id}.png"), &png(id as u8));
    }
    // What a look or the project file names is an asset like any other.
    let list = look(&project);
    let used = |id: u64| (find(&list, id).kinds_text(), find(&list, id).uses_text());
    assert_eq!(used(60).0, "model");
    assert!(used(60).1.contains("[avatar] hair in placewright.toml"));
    assert_eq!(used(61).0, "clothing");
    assert!(used(62).1.contains("outfits/7.rbxmx"), "{}", used(62).1);
    assert!(used(63).1.contains("users/42.rbxmx"), "{}", used(63).1);
    assert_eq!(find(&list, 63).status, Status::Missing);

    let built = bake(&project);
    let details = placewright_pack::ids::DETAILS;
    let told = load(&built.server, Side::Server, details);
    assert_eq!(load(&built.client, Side::Client, details), told);
    let told: serde_json::Value = serde_json::from_slice(&told).unwrap();
    assert_eq!(told["Everyone"]["Shirt"], 62);
    assert_eq!(told["Outfits"]["7"]["Shirt"], 62);
    assert_eq!(told["Users"]["42"]["Shirt"], 63);
    assert_eq!(told["Bundles"]["5"]["Name"], "All");
    assert_eq!(told["Assets"]["60"]["Name"], "Long Hair");
    assert_eq!(told["Assets"]["61"]["AssetTypeId"], 1);
    assert_eq!(told["Places"][0]["PlaceId"], 1);
    assert_eq!(told["Choice"]["Hair"], serde_json::json!([60]));
    assert_eq!(told["Choice"]["Shirts"], serde_json::json!([61]));

    // One that players may not choose offers nothing, and everyone's has to be there.
    let shut = project_with("looks-shut", "", "[avatar]\nchoose = false\n");
    let told = load(&bake(&shut).client, Side::Client, details);
    let told: serde_json::Value = serde_json::from_slice(&told).unwrap();
    assert!(told.get("Choice").is_none());
    let lost = project_with("looks-lost", "", "[avatar]\neveryone = 9\n");
    let why = placewright_packager::build(&lost, common::BUILD, &mut |_| {}).unwrap_err();
    assert!(why.contains("outfits/9.rbxm"), "{why}");
}

#[test]
fn what_cannot_be_used_says_exactly_why() {
    let project = project_with(
        "cannot",
        &item("VideoFrame", "V", &content("Video", "rbxassetid://60")),
        "",
    );
    let list = look(&project);
    assert!(find(&list, 60).kinds.contains(&AssetKind::Video));
    for (name, bytes, why) in [
        ("61.fbx", &b"Kaydara FBX Binary  \0"[..], "as it was made"),
        ("62.glb", b"glTF\x02\0\0\0", "as it was made"),
        ("63.dds", b"DDS |\0\0\0", "graphics card"),
        (
            "64.xml",
            b"<roblox>\n<texturepack_version>2",
            "only lists the images",
        ),
        ("65.html", b"<!DOCTYPE html>", "web page"),
        ("66", b"nothing known", "not one this knows"),
    ] {
        supply(&project, name, bytes);
        let id = name[..2].parse().unwrap();
        let said = find(&look(&project), id).packed().unwrap().unwrap_err();
        assert!(said.contains(why), "{name}: {said}");
    }
}

#[test]
fn a_video_goes_to_the_clients_as_it_is() {
    let frame = item("VideoFrame", "V", &content("Video", "rbxassetid://60"));
    let project = project_with("video", &frame, "");
    let clip = include_bytes!("../../../video/tests/clips/colours.webm");
    supply(&project, "60.webm", clip);
    let built = bake(&project);
    let id = "rbxassetid://60";
    assert_eq!(load(&built.client, Side::Client, id), clip);
    assert!(built.server.index.resolve(id).is_none());
}

/// Named by the `Content` of a `VideoPlayer`, in the place and in a script.
#[test]
fn a_video_players_video_goes_to_the_clients_and_its_length_to_the_server() {
    let uri = "<Content name=\"VideoContent\"><uri>rbxassetid://60</uri></Content>";
    let source = "player.VideoContent = Content.fromUri('rbxassetid://61')";
    let source = format!("<ProtectedString name=\"Source\">{source}</ProtectedString>");
    let both = item("VideoPlayer", "V", uri) + &item("Script", "Main", &source);
    let project = project_with("video-player", &both, "");
    let clip = include_bytes!("../../../video/tests/clips/colours.webm");
    supply(&project, "60.webm", clip);
    supply(&project, "61.webm", clip);
    let built = bake(&project);
    let lengths = load(&built.server, Side::Server, ids::SOUND_LENGTHS);
    let lengths = placewright_sound::read_lengths(&lengths);
    for id in ["rbxassetid://60", "rbxassetid://61"] {
        assert_eq!(load(&built.client, Side::Client, id), clip);
        assert!(built.server.index.resolve(id).is_none());
        let name = placewright_core::video::listed(id, [64, 48]);
        let found = lengths.iter().find(|(known, _)| *known == name);
        assert!((found.unwrap().1 - 1.5).abs() < 0.06);
    }
}

#[test]
fn the_games_icon_stands_for_its_thumbnail() {
    let icon = "rbxthumb://type=GameIcon&id=9&w=150&h=150";
    let label = image_label("A", icon);
    let project = project_with("icon", &label, "icon = \"icon.png\"\n");
    assert!(matches!(look(&project)[0].status, Status::SetAside(_)));
    let built = bake(&project);
    assert_eq!(load(&built.client, Side::Client, icon), built.icon.unwrap());
}

/// The place in `fixtures/places/13-assets` has a file of every type, all our own.
#[test]
fn every_asset_of_the_assets_place_reaches_its_packs() {
    let path = placewright_testkit::places::path("13-assets/placewright.toml");
    let project = project::read(&path).unwrap();
    let built = bake(&project);
    assert!(built.boxes.is_empty());
    let said = assets::report(&built.assets);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0], "assets: 19 of the project's own in the pack");
    for asset in &built.assets {
        let id = asset.id().map(placewright_pack::ids::model);
        let model = id.is_some_and(|id| built.server.index.resolve(&id).is_some());
        for used in &asset.uses {
            let shown = built.client.index.resolve(&used.reference).is_some();
            let unneeded = matches!(asset.status, Status::SetAside(_));
            assert!(shown || model || unneeded, "{asset}");
        }
    }
}

/// The place in `fixtures/places/19-car-driving` has its meshes, sounds and image beside it.
#[test]
fn every_asset_of_the_car_driving_place_reaches_its_packs() {
    let path = placewright_testkit::places::path("19-car-driving/placewright.toml");
    let built = bake(&project::read(&path).unwrap());
    let said = assets::report(&built.assets);
    assert_eq!(said, ["assets: 31 of the project's own in the pack"]);
    // The interface's font is the engine's own.
    for asset in built.assets.iter().filter(|asset| asset.id().is_some()) {
        for used in &asset.uses {
            let found = built.client.index.resolve(&used.reference);
            assert!(found.is_some(), "{asset}");
        }
    }
}
