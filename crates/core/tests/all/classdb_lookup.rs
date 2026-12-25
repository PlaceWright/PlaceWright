//! Class data lookups.

use placewright_core::{ClassDb, ClassTags, PropertyInfo, Value, ValueType};

fn db() -> ClassDb {
    let none = ClassTags::default();
    let mut b = ClassDb::builder();
    // A property may be added before its class.
    b.add_property(
        "Base",
        PropertyInfo::new("Size", ValueType::Number).with_default(Value::Number(1.0)),
    );
    b.add_class(
        "Base",
        None,
        ClassTags {
            not_creatable: true,
            ..none
        },
    )
    .add_class("Mid", Some("Base"), none)
    .add_class("Leaf", Some("Mid"), none)
    .add_property(
        "Mid",
        PropertyInfo::new("Label", ValueType::String).read_only(),
    )
    .add_default("Mid", "Size", Value::Number(2.0))
    .add_enum("Shape", [("Ball", 0), ("Block", 1), ("Cube", 1)])
    // Bad data: a superclass loop must not hang a lookup.
    .add_class("LoopA", Some("LoopB"), none)
    .add_class("LoopB", Some("LoopA"), none);
    b.build()
}

#[test]
fn lookups_walk_the_superclass_chain() {
    let db = db();
    assert_eq!(
        db.class("Leaf").unwrap().superclass().map(|s| &**s),
        Some("Mid")
    );
    assert!(db.class("Base").unwrap().tags().not_creatable);
    assert!(db.class("Nope").is_none());
    assert!(db.is_a("Leaf", "Base"));
    assert!(db.is_a("Leaf", "Leaf"));
    assert!(!db.is_a("Base", "Leaf"));
    assert!(db.is_a("Unknown", "Unknown"));
    assert!(!db.is_a("Unknown", "Base"));

    assert_eq!(
        db.property("Leaf", "Size").unwrap().value_type,
        ValueType::Number
    );
    assert!(db.property("Leaf", "Label").unwrap().tags.read_only);
    assert!(db.property("Base", "Label").is_none());
    assert!(db.property("Leaf", "Nope").is_none());

    assert_eq!(db.default("Base", "Size"), Some(&Value::Number(1.0)));
    assert_eq!(db.default("Leaf", "Size"), Some(&Value::Number(2.0)));
    assert_eq!(db.default("Leaf", "Label"), None);
    assert_eq!(db.default("Leaf", "Nope"), None);
}

#[test]
fn enum_items_by_name_or_number() {
    let db = db();
    assert_eq!(db.enum_item("Shape", "Block").unwrap().value, 1);
    assert_eq!(&*db.enum_item("Shape", 0).unwrap().name, "Ball");
    assert_eq!(&*db.enum_item("Shape", 1).unwrap().name, "Block");
    assert!(db.enum_item("Shape", "Wedge").is_none());
    assert!(db.enum_item("Shape", 9).is_none());
    assert!(db.enum_item("Nope", 0).is_none());
    assert_eq!(db.enum_info("Shape").unwrap().items().len(), 3);
}

#[test]
fn a_superclass_loop_ends() {
    let db = db();
    assert!(!db.is_a("LoopA", "Base"));
    assert!(db.property("LoopA", "Size").is_none());
    assert!(db.default("LoopB", "Size").is_none());
}
