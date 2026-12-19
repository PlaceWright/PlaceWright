//! A place as a client is first told of it, kept in a pack and shown from it.

use std::path::Path;
use std::rc::Rc;

use placewright_assets::content;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::{Kind, Side, Sides};
use placewright_replication::{snapshot, Mirror};

fn model() -> DataModel {
    DataModel::new(Rc::new(placewright_classdata::class_db()))
}

fn child(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create_unchecked(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn find(model: &DataModel, path: &[&str]) -> Option<InstanceId> {
    let mut at = model.root();
    for name in path {
        at = model
            .children(at)
            .ok()?
            .into_iter()
            .find(|child| model.get(*child, "Name").ok() == Some(Value::string(*name)))?;
    }
    Some(at)
}

fn shown(bytes: &[u8]) -> DataModel {
    let mut client = model();
    let mut mirror = Mirror::new();
    mirror.set_other_coder(placewright_classdata::wire::decode_other);
    snapshot::apply(bytes, &mut client, &mut mirror).unwrap();
    client
}

#[test]
fn a_client_shows_a_place_from_its_view_in_the_pack_without_its_server_scripts() {
    let mut server = model();
    let root = server.root();
    let workspace = server.create_unchecked("Workspace").unwrap();
    server.set_parent(workspace, Some(root)).unwrap();
    let storage = server.create_unchecked("ServerScriptService").unwrap();
    server.set_parent(storage, Some(root)).unwrap();
    let part = child(&mut server, "Part", "Floor", workspace);
    server
        .set(part, "Size", Value::Vector3([64.0, 1.0, 64.0]))
        .unwrap();
    let script = child(&mut server, "Script", "Secret", workspace);
    server
        .set(script, "Source", Value::string("print('server only')"))
        .unwrap();

    let mut pack = content::engine().unwrap();
    content::add_place_view(&mut pack, 0, &mut server).unwrap();
    let whole = pack.build("test", Sides::BOTH).unwrap();
    let id = content::place_view_id(0);
    assert_eq!(whole.index.assets[&id].kind, Kind::PlaceView);
    assert!(!whole.subset(Side::Server).index.assets.contains_key(&id));
    let view = &whole.pieces[&whole.index.assets[&id].piece];
    assert!(!String::from_utf8_lossy(view).contains("server only"));

    let mut fetch = placewright_pack::MemoryFetch::new();
    fetch.insert_folder("p", whole.subset(Side::Client).folder());
    let mut loader = placewright_pack::Loader::new(
        Box::new(fetch),
        placewright_pack::Location::Folder("p".into()),
    );
    loader.request(&id);
    let bytes = loader.poll(0.0).remove(0).result.unwrap();
    let client = shown(&bytes);
    let floor = find(&client, &["Workspace", "Floor"]).unwrap();
    assert_eq!(client.get(floor, "Size"), server.get(part, "Size"));
    // The script is there, as a client is told of it: with no source.
    let secret = find(&client, &["Workspace", "Secret"]).unwrap();
    assert_ne!(client.get(secret, "Source"), server.get(script, "Source"));
    assert!(find(&client, &["ServerScriptService"]).is_none());
}

#[test]
fn the_baseplate_shows_from_its_view() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/places/01-baseplate/Baseplate.rbxlx");
    let Ok(bytes) = std::fs::read(&file) else {
        eprintln!("skipped: no Baseplate at {}", file.display());
        return;
    };
    let classes = Rc::new(placewright_classdata::class_db());
    let mut server = placewright_place::load(&bytes, &classes).unwrap();
    let view =
        snapshot::write(&mut server, Some(placewright_classdata::wire::encode_other)).unwrap();
    let client = shown(&view);
    for path in [
        &["Workspace", "Baseplate"][..],
        &["Workspace", "SpawnLocation"],
        &["Lighting", "Sky"],
    ] {
        assert!(find(&client, path).is_some(), "{path:?}");
    }
    assert_eq!(
        placewright_scene::blocks(&client).len(),
        placewright_scene::blocks(&server).len()
    );
}
