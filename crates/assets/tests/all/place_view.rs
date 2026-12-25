//! A place as a client is first told of it, kept in a pack and shown from it.

use placewright_assets::content;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_pack::image::Effort;
use placewright_pack::{Kind, Side, Sides};
use placewright_replication::snapshot;
use placewright_testkit::places::{self, find, BASEPLATE};

fn model() -> DataModel {
    DataModel::new(places::classes())
}

fn child(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create_unchecked(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

fn shown(bytes: &[u8]) -> DataModel {
    content::read_place(bytes, &places::classes()).unwrap()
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

    let mut pack = content::engine_with(Effort::Quick).unwrap();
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
    let floor = find(&client, "Workspace.Floor").unwrap();
    assert_eq!(client.get(floor, "Size"), server.get(part, "Size"));
    // The script is there, as a client is told of it: with no source.
    let secret = find(&client, "Workspace.Secret").unwrap();
    assert_ne!(client.get(secret, "Source"), server.get(script, "Source"));
    assert!(find(&client, "ServerScriptService").is_none());
}

#[test]
fn the_baseplate_shows_from_its_view() {
    let mut server = places::load(BASEPLATE);
    let view =
        snapshot::write(&mut server, Some(placewright_classdata::wire::encode_other)).unwrap();
    let client = shown(&view);
    for path in [
        "Workspace.Baseplate",
        "Workspace.SpawnLocation",
        "Lighting.Sky",
    ] {
        assert!(find(&client, path).is_some(), "{path:?}");
    }
    assert_eq!(
        placewright_scene::blocks(&client).len(),
        placewright_scene::blocks(&server).len()
    );
}
