//! The event order measured in Studio, reproduced exactly.

mod tree_support;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::{flush, DataModel, InstanceId, Signal, Value};
use tree_support::{model, named};

type Log = Rc<RefCell<Vec<String>>>;

fn show(names: &HashMap<InstanceId, &'static str>, value: &Value) -> String {
    match value {
        Value::Instance(Some(id)) => names.get(id).copied().unwrap_or("?").to_owned(),
        Value::Instance(None) => "nil".to_owned(),
        Value::String(text) => text.to_string(),
        other => format!("{other:?}"),
    }
}

/// Connects a recording listener to every signal of every labelled instance, as the
/// measurement did. No listener is connected to `PropertyChanged("Transparency")`.
fn record_all(dm: &Rc<RefCell<DataModel>>, labels: &[(InstanceId, &'static str)]) -> Log {
    let log: Log = Rc::default();
    let names: Rc<HashMap<InstanceId, &'static str>> = Rc::new(labels.iter().copied().collect());
    let signals = [
        (Signal::Changed, "Changed"),
        (Signal::property_changed("Parent"), "PropSignal(Parent)"),
        (Signal::property_changed("Name"), "PropSignal(Name)"),
        (Signal::ChildAdded, "ChildAdded"),
        (Signal::ChildRemoved, "ChildRemoved"),
        (Signal::DescendantAdded, "DescendantAdded"),
        (Signal::DescendantRemoving, "DescendantRemoving"),
        (Signal::AncestryChanged, "AncestryChanged"),
        (Signal::Destroying, "Destroying"),
    ];
    for &(id, label) in labels {
        for (signal, text) in &signals {
            let (log, names, text) = (log.clone(), names.clone(), *text);
            let takes_args = !matches!(signal, Signal::PropertyChanged(_) | Signal::Destroying);
            dm.borrow_mut()
                .connect(
                    id,
                    signal.clone(),
                    Rc::new(move |args: &[Value]| {
                        let args: Vec<String> = args.iter().map(|a| show(&names, a)).collect();
                        log.borrow_mut().push(if takes_args {
                            format!("{label}.{text}({})", args.join(","))
                        } else {
                            assert!(args.is_empty());
                            format!("{label}.{text}")
                        });
                    }),
                )
                .unwrap();
        }
    }
    log
}

fn drain(dm: &Rc<RefCell<DataModel>>, log: &Log) -> Vec<String> {
    flush(dm).unwrap();
    std::mem::take(&mut *log.borrow_mut())
}

#[test]
fn measured_scenario_fires_in_the_observed_order() {
    let dm = model();
    let a = named(&dm, "Part", "A");
    let b = named(&dm, "Part", "B");
    let c = named(&dm, "Part", "C");
    let d = named(&dm, "Part", "D");
    dm.borrow_mut().set_parent(b, Some(a)).unwrap();
    dm.borrow_mut().set_parent(d, Some(c)).unwrap();
    let log = record_all(&dm, &[(a, "A"), (b, "B"), (c, "C"), (d, "D")]);

    dm.borrow_mut().set(c, "Parent", Value::from(b)).unwrap();
    assert_eq!(
        drain(&dm, &log),
        [
            "B.DescendantAdded(C)",
            "A.DescendantAdded(C)",
            "B.DescendantAdded(D)",
            "A.DescendantAdded(D)",
            "B.ChildAdded(C)",
            "D.AncestryChanged(C,B)",
            "C.AncestryChanged(C,B)",
            "C.Changed(Parent)",
            "C.PropSignal(Parent)",
        ]
    );

    {
        let mut dm = dm.borrow_mut();
        dm.set(c, "Name", Value::string("C2")).unwrap();
        dm.set(c, "Transparency", Value::Number(0.5)).unwrap();
        dm.set(c, "Transparency", Value::Number(0.5)).unwrap();
        dm.set(c, "Name", Value::string("C")).unwrap();
    }
    assert_eq!(
        drain(&dm, &log),
        [
            "C.Changed(Name)",
            "C.PropSignal(Name)",
            "C.Changed(Transparency)",
            "C.Changed(Name)",
            "C.PropSignal(Name)",
        ]
    );

    dm.borrow_mut().set_parent(c, Some(a)).unwrap();
    assert_eq!(
        drain(&dm, &log),
        [
            "B.DescendantRemoving(C)",
            "B.DescendantRemoving(D)",
            "B.ChildRemoved(C)",
            "A.ChildAdded(C)",
            "D.AncestryChanged(C,A)",
            "C.AncestryChanged(C,A)",
            "C.Changed(Parent)",
            "C.PropSignal(Parent)",
        ]
    );

    dm.borrow_mut().set(c, "Parent", Value::Nil).unwrap();
    assert_eq!(
        drain(&dm, &log),
        [
            "A.DescendantRemoving(C)",
            "A.DescendantRemoving(D)",
            "A.ChildRemoved(C)",
            "D.AncestryChanged(C,nil)",
            "C.AncestryChanged(C,nil)",
            "C.Changed(Parent)",
            "C.PropSignal(Parent)",
        ]
    );

    dm.borrow_mut().set_parent(c, Some(b)).unwrap();
    drain(&dm, &log);
    dm.borrow_mut().destroy(c).unwrap();
    assert_eq!(
        drain(&dm, &log),
        [
            "C.Destroying",
            "B.DescendantRemoving(C)",
            "A.DescendantRemoving(C)",
            "B.DescendantRemoving(D)",
            "A.DescendantRemoving(D)",
            "B.ChildRemoved(C)",
            "D.AncestryChanged(C,nil)",
            "C.AncestryChanged(C,nil)",
            "C.Changed(Parent)",
            "C.PropSignal(Parent)",
            "D.Destroying",
            "C.DescendantRemoving(D)",
            "C.ChildRemoved(D)",
            "D.AncestryChanged(D,nil)",
            "D.Changed(Parent)",
            "D.PropSignal(Parent)",
        ]
    );

    // The destruction ended the connections of C and D, and only theirs.
    let mut dm = dm.borrow_mut();
    assert_eq!(dm.children(c).unwrap(), []);
    assert_eq!(dm.parent(d).unwrap(), None);
    dm.fire(c, &Signal::Changed, &[Value::string("x")]).unwrap();
    dm.fire(d, &Signal::Destroying, &[]).unwrap();
    assert!(!dm.has_pending());
    dm.fire(a, &Signal::Changed, &[Value::string("x")]).unwrap();
    assert!(dm.has_pending());
}

#[test]
fn destroy_disconnects_but_an_earlier_disconnect_still_cancels() {
    let dm = model();
    let a = named(&dm, "Folder", "A");
    let log: Log = Rc::default();
    let listener = |text: &'static str| {
        let log = log.clone();
        Rc::new(move |_: &[Value]| log.borrow_mut().push(text.to_owned()))
    };
    let kept = dm
        .borrow_mut()
        .connect(a, Signal::Destroying, listener("kept"))
        .unwrap();
    let dropped = dm
        .borrow_mut()
        .connect(a, Signal::Destroying, listener("dropped"))
        .unwrap();
    dm.borrow_mut().disconnect(dropped);
    dm.borrow_mut().destroy(a).unwrap();
    assert!(!dm.borrow().is_connected(kept));
    assert!(!dm.borrow().is_connected(dropped));
    flush(&dm).unwrap();
    assert_eq!(*log.borrow(), ["kept"]);

    dm.borrow_mut().destroy(a).unwrap();
    flush(&dm).unwrap();
    assert_eq!(log.borrow().len(), 1, "a second destroy fires nothing");
}

#[test]
fn a_common_ancestor_sees_neither_removing_nor_added() {
    let dm = model();
    let top = named(&dm, "Folder", "Top");
    let left = named(&dm, "Folder", "Left");
    let right = named(&dm, "Folder", "Right");
    let x = named(&dm, "Folder", "X");
    {
        let mut dm = dm.borrow_mut();
        dm.set_parent(left, Some(top)).unwrap();
        dm.set_parent(right, Some(top)).unwrap();
        dm.set_parent(x, Some(left)).unwrap();
    }
    let log = record_all(
        &dm,
        &[(top, "Top"), (left, "Left"), (right, "Right"), (x, "X")],
    );
    dm.borrow_mut().set_parent(x, Some(right)).unwrap();
    assert_eq!(
        drain(&dm, &log),
        [
            "Left.DescendantRemoving(X)",
            "Left.ChildRemoved(X)",
            "Right.DescendantAdded(X)",
            "Right.ChildAdded(X)",
            "X.AncestryChanged(X,Right)",
            "X.Changed(Parent)",
            "X.PropSignal(Parent)",
        ]
    );
}

#[test]
fn a_move_between_two_trees_fires_in_the_observed_order() {
    let dm = model();
    let old_top = named(&dm, "Folder", "OldTop");
    let old = named(&dm, "Folder", "Old");
    let new_top = named(&dm, "Folder", "NewTop");
    let new = named(&dm, "Folder", "New");
    let x = named(&dm, "Folder", "X");
    let inner = named(&dm, "Folder", "Inner");
    let deep = named(&dm, "Folder", "Deep");
    {
        let mut dm = dm.borrow_mut();
        dm.set_parent(old, Some(old_top)).unwrap();
        dm.set_parent(new, Some(new_top)).unwrap();
        dm.set_parent(x, Some(old)).unwrap();
        dm.set_parent(inner, Some(x)).unwrap();
        dm.set_parent(deep, Some(inner)).unwrap();
    }
    let log = record_all(
        &dm,
        &[
            (old_top, "OldTop"),
            (old, "Old"),
            (new_top, "NewTop"),
            (new, "New"),
            (x, "X"),
            (inner, "Inner"),
            (deep, "Deep"),
        ],
    );
    dm.borrow_mut().set_parent(x, Some(new)).unwrap();
    assert_eq!(
        drain(&dm, &log),
        [
            "Old.DescendantRemoving(X)",
            "OldTop.DescendantRemoving(X)",
            "Old.DescendantRemoving(Inner)",
            "OldTop.DescendantRemoving(Inner)",
            "Old.DescendantRemoving(Deep)",
            "OldTop.DescendantRemoving(Deep)",
            "Old.ChildRemoved(X)",
            "New.DescendantAdded(X)",
            "NewTop.DescendantAdded(X)",
            "New.DescendantAdded(Inner)",
            "NewTop.DescendantAdded(Inner)",
            "New.DescendantAdded(Deep)",
            "NewTop.DescendantAdded(Deep)",
            "New.ChildAdded(X)",
            "Deep.AncestryChanged(X,New)",
            "Inner.AncestryChanged(X,New)",
            "X.AncestryChanged(X,New)",
            "X.Changed(Parent)",
            "X.PropSignal(Parent)",
        ]
    );
}
