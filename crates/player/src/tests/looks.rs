//! A player's own look: chosen in the client's panel, worn on the server, and kept.

use placewright_pack::{ids, Kind, Loader, Location, MemoryFetch, Sides};
use placewright_script::MouseButton;
use placewright_simulation::details::DetailFeed;
use placewright_simulation::models::ModelFeed;

use super::*;
use crate::client::{ContentFeed, FontFeed, MeshFeed};

const PANEL: &str = "CoreGui.Look.Panel";
/// How far under the window's top a point of the interface's is.
const INSET: f32 = 58.0;

/// A game that offers our own things and a red shirt of its own, over an outfit
/// everyone has.
const DETAILS: &str = r#"{
  "Assets": {"2000001": {"Name": "Red Shirt", "AssetId": 2000001, "AssetTypeId": 11}},
  "Choice": {"Shirts": [2000001]},
  "Everyone": {"GraphicTShirt": 2000002}
}"#;

fn offering(place: DataModel, details: &str) -> Pair {
    let mut pack = placewright_assets::content::engine().unwrap();
    pack.add(ids::DETAILS, Kind::Details, details.as_bytes().to_vec());
    let pack = pack.build("test", Sides::BOTH).unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.folder());
    let loader = || Loader::new(Box::new(fetch.clone()), Location::Folder("pack".into()));
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.server.set_details(DetailFeed::new(loader()));
    pair.server.set_models(ModelFeed::new(loader()));
    pair.client.set_details(DetailFeed::new(loader()));
    pair.client.set_fonts(FontFeed::new(loader()));
    pair.client.set_meshes(MeshFeed::new(loader()));
    pair.client.set_content(ContentFeed::new(loader()));
    pair
}

fn frames(pair: &mut Pair, count: usize) {
    for _ in 0..count {
        pair.frames(1);
        pair.client.frame(0, 0.0).unwrap();
    }
}

fn enter(pair: &mut Pair) -> InstanceId {
    let player = pair.join();
    pair.client.runtime.set_viewport_size([1280.0, 720.0]);
    pair.client.start_scripts(Wanted::ALL).unwrap();
    frames(pair, 30);
    player
}

fn is_open(pair: &Pair) -> bool {
    let model = pair.client.runtime.model().borrow();
    let open = find(&model, PANEL).is_some();
    assert_eq!(open, pair.client.is_choosing_look());
    open
}

fn press(pair: &mut Pair, button: &str) {
    let centre = {
        let model = pair.client.runtime.model().borrow();
        let path = format!("{PANEL}.{button}");
        let id = find(&model, &path).unwrap_or_else(|| panic!("there is no {path}"));
        let read = model.read(id);
        let [at, size] = ["AbsolutePosition", "AbsoluteSize"].map(|p| read.pair(p).unwrap());
        [at[0] + size[0] / 2.0, at[1] + size[1] / 2.0 + INSET]
    };
    pair.client.runtime.push_input(InputEvent::MouseMove {
        position: centre,
        delta: [0.0; 2],
    });
    frames(pair, 1);
    for event in [
        InputEvent::MouseButtonDown(MouseButton::Left),
        InputEvent::MouseButtonUp(MouseButton::Left),
    ] {
        pair.client.runtime.push_input(event);
        frames(pair, 1);
    }
    frames(pair, 10);
}

/// What the description the server's character has on says of a property.
fn wears(pair: &Pair, property: &str) -> Value {
    let model = pair.server.runtime().model().borrow();
    let player = pair.server_player();
    let on = in_character(&model, player, "Humanoid.HumanoidDescription");
    model.get(on.expect("it was dressed"), property).unwrap()
}

fn wears_id(pair: &Pair, property: &str) -> i64 {
    match wears(pair, property) {
        Value::Int(id) => id,
        other => panic!("{property} is {other:?}"),
    }
}

#[test]
fn a_first_play_asks_and_what_is_pressed_is_worn_at_once() {
    let mut pair = offering(place(), DETAILS);
    enter(&mut pair);
    assert!(pair.client.offers_look() && is_open(&pair));
    assert_eq!(wears_id(&pair, "GraphicTShirt"), 2_000_002);
    press(&mut pair, "Shirt.Next");
    assert_eq!(wears_id(&pair, "Shirt"), 2_000_001);
    press(&mut pair, "Hair.Next");
    // Trousers put on and taken off again leave the legs as the rig has them.
    let legs = |pair: &Pair| {
        let model = pair.server.runtime().model().borrow();
        let player = pair.server_player();
        ["LeftUpperLeg", "RightFoot", "LowerTorso"].map(|name| {
            let part = in_character(&model, player, name).unwrap();
            let parts = model.children(part).unwrap().into_iter();
            let decals = parts.filter(|id| model.is_a(*id, "Decal") == Ok(true));
            (model.get(part, "Color").unwrap(), decals.count())
        })
    };
    let had = legs(&pair);
    press(&mut pair, "Trousers.Next");
    press(&mut pair, "Skin.Next");
    assert_eq!(wears_id(&pair, "Pants"), -401);
    assert_ne!(legs(&pair), had);
    press(&mut pair, "Trousers.Previous");
    press(&mut pair, "Skin.Previous");
    assert_eq!(wears_id(&pair, "Pants"), 0);
    assert_eq!(legs(&pair), had);
    let hair = wears(&pair, "HairAccessory");
    assert_eq!(hair, Value::string("-101"));
    {
        // The client sees its own character with the hair on.
        let model = pair.client.runtime.model().borrow();
        let player = pair.client.local_player().unwrap();
        let character = model.read(player).instance("Character").unwrap();
        let worn = model.descendants(character).unwrap().into_iter();
        let worn = worn.filter(|id| model.is_a(*id, "Accessory") == Ok(true));
        assert_eq!(worn.count(), 1);
    }
    assert_eq!(
        pair.client.take_look(),
        None,
        "nothing is kept until it is done"
    );
    press(&mut pair, "Done");
    assert!(!is_open(&pair));
    let kept = pair.client.take_look().expect("it is to be kept");
    assert_eq!(pair.client.take_look(), None);

    // The menu opens it again, as it was left.
    pair.client.choose_look();
    frames(&mut pair, 2);
    assert!(is_open(&pair));
    press(&mut pair, "Hair.Previous");
    assert_eq!(wears(&pair, "HairAccessory"), Value::string(""));

    // The next play starts with what was kept, and does not ask.
    let mut next = offering(place(), DETAILS);
    next.client.set_look(Some(kept));
    enter(&mut next);
    assert!(next.client.offers_look() && !is_open(&next));
    assert_eq!(wears_id(&next, "Shirt"), 2_000_001);
    assert_eq!(wears(&next, "HairAccessory"), Value::string("-101"));
}

#[test]
fn what_is_not_offered_is_not_worn() {
    let mut pair = offering(place(), DETAILS);
    let kept = r#"{"Shirt": 9999999, "Hair": -101, "Height": 40}"#;
    pair.client.set_look(Some(kept.to_owned()));
    enter(&mut pair);
    assert_eq!(wears_id(&pair, "Shirt"), 0);
    assert_eq!(wears(&pair, "HairAccessory"), Value::string("-101"));
    assert_eq!(wears(&pair, "HeightScale"), Value::Number(1.2));
}

#[test]
fn a_game_with_nothing_to_choose_asks_nobody() {
    let mut pair = offering(place(), "{}");
    enter(&mut pair);
    assert!(!pair.client.offers_look() && !is_open(&pair));
    pair.client.choose_look();
    frames(&mut pair, 2);
    assert!(!is_open(&pair));
}

/// The place in `fixtures/places/13-assets`, built and hosted: its script loads a model by
/// its id, and the client has the crate with what the model names.
#[test]
fn a_hosted_game_loads_a_model_of_its_pack_by_its_id() {
    let file = places::path("13-assets/placewright.toml");
    let project = placewright_packager::project::read(&file).unwrap();
    let built = placewright_packager::build(&project, "test", &mut |_| {}).unwrap();
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", built.server.folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()));
    let place = places::load("13-assets/Assets.rbxlx");
    let mut pair = Pair::over(place, |connection| Box::new(connection));
    pair.server.set_models(ModelFeed::new(loader));
    pair.join();
    pair.frames(20);
    let model = pair.client.runtime.model().borrow();
    let made = model.children(find(&model, "Workspace").unwrap()).unwrap();
    let is_loaded = |id: &InstanceId| {
        let inside = model.descendants(*id).unwrap();
        let shows = |id: InstanceId| model.is_a(id, "Decal") == Ok(true);
        let is_player = model.find_first_child_of_class(*id, "Humanoid").unwrap();
        model.is_a(*id, "Model") == Ok(true) && is_player.is_none() && inside.into_iter().any(shows)
    };
    let loaded: Vec<_> = made.into_iter().filter(is_loaded).collect();
    let [crate_of] = loaded[..] else {
        panic!("{loaded:?} were loaded");
    };
    let part = model.descendants(crate_of).unwrap().into_iter();
    let mut part = part.filter(|id| model.is_a(*id, "BasePart") == Ok(true));
    let at = part
        .next()
        .and_then(|part| model.read(part).cframe("CFrame"));
    let [x, _, z] = at.unwrap().position;
    assert!(x.abs() < 0.5 && (z + 10.0).abs() < 0.5, "{at:?}");
}
