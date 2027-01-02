//! Properties, errors, ids, services and the signal queue.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::tree_support::{model, named};
use placewright_core::value::CFrame;
use placewright_core::{
    flush, DataModel, Error, InstanceId, Listener, Signal, Value, FLUSH_DEPTH_LIMIT,
};

fn counter(count: &Rc<Cell<u32>>) -> Listener {
    let count = count.clone();
    Rc::new(move |_| count.set(count.get() + 1))
}

#[test]
fn defaults_come_from_the_superclass_chain() {
    let dm = model();
    let part = named(&dm, "Part", "P");
    let dm = dm.borrow();
    assert_eq!(dm.get(part, "Transparency").unwrap(), Value::Number(0.0));
    assert_eq!(dm.get(part, "Archivable").unwrap(), Value::Bool(true));
    // Part overrides the default BasePart gives.
    assert_eq!(
        dm.get(part, "Size").unwrap(),
        Value::Vector3([4.0, 1.0, 2.0])
    );
    assert_eq!(dm.get(part, "NoDefault").unwrap(), Value::Nil);
    assert_eq!(dm.properties(part).unwrap().count(), 0);
}

#[test]
fn name_parent_and_class_name_are_properties() {
    let dm = model();
    let a = named(&dm, "Folder", "A");
    let b = named(&dm, "Folder", "B");
    let mut dm = dm.borrow_mut();
    dm.set(b, "Parent", Value::from(a)).unwrap();
    assert_eq!(dm.get(b, "Parent").unwrap(), Value::Instance(Some(a)));
    assert_eq!(dm.get(b, "Name").unwrap(), Value::string("B"));
    assert_eq!(dm.get(b, "ClassName").unwrap(), Value::string("Folder"));
    assert_eq!(dm.full_name(b).unwrap(), "A.B");
    assert!(matches!(
        dm.set(b, "ClassName", Value::string("Part")),
        Err(Error::ReadOnly { .. })
    ));
    assert!(matches!(
        dm.set(b, "Parent", Value::Number(1.0)),
        Err(Error::WrongType { .. })
    ));
}

#[test]
fn unknown_property_errors_on_get_and_set() {
    let dm = model();
    let folder = named(&dm, "Folder", "Stuff");
    let mut dm = dm.borrow_mut();
    let text = "Transparency is not a valid member of Folder \"Stuff\"";
    assert_eq!(
        dm.get(folder, "Transparency").unwrap_err().to_string(),
        text
    );
    assert_eq!(
        dm.set(folder, "Transparency", Value::Number(1.0))
            .unwrap_err()
            .to_string(),
        text
    );
}

#[test]
fn read_only_and_wrong_type_sets_fail() {
    let dm = model();
    let part = named(&dm, "Part", "P");
    let mut dm = dm.borrow_mut();
    assert_eq!(
        dm.set(part, "Mass", Value::Number(2.0)),
        Err(Error::ReadOnly {
            property: "Mass".into()
        })
    );
    assert_eq!(
        dm.set(part, "Transparency", Value::string("x")),
        Err(Error::WrongType {
            property: "Transparency".into(),
            expected: "number".into(),
            got: "string".into(),
        })
    );
    assert!(dm.set(part, "Size", Value::Number(1.0)).is_err());
    assert!(dm.set(part, "Name", Value::Bool(true)).is_err());
    assert!(!dm.has_pending());
}

#[test]
fn integer_for_number_and_number_for_string() {
    let dm = model();
    let part = named(&dm, "Part", "P");
    let text = named(&dm, "StringValue", "S");
    let int = named(&dm, "IntValue", "I");
    let mut dm = dm.borrow_mut();
    dm.set(part, "Transparency", Value::Int(1)).unwrap();
    assert_eq!(dm.get(part, "Transparency").unwrap(), Value::Number(1.0));
    dm.set(text, "Value", Value::Number(5.0)).unwrap();
    assert_eq!(dm.get(text, "Value").unwrap(), Value::string("5"));
    dm.set(text, "Value", Value::Number(0.5)).unwrap();
    assert_eq!(dm.get(text, "Value").unwrap(), Value::string("0.5"));
    dm.set(text, "Name", Value::Int(7)).unwrap();
    assert_eq!(dm.name(text).unwrap().as_ref(), "7");
    dm.set(int, "Value", Value::Number(3.0)).unwrap();
    assert_eq!(dm.get(int, "Value").unwrap(), Value::Int(3));
    assert!(dm.set(int, "Value", Value::Number(f64::NAN)).is_err());
}

#[test]
fn equal_value_fires_nothing() {
    let dm = model();
    let part = named(&dm, "Part", "P");
    let count = Rc::new(Cell::new(0));
    dm.borrow_mut()
        .connect(part, Signal::Changed, counter(&count))
        .unwrap();
    {
        let mut dm = dm.borrow_mut();
        // Equal to the default, to the default after conversion, and to the name.
        dm.set(part, "Transparency", Value::Number(0.0)).unwrap();
        dm.set(part, "Transparency", Value::Int(0)).unwrap();
        dm.set(part, "Name", Value::string("P")).unwrap();
        dm.set(part, "Parent", Value::Nil).unwrap();
        assert!(!dm.has_pending());
        assert_eq!(dm.properties(part).unwrap().count(), 0);
        dm.set(part, "Transparency", Value::Number(0.5)).unwrap();
        dm.set(part, "Transparency", Value::Number(0.5)).unwrap();
    }
    flush(&dm).unwrap();
    assert_eq!(count.get(), 1);
}

#[test]
fn cycle_and_locked_parent_errors() {
    let dm = model();
    let a = named(&dm, "Folder", "A");
    let b = named(&dm, "Folder", "B");
    let other = named(&dm, "Folder", "Other");
    let mut dm = dm.borrow_mut();
    dm.set_parent(b, Some(a)).unwrap();
    assert_eq!(
        dm.set_parent(a, Some(b)).unwrap_err().to_string(),
        "Attempt to set parent of A to A.B would result in circular reference"
    );
    assert_eq!(
        dm.set_parent(b, Some(b)).unwrap_err().to_string(),
        "Attempt to set A.B as its own parent"
    );
    assert!(matches!(
        dm.set_parent(a, Some(a)),
        Err(Error::OwnParent { .. })
    ));
    assert_eq!(dm.parent(a).unwrap(), None);

    dm.destroy(a).unwrap();
    assert_eq!(
        dm.set_parent(a, Some(other)).unwrap_err().to_string(),
        "The Parent property of A is locked, current parent: NULL, new parent Other"
    );
    assert!(dm.is_destroyed(b).unwrap());
    assert!(dm.set(b, "Parent", Value::from(other)).is_err());
    let root = dm.root();
    assert!(matches!(
        dm.set_parent(root, Some(other)),
        Err(Error::ParentLocked { .. })
    ));
    assert!(dm.destroy(root).is_err());
}

#[test]
fn create_errors() {
    let dm = model();
    let mut dm = dm.borrow_mut();
    assert_eq!(
        dm.create("Nope").unwrap_err().to_string(),
        "Unable to create an Instance of type \"Nope\""
    );
    assert_eq!(
        dm.create("BasePart"),
        Err(Error::UnableToCreate {
            class: "BasePart".into()
        })
    );
    assert!(dm.create_unchecked("BasePart").is_ok());
    assert!(dm.create_unchecked("Nope").is_err());
}

#[test]
fn stale_id_is_rejected_after_its_slot_is_reused() {
    let dm = model();
    let old = named(&dm, "Folder", "Old");
    let mut dm = dm.borrow_mut();
    assert_eq!(dm.release(old), Err(Error::NotReleasable));
    dm.destroy(old).unwrap();
    assert!(
        dm.contains(old),
        "a destroyed instance is valid until released"
    );
    assert_eq!(dm.name(old).unwrap().as_ref(), "Old");
    dm.release(old).unwrap();
    let new = dm.create("Folder").unwrap();
    assert_ne!(old, new);
    assert!(!dm.contains(old));
    assert_eq!(dm.get(old, "Name"), Err(Error::StaleInstance));
    assert_eq!(
        dm.set(old, "Name", Value::string("x")),
        Err(Error::StaleInstance)
    );
    assert_eq!(dm.set_parent(new, Some(old)), Err(Error::StaleInstance));
    assert_eq!(dm.set_parent(old, Some(new)), Err(Error::StaleInstance));
    assert_eq!(dm.destroy(old), Err(Error::StaleInstance));
    assert_eq!(dm.children(old), Err(Error::StaleInstance));
    assert!(dm.connect(old, Signal::Changed, Rc::new(|_| {})).is_err());
    assert!(dm.fire(old, &Signal::Changed, &[]).is_err());
    let holder = dm.create("ObjectValue").unwrap();
    assert_eq!(
        dm.set(holder, "Value", Value::from(old)),
        Err(Error::StaleInstance)
    );
    // The new instance in the reused slot is untouched.
    assert_eq!(dm.name(new).unwrap().as_ref(), "Folder");
    assert_eq!(dm.parent(new).unwrap(), None);
}

#[test]
fn fire_snapshots_listeners_and_flush_skips_the_disconnected() {
    let dm = model();
    let a = named(&dm, "Folder", "A");
    let tick = Signal::named("Tick");
    let (first, second, late) = (Rc::default(), Rc::default(), Rc::default());
    let order = Rc::new(RefCell::new(Vec::new()));
    let c1 = dm
        .borrow_mut()
        .connect(a, tick.clone(), counter(&first))
        .unwrap();
    let c2 = dm
        .borrow_mut()
        .connect(a, tick.clone(), counter(&second))
        .unwrap();
    for n in 0..3 {
        let order = order.clone();
        dm.borrow_mut()
            .connect(
                a,
                tick.clone(),
                Rc::new(move |args| order.borrow_mut().push((n, args.to_vec()))),
            )
            .unwrap();
    }
    {
        let mut dm = dm.borrow_mut();
        dm.fire(a, &tick, &[Value::Number(0.25)]).unwrap();
        dm.fire(a, &Signal::named("Other"), &[]).unwrap();
        dm.connect(a, tick.clone(), counter(&late)).unwrap();
        dm.disconnect(c1);
        dm.disconnect(c1);
        assert!(!dm.is_connected(c1));
        assert!(dm.is_connected(c2));
    }
    flush(&dm).unwrap();
    assert_eq!((first.get(), second.get(), late.get()), (0, 1, 0));
    let args = vec![Value::Number(0.25)];
    assert_eq!(
        *order.borrow(),
        [(0, args.clone()), (1, args.clone()), (2, args)]
    );

    dm.borrow_mut().fire(a, &tick, &[]).unwrap();
    let calls = dm.borrow_mut().take_pending();
    assert_eq!(calls.len(), 5);
    assert_eq!(calls[0].connection(), c2);
    assert!(calls[0].is_live());
    dm.borrow_mut().disconnect(c2);
    assert!(!calls[0].is_live());
    assert!(!calls[0].invoke());
    assert!(calls[4].invoke());
    assert_eq!((second.get(), late.get()), (1, 1));
}

#[test]
fn a_listener_can_change_the_tree_during_flush() {
    let dm = model();
    let a = named(&dm, "Part", "A");
    let weak: Weak<RefCell<DataModel>> = Rc::downgrade(&dm);
    dm.borrow_mut()
        .connect(
            a,
            Signal::property_changed("Name"),
            Rc::new(move |_| {
                let dm = weak.upgrade().unwrap();
                dm.borrow_mut()
                    .set(a, "Transparency", Value::Number(1.0))
                    .unwrap();
            }),
        )
        .unwrap();
    dm.borrow_mut().set(a, "Name", Value::string("Z")).unwrap();
    flush(&dm).unwrap();
    assert_eq!(
        dm.borrow().get(a, "Transparency").unwrap(),
        Value::Number(1.0)
    );
}

#[test]
fn flush_stops_a_listener_that_refires_for_ever() {
    let dm = model();
    let a = named(&dm, "Folder", "A");
    let ping = Signal::named("Ping");
    let count = Rc::new(Cell::new(0usize));
    let weak = Rc::downgrade(&dm);
    let (seen, again) = (count.clone(), ping.clone());
    dm.borrow_mut()
        .connect(
            a,
            ping.clone(),
            Rc::new(move |_| {
                seen.set(seen.get() + 1);
                let dm = weak.upgrade().unwrap();
                dm.borrow_mut().fire(a, &again, &[]).unwrap();
            }),
        )
        .unwrap();
    dm.borrow_mut().fire(a, &ping, &[]).unwrap();
    assert_eq!(
        flush(&dm),
        Err(Error::FlushDepthExceeded {
            limit: FLUSH_DEPTH_LIMIT
        })
    );
    assert_eq!(count.get(), FLUSH_DEPTH_LIMIT);
    assert!(!dm.borrow().has_pending(), "the runaway calls are dropped");

    let _held = dm.borrow();
    assert_eq!(flush(&dm), Err(Error::Busy));
}

#[test]
fn services_are_found_by_class() {
    let dm = model();
    let mut dm = dm.borrow_mut();
    let root = dm.root();
    assert_eq!(dm.service("Workspace"), None);
    let workspace = dm.create_service("Workspace").unwrap();
    let lighting = dm.create_service("Lighting").unwrap();
    assert_eq!(dm.create_service("Workspace").unwrap(), workspace);
    dm.set(workspace, "Name", Value::string("World")).unwrap();
    assert_eq!(dm.service("Workspace"), Some(workspace));
    assert_eq!(dm.service("Lighting"), Some(lighting));
    assert_eq!(dm.children(root).unwrap(), [workspace, lighting]);
    assert_eq!(dm.parent(workspace).unwrap(), Some(root));
    assert_eq!(
        dm.create_service("Folder"),
        Err(Error::NotAService {
            class: "Folder".into()
        })
    );
    assert!(dm.create_service("Nope").is_err());

    // The root is left out of full names.
    let part = dm.create("Part").unwrap();
    dm.set_parent(part, Some(workspace)).unwrap();
    assert_eq!(dm.full_name(part).unwrap(), "World.Part");
    assert_eq!(dm.full_name(root).unwrap(), "Game");
    assert_eq!(
        dm.get(part, "Nope").unwrap_err().to_string(),
        "Nope is not a valid member of Part \"World.Part\""
    );
}

#[test]
fn children_keep_insertion_order_and_queries_work() {
    let dm = model();
    let top = named(&dm, "Folder", "Top");
    let x = named(&dm, "Part", "X");
    let y = named(&dm, "Folder", "Y");
    let z = named(&dm, "Part", "Z");
    let deep = named(&dm, "Part", "Deep");
    let mut dm = dm.borrow_mut();
    for child in [x, y, z] {
        dm.set_parent(child, Some(top)).unwrap();
    }
    dm.set_parent(deep, Some(x)).unwrap();
    assert_eq!(dm.children(top).unwrap(), [x, y, z]);
    assert_eq!(dm.descendants(top).unwrap(), [x, deep, y, z]);
    // Moving away and back puts the child last.
    dm.set_parent(x, None).unwrap();
    dm.set_parent(x, Some(top)).unwrap();
    assert_eq!(dm.children(top).unwrap(), [y, z, x]);
    assert_eq!(dm.descendants(top).unwrap(), [y, z, x, deep]);

    dm.set(x, "Name", Value::string("Z")).unwrap();
    assert_eq!(dm.find_first_child(top, "Z").unwrap(), Some(z));
    assert_eq!(dm.find_first_child(top, "Deep").unwrap(), None);
    assert_eq!(
        dm.find_first_child_of_class(top, "Folder").unwrap(),
        Some(y)
    );
    assert_eq!(dm.find_first_child_of_class(top, "Part").unwrap(), Some(z));
    assert_eq!(dm.find_first_child_of_class(top, "BasePart").unwrap(), None);
    assert!(dm.is_a(x, "BasePart").unwrap());
    assert!(dm.is_a(x, "Instance").unwrap());
    assert!(!dm.is_a(x, "Folder").unwrap());
    assert!(dm.is_descendant_of(deep, top).unwrap());
    assert!(!dm.is_descendant_of(top, top).unwrap());
    assert!(!dm.is_descendant_of(top, deep).unwrap());
    assert_eq!(dm.full_name(deep).unwrap(), "Top.Z.Deep");
}

#[test]
fn unchecked_set_keeps_unknown_properties_sorted() {
    let dm = model();
    let part = named(&dm, "Part", "P");
    let mut dm = dm.borrow_mut();
    dm.set_unchecked(part, "Zeta", Value::Int(1)).unwrap();
    dm.set_unchecked(part, "Mass", Value::Number(9.0)).unwrap();
    dm.set_unchecked(part, "Name", Value::string("Q")).unwrap();
    let set: Vec<_> = dm
        .properties(part)
        .unwrap()
        .map(|(name, value)| (name.to_owned(), value.clone()))
        .collect();
    assert_eq!(
        set,
        [
            ("Mass".to_owned(), Value::Number(9.0)),
            ("Zeta".to_owned(), Value::Int(1))
        ]
    );
    assert_eq!(dm.get(part, "Mass").unwrap(), Value::Number(9.0));
    assert!(
        dm.get(part, "Zeta").is_err(),
        "scripts cannot see an unknown property"
    );
    assert_eq!(dm.name(part).unwrap().as_ref(), "Q");
}

#[test]
fn the_journal_records_each_change_however_it_was_made() {
    use placewright_core::TreeChange;
    let dm = model();
    let a = named(&dm, "Folder", "A");
    let part = named(&dm, "Part", "P");
    let mut dm = dm.borrow_mut();
    // None is kept until it is asked for.
    dm.set(part, "Transparency", Value::Number(0.5)).unwrap();
    assert!(dm.take_changes().is_empty());

    dm.record_changes();
    let property = |id, name: &str| TreeChange::Property {
        id,
        property: name.into(),
    };
    let parent = |id, from| TreeChange::Parent { id, from };
    dm.set(part, "Transparency", Value::Number(0.25)).unwrap();
    // The same value again changes nothing.
    dm.set(part, "Transparency", Value::Number(0.25)).unwrap();
    dm.set_quietly(part, "Archivable", Value::Bool(false))
        .unwrap();
    dm.set_unchecked(part, "NotKnown", Value::Int(1)).unwrap();
    dm.set(part, "Name", Value::string("Q")).unwrap();
    dm.set_parent(part, Some(a)).unwrap();
    assert_eq!(
        dm.set_value(part, "Archivable"),
        Ok(Some(&Value::Bool(false)))
    );
    assert_eq!(dm.set_value(part, "Size"), Ok(None));
    let expected = [
        property(part, "Transparency"),
        property(part, "Archivable"),
        property(part, "NotKnown"),
        property(part, "Name"),
        parent(part, None),
    ];
    assert_eq!(dm.take_changes(), expected);
    assert!(dm.take_changes().is_empty());

    // Destroying records every instance of the subtree, the top first.
    dm.destroy(a).unwrap();
    let expected = [parent(a, None), parent(part, Some(a))];
    assert_eq!(dm.take_changes(), expected);
}

#[test]
fn instances_of_a_class_are_found_in_the_order_they_were_made() {
    let dm = model();
    let mut dm = dm.borrow_mut();
    let first = dm.create("Part").unwrap();
    let second = dm.create("Part").unwrap();
    dm.create("Folder").unwrap();
    let of = |dm: &DataModel| dm.instances_of("Part").collect::<Vec<_>>();
    assert_eq!(of(&dm), [first, second]);
    dm.destroy(first).unwrap();
    assert_eq!(of(&dm), [first, second], "until it is released");
    dm.release(first).unwrap();
    // This one takes the released one's room, and is still the later.
    let third = dm.create("Part").unwrap();
    assert_eq!(of(&dm), [second, third]);
    assert_eq!(dm.instances_of("BasePart").count(), 0);
}

#[test]
fn an_instance_keeps_one_thing_of_each_type_until_released() {
    let dm = model();
    let part = named(&dm, "Part", "P");
    let other = named(&dm, "Part", "Q");
    let mut dm = dm.borrow_mut();
    let kept: Rc<Cell<u32>> = dm.attached(part).unwrap();
    kept.set(7);
    assert_eq!(dm.attached::<Cell<u32>>(part).unwrap().get(), 7);
    assert_eq!(dm.attached::<Cell<u32>>(other).unwrap().get(), 0);
    assert!(!dm.attached::<Cell<bool>>(part).unwrap().get());
    dm.destroy(part).unwrap();
    assert_eq!(dm.attached::<Cell<u32>>(part).unwrap().get(), 7);
    dm.release(part).unwrap();
    assert!(dm.attached::<Cell<u32>>(part).is_err());
    assert_eq!(Rc::strong_count(&kept), 1);
}

#[test]
fn a_change_below_an_instance_is_another_number_and_motion_is_not() {
    let dm = model();
    let [top, middle, part] = ["T", "M", "P"].map(|name| named(&dm, "Part", name));
    let mut dm = dm.borrow_mut();
    dm.set_parent(middle, Some(top)).unwrap();
    let mut last = dm.below_revision(top).unwrap();
    let mut changed = |dm: &DataModel| {
        let now = dm.below_revision(top).unwrap();
        std::mem::replace(&mut last, now) != now
    };
    dm.set_parent(part, Some(middle)).unwrap();
    assert!(changed(&dm), "one came");
    assert!(!changed(&dm));
    dm.set(part, "Transparency", Value::Number(0.5)).unwrap();
    assert!(changed(&dm), "a property far below");
    dm.set(part, "Transparency", Value::Number(0.5)).unwrap();
    assert!(!changed(&dm), "the same value again");
    dm.set_quietly(top, "Transparency", Value::Number(0.5))
        .unwrap();
    assert!(changed(&dm), "its own, though nobody is told");
    dm.set(part, "Name", Value::string("Q")).unwrap();
    assert!(changed(&dm), "a name");
    let there = Value::CFrame(CFrame::from_position([1.0; 3]));
    for name in ["CFrame", "Transform", "TimePosition"] {
        dm.set_unchecked(part, name, there.clone()).unwrap();
        assert!(!changed(&dm), "{name}");
    }
    dm.set_parent(middle, None).unwrap();
    assert!(changed(&dm), "one left");
    dm.set(part, "Transparency", Value::Number(0.0)).unwrap();
    assert!(!changed(&dm), "what left is no longer below");
    dm.set_parent(middle, Some(top)).unwrap();
    assert!(changed(&dm));
    dm.destroy(part).unwrap();
    assert!(changed(&dm), "one was destroyed");
}

#[test]
fn what_an_editor_took_away_is_put_back_as_it_was() {
    let dm = model();
    let mut dm = dm.borrow_mut();
    let top = dm.create("Folder").unwrap();
    let all: Vec<InstanceId> = (0..3)
        .map(|_| {
            let id = dm.create("Part").unwrap();
            dm.set_parent(id, Some(top)).unwrap();
            id
        })
        .collect();
    assert_eq!(dm.place_among(all[1]), Ok(Some(1)));
    dm.set_parent(all[1], None).unwrap();
    assert_eq!(dm.place_among(all[1]), Ok(None));
    dm.set_parent(all[1], Some(top)).unwrap();
    assert_eq!(dm.place_among(all[1]), Ok(Some(2)));
    dm.put_among(all[1], 1).unwrap();
    assert_eq!(dm.children(top).unwrap(), all);
    dm.put_among(all[0], 9).unwrap();
    assert_eq!(dm.children(top).unwrap(), [all[1], all[2], all[0]]);

    // A property that was never set is then set no more.
    assert_eq!(dm.set_value(all[0], "Transparency"), Ok(None));
    dm.set(all[0], "Transparency", Value::Number(0.5)).unwrap();
    dm.put_back(all[0], "Transparency", None).unwrap();
    assert_eq!(dm.set_value(all[0], "Transparency"), Ok(None));
    let half = Value::Number(0.5);
    dm.put_back(all[0], "Transparency", Some(half.clone()))
        .unwrap();
    assert_eq!(dm.get(all[0], "Transparency"), Ok(half));
}
