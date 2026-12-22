//! Copying a subtree.

#[path = "tree_support/mod.rs"]
mod tree_support;

use placewright_core::{InstanceId, Value};
use tree_support::{model, named};

type Model = std::rc::Rc<std::cell::RefCell<placewright_core::DataModel>>;

/// `Box` holds `Lid`, and two references: one to `Lid`, one to `Outside`.
fn a_box(dm: &Model) -> (InstanceId, InstanceId, InstanceId) {
    let outside = named(dm, "Part", "Outside");
    let the_box = named(dm, "Folder", "Box");
    let lid = named(dm, "Part", "Lid");
    let inner = named(dm, "ObjectValue", "ToLid");
    let outer = named(dm, "ObjectValue", "ToOutside");
    let mut dm = dm.borrow_mut();
    for child in [lid, inner, outer] {
        dm.set_parent(child, Some(the_box)).unwrap();
    }
    dm.set(lid, "Transparency", Value::Number(0.5)).unwrap();
    dm.set(inner, "Value", Value::Instance(Some(lid))).unwrap();
    dm.set(outer, "Value", Value::Instance(Some(outside)))
        .unwrap();
    (the_box, lid, outside)
}

#[test]
fn a_copy_has_the_same_shape_and_its_own_references() {
    let dm = model();
    let (the_box, lid, outside) = a_box(&dm);
    let mut dm = dm.borrow_mut();
    let copy = dm.clone_tree(the_box).unwrap();
    assert_eq!(dm.parent(copy).unwrap(), None);
    assert_eq!(&*dm.name(copy).unwrap(), "Box");
    let names: Vec<String> = dm
        .children(copy)
        .unwrap()
        .into_iter()
        .map(|id| dm.name(id).unwrap().to_string())
        .collect();
    assert_eq!(names, ["Lid", "ToLid", "ToOutside"]);

    let child = |name: &str| dm.find_first_child(copy, name).unwrap().unwrap();
    let copied_lid = child("Lid");
    assert_ne!(copied_lid, lid);
    assert_eq!(dm.get(copied_lid, "Transparency"), Ok(Value::Number(0.5)));
    assert_eq!(
        dm.get(child("ToLid"), "Value"),
        Ok(Value::Instance(Some(copied_lid)))
    );
    assert_eq!(
        dm.get(child("ToOutside"), "Value"),
        Ok(Value::Instance(Some(outside)))
    );
}

#[test]
fn what_is_not_archivable_is_left_out_only_when_asked() {
    let dm = model();
    let (the_box, lid, _) = a_box(&dm);
    let bolt = named(&dm, "Part", "Bolt");
    let mut dm = dm.borrow_mut();
    dm.set_parent(bolt, Some(lid)).unwrap();
    dm.set(lid, "Archivable", Value::Bool(false)).unwrap();

    let copy = dm.clone_archivable(the_box).unwrap().unwrap();
    assert_eq!(dm.descendants(copy).unwrap().len(), 2);
    // Its reference to the lid has no copy to point at.
    let to_lid = dm.find_first_child(copy, "ToLid").unwrap().unwrap();
    assert_eq!(dm.get(to_lid, "Value"), Ok(Value::Instance(Some(lid))));

    assert_eq!(dm.clone_archivable(lid), Ok(None));
    let whole = dm.clone_tree(the_box).unwrap();
    assert_eq!(dm.descendants(whole).unwrap().len(), 4);
}
