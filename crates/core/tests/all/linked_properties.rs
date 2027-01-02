//! Linked properties: views of a stored property, on a hand-built class database.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::{
    ClassDb, ClassTags, DataModel, Error, InstanceId, PropertyInfo, PropertyLink, Signal, Value,
    ValueType,
};

fn fahrenheit(celsius: &Value) -> Value {
    match celsius {
        Value::Number(c) => Value::Number(c * 1.8 + 32.0),
        _ => Value::Nil,
    }
}

fn set_fahrenheit(_: &Value, fahrenheit: Value) -> Option<Value> {
    match fahrenheit {
        Value::Number(f) if f.is_finite() => Some(Value::Number((f - 32.0) / 1.8)),
        _ => None,
    }
}

fn kelvin(celsius: &Value) -> Value {
    match celsius {
        Value::Number(c) => Value::Number(c + 273.15),
        _ => Value::Nil,
    }
}

fn set_kelvin(_: &Value, kelvin: Value) -> Option<Value> {
    match kelvin {
        Value::Number(k) => Some(Value::Number(k - 273.15)),
        _ => None,
    }
}

/// Nothing is colder than absolute zero.
fn at_least_absolute_zero(celsius: Value) -> Option<Value> {
    match celsius {
        Value::Number(c) => Some(Value::Number(c.max(-273.15))),
        _ => None,
    }
}

fn model() -> DataModel {
    let none = ClassTags::default();
    let mut b = ClassDb::builder();
    b.add_class("Instance", None, none)
        .add_class("Thermometer", Some("Instance"), none)
        .add_class("FineThermometer", Some("Thermometer"), none)
        .add_class("Folder", Some("Instance"), none)
        .add_property(
            "Thermometer",
            PropertyInfo::new("Celsius", ValueType::Number).with_default(Value::Number(0.0)),
        )
        .add_property(
            "Thermometer",
            PropertyInfo::new("Fahrenheit", ValueType::Number),
        )
        .add_property(
            "Thermometer",
            PropertyInfo::new("Kelvin", ValueType::Number),
        )
        .add_property(
            "Thermometer",
            PropertyInfo::new("Label", ValueType::String).with_default(Value::string("")),
        )
        .add_link(
            "Thermometer",
            PropertyLink::new("Celsius")
                .with_view("Fahrenheit", fahrenheit, set_fahrenheit)
                .with_view("Kelvin", kelvin, set_kelvin)
                .with_fires(["Kelvin", "Celsius", "Fahrenheit"])
                .with_normalize(at_least_absolute_zero),
        );
    DataModel::new(Rc::new(b.build()))
}

type Log = Rc<RefCell<Vec<String>>>;

fn record(model: &mut DataModel, id: InstanceId) -> Log {
    let log: Log = Rc::default();
    let changed = log.clone();
    let listener = Rc::new(move |args: &[Value]| match args {
        [Value::String(name)] => changed.borrow_mut().push(format!("Changed({name})")),
        other => panic!("unexpected arguments {other:?}"),
    });
    model.connect(id, Signal::Changed, listener).unwrap();
    for property in ["Celsius", "Fahrenheit", "Kelvin", "Label"] {
        let (log, text) = (log.clone(), format!("PropSignal({property})"));
        let listener = Rc::new(move |_: &[Value]| log.borrow_mut().push(text.clone()));
        let signal = Signal::property_changed(property);
        model.connect(id, signal, listener).unwrap();
    }
    log
}

fn fired(model: &mut DataModel, log: &Log) -> Vec<String> {
    for call in model.take_pending() {
        call.invoke();
    }
    std::mem::take(&mut *log.borrow_mut())
}

const ALL: [&str; 6] = [
    "Changed(Kelvin)",
    "PropSignal(Kelvin)",
    "Changed(Celsius)",
    "PropSignal(Celsius)",
    "Changed(Fahrenheit)",
    "PropSignal(Fahrenheit)",
];

#[test]
fn a_view_reads_from_the_stored_property() {
    let mut model = model();
    for class in ["Thermometer", "FineThermometer"] {
        let id = model.create(class).unwrap();
        // From the default, before anything is set.
        assert_eq!(model.get(id, "Fahrenheit").unwrap(), Value::Number(32.0));
        model.set(id, "Celsius", Value::Number(100.0)).unwrap();
        assert_eq!(model.get(id, "Fahrenheit").unwrap(), Value::Number(212.0));
        assert_eq!(model.get(id, "Kelvin").unwrap(), Value::Number(373.15));
    }
}

#[test]
fn setting_any_of_them_fires_the_links_list_in_order() {
    let mut model = model();
    for class in ["Thermometer", "FineThermometer"] {
        let id = model.create(class).unwrap();
        let log = record(&mut model, id);

        model.set(id, "Fahrenheit", Value::Number(212.0)).unwrap();
        assert_eq!(fired(&mut model, &log), ALL);
        assert_eq!(model.get(id, "Celsius").unwrap(), Value::Number(100.0));

        model.set(id, "Celsius", Value::Number(50.0)).unwrap();
        assert_eq!(fired(&mut model, &log), ALL);

        // The usual conversions still apply to a view.
        model.set(id, "Kelvin", Value::Int(300)).unwrap();
        assert_eq!(fired(&mut model, &log), ALL);
        assert_eq!(model.get(id, "Kelvin").unwrap(), Value::Number(300.0));

        // A property outside the link fires alone.
        model.set(id, "Label", Value::string("lab")).unwrap();
        assert_eq!(
            fired(&mut model, &log),
            ["Changed(Label)", "PropSignal(Label)"]
        );
    }
}

#[test]
fn the_same_value_fires_nothing() {
    let mut model = model();
    let id = model.create("Thermometer").unwrap();
    model.set(id, "Celsius", Value::Number(100.0)).unwrap();
    let log = record(&mut model, id);

    model.set(id, "Celsius", Value::Number(100.0)).unwrap();
    model.set(id, "Fahrenheit", Value::Number(212.0)).unwrap();
    let kelvin = model.get(id, "Kelvin").unwrap();
    model.set(id, "Kelvin", kelvin).unwrap();
    assert_eq!(fired(&mut model, &log), Vec::<String>::new());

    // The default counts as the value too.
    let fresh = model.create("Thermometer").unwrap();
    let log = record(&mut model, fresh);
    model.set(fresh, "Fahrenheit", Value::Number(32.0)).unwrap();
    model.set(fresh, "Celsius", Value::Number(0.0)).unwrap();
    assert_eq!(fired(&mut model, &log), Vec::<String>::new());
}

#[test]
fn a_value_the_link_turns_down_changes_nothing() {
    let mut model = model();
    let id = model.create("Thermometer").unwrap();
    let log = record(&mut model, id);
    model
        .set(id, "Fahrenheit", Value::Number(f64::INFINITY))
        .unwrap();
    assert_eq!(fired(&mut model, &log), Vec::<String>::new());
    assert_eq!(model.get(id, "Celsius").unwrap(), Value::Number(0.0));

    let error = model.set(id, "Fahrenheit", Value::Bool(true)).unwrap_err();
    assert!(matches!(error, Error::WrongType { .. }), "{error:?}");
}

#[test]
fn a_stored_value_is_normalized() {
    let mut model = model();
    let id = model.create("Thermometer").unwrap();
    model.set(id, "Celsius", Value::Number(-1000.0)).unwrap();
    assert_eq!(model.get(id, "Celsius").unwrap(), Value::Number(-273.15));
    assert_eq!(model.get(id, "Kelvin").unwrap(), Value::Number(0.0));
}

#[test]
fn only_the_stored_property_is_listed() {
    let mut model = model();
    let id = model.create("Thermometer").unwrap();
    model.set(id, "Fahrenheit", Value::Number(212.0)).unwrap();
    model
        .set_unchecked(id, "Kelvin", Value::Number(300.0))
        .unwrap();
    let stored: Vec<_> = model.properties(id).unwrap().collect();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].0, "Celsius");
    assert_eq!(model.get(id, "Kelvin").unwrap(), Value::Number(300.0));

    // What the view cannot take is kept as given, under the view's own name.
    model
        .set_unchecked(id, "Kelvin", Value::string("cold"))
        .unwrap();
    let names: Vec<&str> = model.properties(id).unwrap().map(|(n, _)| n).collect();
    assert_eq!(names, ["Celsius", "Kelvin"]);
    assert_eq!(model.get(id, "Kelvin").unwrap(), Value::Number(300.0));
}

#[test]
fn a_class_outside_the_link_is_untouched() {
    let mut model = model();
    let folder = model.create("Folder").unwrap();
    assert!(model.get(folder, "Fahrenheit").is_err());
    assert!(model.class_db().link("Folder", "Celsius").is_none());
    assert!(model.class_db().link("FineThermometer", "Kelvin").is_some());
    assert!(model.class_db().link("Thermometer", "Label").is_none());
}

fn assert_near(actual: [f32; 3], expected: [f32; 3]) {
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() < 1e-3, "{actual:?} is not {expected:?}");
    }
}

#[test]
fn orientation_is_yxz_and_rotation_is_xyz() {
    // Measured: an orientation of (10, 20, 30) reads as a rotation of
    // (10.628, 19.683, 26.384).
    let frame = CFrame::from_orientation([10.0, 20.0, 30.0]);
    assert_eq!(frame.position, [0.0; 3]);
    assert_near(frame.to_orientation(), [10.0, 20.0, 30.0]);
    assert_near(frame.to_euler_xyz(), [10.628, 19.683, 26.384]);
    let again = CFrame::from_euler_xyz(frame.to_euler_xyz());
    assert_near(again.to_orientation(), [10.0, 20.0, 30.0]);

    assert_eq!(CFrame::IDENTITY.to_orientation(), [0.0; 3]);
    assert_eq!(CFrame::IDENTITY.to_euler_xyz(), [0.0; 3]);
    assert_eq!(CFrame::from_orientation([0.0; 3]), CFrame::IDENTITY);
    assert_eq!(CFrame::from_euler_xyz([0.0; 3]), CFrame::IDENTITY);

    // A quarter turn about Y takes the X axis to minus Z.
    let quarter = CFrame::from_orientation([0.0, 90.0, 0.0]);
    let x_axis = [
        quarter.rotation[0][0],
        quarter.rotation[1][0],
        quarter.rotation[2][0],
    ];
    assert_near(x_axis, [0.0, 0.0, -1.0]);

    // The middle turn of each order stays within a quarter turn either way.
    for angles in [[-35.0, 170.0, -120.0], [80.0, -45.0, 10.0]] {
        assert_near(CFrame::from_orientation(angles).to_orientation(), angles);
    }
    for angles in [[170.0, -35.0, -120.0], [-45.0, 80.0, 10.0]] {
        assert_near(CFrame::from_euler_xyz(angles).to_euler_xyz(), angles);
    }
}

#[test]
fn a_quarter_turn_on_the_middle_axis_still_round_trips() {
    for x in [90.0, -90.0] {
        let frame = CFrame::from_orientation([x, 40.0, 0.0]);
        let angles = frame.to_orientation();
        assert_near(angles, [x, 40.0, 0.0]);
        let same = CFrame::from_orientation(angles);
        for (row, expected) in same.rotation.iter().zip(frame.rotation) {
            assert_near(*row, expected);
        }
    }
    for y in [90.0, -90.0] {
        let frame = CFrame::from_euler_xyz([25.0, y, 0.0]);
        assert_near(frame.to_euler_xyz(), [25.0, y, 0.0]);
    }
}

#[test]
fn moving_keeps_the_rotation_and_turning_keeps_the_position() {
    let turned = CFrame::from_orientation([10.0, 20.0, 30.0]);
    let moved = turned.with_position([1.0, 2.0, 3.0]);
    assert_eq!(moved.rotation, turned.rotation);
    assert_eq!(moved.position, [1.0, 2.0, 3.0]);
    let back = moved.with_rotation_of(CFrame::IDENTITY);
    assert_eq!(back, CFrame::from_position([1.0, 2.0, 3.0]));
}

/// A box whose `Radius` stands for both its corners.
fn box_with_corners() -> (DataModel, InstanceId) {
    let none = ClassTags::default();
    let mut b = ClassDb::builder();
    b.add_class("Instance", None, none)
        .add_class("Box", Some("Instance"), none);
    for name in ["Left", "Right"] {
        b.add_property(
            "Box",
            PropertyInfo::new(name, ValueType::Number).with_default(Value::Number(8.0)),
        );
    }
    b.add_property("Box", PropertyInfo::new("Radius", ValueType::Number))
        .add_spread("Box", "Radius", ["Left", "Right"]);
    let mut model = DataModel::new(Rc::new(b.build()));
    let id = model.create("Box").unwrap();
    (model, id)
}

#[test]
fn a_spread_sets_each_part_and_reads_the_first() {
    let (mut model, id) = box_with_corners();
    assert_eq!(model.get(id, "Radius"), Ok(Value::Number(8.0)));
    model.set(id, "Radius", Value::Number(3.0)).unwrap();
    assert_eq!(model.get(id, "Left"), Ok(Value::Number(3.0)));
    assert_eq!(model.get(id, "Right"), Ok(Value::Number(3.0)));
    model.set(id, "Right", Value::Number(5.0)).unwrap();
    assert_eq!(model.get(id, "Radius"), Ok(Value::Number(3.0)));
    model.set(id, "Left", Value::Number(1.0)).unwrap();
    assert_eq!(model.get(id, "Radius"), Ok(Value::Number(1.0)));
    let stored: Vec<_> = model.properties(id).unwrap().map(|(n, _)| n).collect();
    assert!(!stored.contains(&"Radius"));
    assert!(model.class_db().is_view("Box", "Radius"));
}

#[test]
fn a_spread_changes_when_its_first_part_does() {
    let (mut model, id) = box_with_corners();
    let log = record(&mut model, id);
    let fired = |model: &mut DataModel| {
        for call in model.take_pending() {
            call.invoke();
        }
        std::mem::take(&mut *log.borrow_mut())
            .into_iter()
            .filter(|line| line.starts_with("Changed"))
            .collect::<Vec<_>>()
    };
    model.set(id, "Radius", Value::Number(3.0)).unwrap();
    assert_eq!(
        fired(&mut model),
        ["Changed(Left)", "Changed(Radius)", "Changed(Right)"]
    );
    model.set(id, "Right", Value::Number(4.0)).unwrap();
    assert_eq!(fired(&mut model), ["Changed(Right)"]);
}

/// A sign whose `Lit` goes on with `Powered` and off with it.
#[test]
fn a_value_pulls_another_property_along() {
    let none = ClassTags::default();
    let (yes, no) = (Value::Bool(true), Value::Bool(false));
    let mut b = ClassDb::builder();
    b.add_class("Instance", None, none)
        .add_class("Sign", Some("Instance"), none);
    for name in ["Lit", "Powered"] {
        let property = PropertyInfo::new(name, ValueType::Bool).with_default(no.clone());
        b.add_property("Sign", property);
    }
    b.add_link(
        "Sign",
        PropertyLink::new("Lit").with_pull(yes.clone(), "Powered", yes.clone()),
    )
    .add_link(
        "Sign",
        PropertyLink::new("Powered").with_pull(no.clone(), "Lit", no.clone()),
    );
    let mut model = DataModel::new(Rc::new(b.build()));
    let sign = model.create("Sign").unwrap();
    let log: Log = Rc::default();
    let changed = log.clone();
    let listener = Rc::new(move |args: &[Value]| match args {
        [Value::String(name)] => changed.borrow_mut().push(name.to_string()),
        other => panic!("unexpected arguments {other:?}"),
    });
    model.connect(sign, Signal::Changed, listener).unwrap();
    let is = |model: &DataModel| ["Lit", "Powered"].map(|name| model.get(sign, name).unwrap());

    model.set(sign, "Lit", yes.clone()).unwrap();
    assert_eq!(is(&model), [yes.clone(), yes.clone()]);
    assert_eq!(fired(&mut model, &log), ["Lit", "Powered"]);
    // What it is already pulls nothing.
    model.set(sign, "Lit", yes.clone()).unwrap();
    assert_eq!(fired(&mut model, &log), [""; 0]);
    model.set_unchecked(sign, "Powered", no.clone()).unwrap();
    assert_eq!(is(&model), [no.clone(), no.clone()]);
    assert_eq!(fired(&mut model, &log), ["Powered", "Lit"]);

    // In two steps, for a host whose listeners run between them.
    let pulled = model.set_first(sign, "Lit", yes.clone()).unwrap();
    assert_eq!(is(&model), [yes.clone(), no.clone()]);
    assert_eq!(fired(&mut model, &log), ["Lit"]);
    model.pull(sign, pulled).unwrap();
    assert_eq!(is(&model), [yes.clone(), yes]);
    assert_eq!(fired(&mut model, &log), ["Powered"]);

    model.set_quietly(sign, "Powered", no.clone()).unwrap();
    assert_eq!(is(&model), [no.clone(), no]);
    assert_eq!(fired(&mut model, &log), [""; 0]);
}
