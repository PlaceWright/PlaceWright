//! Loading must not depend on the machine.
//!
//! The reflection database crate looks for an override: a file named by the
//! `RBX_DATABASE` variable, or one in the user's data folder. The place readers ask for
//! it when they are set up, and fail hard if it is there and unreadable. The workspace
//! builds that crate so that it never looks. This test points the variable at a broken
//! file and loads a place; it is in a program of its own because the variable is read once
//! per process.

use placewright_place::load;
use rbx_dom_weak::{InstanceBuilder, WeakDom};

#[test]
fn an_override_database_on_the_machine_is_ignored() {
    let broken = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("broken-database.msgpack");
    std::fs::write(&broken, b"this is not a reflection database").unwrap();
    std::env::set_var("RBX_DATABASE", &broken);

    let dom = WeakDom::new(
        InstanceBuilder::new("DataModel")
            .with_child(InstanceBuilder::new("Workspace").with_child(InstanceBuilder::new("Part"))),
    );
    let mut binary = Vec::new();
    rbx_binary::Serializer::new()
        .reflection_database(rbx_reflection_database::get_bundled())
        .serialize(&mut binary, &dom, dom.root().children())
        .unwrap();
    let mut xml = Vec::new();
    let options =
        rbx_xml::EncodeOptions::new().reflection_database(rbx_reflection_database::get_bundled());
    rbx_xml::to_writer(&mut xml, &dom, dom.root().children(), options).unwrap();

    let classes = placewright_testkit::places::classes();
    for bytes in [binary, xml] {
        let model = load(&bytes, &classes).unwrap();
        let all = model.descendants(model.root()).unwrap().into_iter();
        let names: Vec<_> = all.map(|id| model.full_name(id).unwrap()).collect();
        assert_eq!(names, ["Workspace", "Workspace.Part"]);
    }
}
