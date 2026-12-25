//! What a file says of a part under another name, or in its saved collision shape.

mod common;

use common::at;
use placewright_core::{DataModel, Value};
use placewright_place::{load, Format};
use placewright_testkit::places::{self, classes};
use placewright_testkit::unions::binary;
use rbx_dom_weak::InstanceBuilder;
use rbx_types::{Enum, SharedString};

const FIDELITY: &str = "CollisionFidelity";

/// The place in `workspace` of these, from the binary format.
fn loaded(of: Vec<InstanceBuilder>) -> DataModel {
    let workspace = InstanceBuilder::new("Workspace").with_children(of);
    load(&binary(vec![workspace]), &classes()).unwrap()
}

fn get(model: &DataModel, path: &str, property: &str) -> Value {
    model.get(at(model, path), property).unwrap()
}

#[test]
fn a_binary_place_gives_each_mesh_the_fidelity_its_text_states() {
    let bytes = places::bytes("05-meshes/Meshes.rbxlx");
    let text = load(&bytes, &classes()).unwrap();
    let options = rbx_xml::DecodeOptions::new()
        .property_behavior(rbx_xml::DecodePropertyBehavior::ReadUnknown);
    let dom = rbx_xml::from_reader(bytes.as_slice(), options).unwrap();
    let mut bytes = Vec::new();
    rbx_binary::to_writer(&mut bytes, &dom, dom.root().children()).unwrap();
    assert_eq!(placewright_place::detect(&bytes), Some(Format::Binary));
    let binary = load(&bytes, &classes()).unwrap();

    let fidelities = |model: &DataModel| {
        let mut found: Vec<(String, u32)> = model
            .descendants(model.root())
            .unwrap()
            .into_iter()
            .filter(|id| model.is_a(*id, "MeshPart") == Ok(true))
            .map(|id| {
                let item = model.read(id).item(FIDELITY, 99);
                (model.full_name(id).unwrap(), item)
            })
            .collect();
        found.sort();
        found
    };
    let stated = fidelities(&text);
    for item in [0, 1, 2] {
        assert!(stated.iter().any(|(_, has)| *has == item), "none is {item}");
    }
    assert_eq!(fidelities(&binary), stated);
}

#[test]
fn a_saved_shape_tells_the_fidelity() {
    let shaped = |class: &str, name: &str, shape: &[u8]| {
        InstanceBuilder::new(class)
            .with_name(name)
            .with_property("PhysicalConfigData", SharedString::new(shape.to_vec()))
    };
    let model = loaded(vec![
        InstanceBuilder::new("MeshPart").with_name("Bare"),
        shaped("MeshPart", "Empty", b""),
        shaped("MeshPart", "Block", b"CSGPHS\0\0\0\0BLOCK"),
        shaped("MeshPart", "Hull", b"CSGPHS\x08\0\0\0\x01\0"),
        shaped("MeshPart", "Default", b"CSGPHS\x08\0\0\0\x02\0"),
        shaped("MeshPart", "Precise", b"CSGPHS\x08\0\0\0\x03\0"),
        shaped("UnionOperation", "Union", b"CSGPHS\x08\0\0\0\x01\0"),
    ]);
    for (name, item) in [
        ("Bare", 2),
        ("Empty", 2),
        ("Block", 2),
        ("Hull", 1),
        ("Default", 0),
        ("Precise", 3),
        ("Union", 1),
    ] {
        assert_eq!(
            get(&model, &format!("Workspace.{name}"), FIDELITY),
            Value::enum_item(FIDELITY, item),
            "{name}"
        );
    }
    // By itself: the binary format has one value for each instance of a class.
    let bare = loaded(vec![InstanceBuilder::new("UnionOperation")]);
    assert_eq!(
        get(&bare, "Workspace.UnionOperation", FIDELITY),
        Value::enum_item(FIDELITY, 0)
    );
}

#[test]
fn properties_stored_under_another_name_reach_the_one_scripts_use() {
    let model = loaded(vec![
        InstanceBuilder::new("MeshPart")
            .with_name("Mesh")
            .with_property("FluidFidelityInternal", Enum::from_u32(2))
            .with_property("RenderFidelity", Enum::from_u32(1)),
        InstanceBuilder::new("TrussPart")
            .with_name("Truss")
            .with_property("style", Enum::from_u32(2)),
        InstanceBuilder::new("Humanoid")
            .with_name("Humanoid")
            .with_property("Health_XML", 40.0_f32),
    ]);
    let item = |path, name| get(&model, path, name);
    assert_eq!(
        item("Workspace.Mesh", "FluidFidelity"),
        Value::enum_item("FluidFidelity", 2)
    );
    assert_eq!(
        item("Workspace.Mesh", "RenderFidelity"),
        Value::enum_item("RenderFidelity", 1)
    );
    assert_eq!(
        item("Workspace.Truss", "Style"),
        Value::enum_item("Style", 2)
    );
    assert_eq!(item("Workspace.Humanoid", "Health"), Value::Number(40.0));
}
