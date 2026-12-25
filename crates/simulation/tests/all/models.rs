//! Models of a game's own, packed from a model file and brought to a server's tree.

use std::rc::Rc;

use placewright_core::{DataModel, Value};
use placewright_pack::{ids, Kind, Loader, Location, MemoryFetch, PackBuilder, Side, Sides};
use placewright_place::ModelFile;
use placewright_simulation::models::ModelFeed;

/// A crate with a script, and a hat beside it that a value in the crate names.
const FILE: &str = r#"<roblox version="4">
<Item class="Model" referent="A"><Properties><string name="Name">Crate</string>
    <Ref name="PrimaryPart">B</Ref></Properties>
  <Item class="Part" referent="B"><Properties><string name="Name">Box</string></Properties></Item>
  <Item class="Script" referent="C"><Properties><string name="Name">Open</string>
    <ProtectedString name="Source">print("open")</ProtectedString></Properties></Item>
</Item>
<Item class="Accessory" referent="D"><Properties><string name="Name">Hat</string></Properties></Item>
</roblox>"#;

fn feed() -> (ModelFeed, Rc<placewright_core::ClassDb>) {
    let classes = Rc::new(placewright_classdata::class_db());
    let mut file = ModelFile::open(FILE.as_bytes(), &classes).unwrap();
    let mut pack = PackBuilder::new();
    pack.add(&ids::model(7), Kind::Model, file.write().unwrap());
    pack.add(&ids::model(8), Kind::Model, b"not a model".to_vec());
    let pack = pack.build("test", Sides::BOTH).unwrap();
    assert!(pack.subset(Side::Client).index.assets.is_empty());
    let mut fetch = MemoryFetch::new();
    fetch.insert_folder("pack", pack.subset(Side::Server).folder());
    let loader = Loader::new(Box::new(fetch), Location::Folder("pack".into()));
    (ModelFeed::new(loader), classes)
}

#[test]
fn a_model_comes_by_its_id_and_is_copied_as_often_as_it_is_wanted() {
    let (mut feed, classes) = feed();
    feed.request(7);
    feed.request(7);
    assert!(feed.is_waiting() && feed.get(7).is_none());
    let came = feed.poll(&classes, 0.0);
    assert_eq!(came.len(), 1);
    let model = came[0].1.clone().unwrap();
    assert!(!feed.is_waiting() && feed.poll(&classes, 1.0).is_empty());

    let mut tree = DataModel::new(classes.clone());
    for _ in 0..2 {
        let copies = model.copy_into(&mut tree).unwrap();
        let names: Vec<_> = copies.iter().map(|id| tree.name(*id).unwrap()).collect();
        assert_eq!(
            names.iter().map(|n| &**n).collect::<Vec<_>>(),
            ["Crate", "Hat"]
        );
        let inside = tree.children(copies[0]).unwrap();
        assert_eq!(tree.parent(copies[0]).unwrap(), None);
        assert_eq!(
            tree.get(copies[0], "PrimaryPart").unwrap(),
            Value::Instance(Some(inside[0]))
        );
        assert_eq!(
            tree.read(inside[1]).stored("Source"),
            Some(Value::string("print(\"open\")"))
        );
    }
    let whole = model.copy_as_model(&mut tree, "Asset").unwrap();
    assert_eq!(tree.children(whole).unwrap().len(), 2);

    // Asked for again, it is there at once.
    feed.request(7);
    assert_eq!(feed.poll(&classes, 2.0)[0].0, 7);
    assert!(feed.get(7).is_some());
}

#[test]
fn a_model_that_cannot_be_had_says_why() {
    let (mut feed, classes) = feed();
    feed.request(8);
    feed.request(9);
    let came = feed.poll(&classes, 0.0);
    assert_eq!(came.len(), 2);
    assert!(came[0].1.is_err());
    let none = "the asset 9 is not among the game's own models";
    assert_eq!(came[1].1.as_ref().unwrap_err(), none);
    let mut empty = ModelFeed::default();
    empty.request(9);
    assert_eq!(empty.poll(&classes, 0.0)[0].1.as_ref().unwrap_err(), none);
}
