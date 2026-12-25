//! A small hand-built class database shared by the tree tests.

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::{ClassDb, ClassTags, DataModel, InstanceId, PropertyInfo, Value, ValueType};

pub fn class_db() -> Rc<ClassDb> {
    let none = ClassTags::default();
    let abstract_class = ClassTags {
        not_creatable: true,
        ..none
    };
    let service = ClassTags {
        service: true,
        not_creatable: true,
        ..none
    };
    let mut b = ClassDb::builder();
    b.add_class("Instance", None, abstract_class)
        .add_class("Folder", Some("Instance"), none)
        .add_class("BasePart", Some("Instance"), abstract_class)
        .add_class("Part", Some("BasePart"), none)
        .add_class("StringValue", Some("Instance"), none)
        .add_class("IntValue", Some("Instance"), none)
        .add_class("ObjectValue", Some("Instance"), none)
        .add_class("Workspace", Some("Instance"), service)
        .add_class("Lighting", Some("Instance"), service)
        .add_class("Players", Some("Instance"), service)
        .add_class("Player", Some("Instance"), none)
        .add_property(
            "Players",
            PropertyInfo::new("LocalPlayer", ValueType::Instance),
        )
        .add_property(
            "Player",
            PropertyInfo::new("Character", ValueType::Instance),
        )
        .add_property(
            "Instance",
            PropertyInfo::new("Archivable", ValueType::Bool).with_default(Value::Bool(true)),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Transparency", ValueType::Number).with_default(Value::Number(0.0)),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Size", ValueType::Vector3).with_default(Value::Vector3([1.0; 3])),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("Mass", ValueType::Number)
                .with_default(Value::Number(1.0))
                .read_only(),
        )
        .add_property(
            "BasePart",
            PropertyInfo::new("NoDefault", ValueType::Number),
        )
        .add_default("Part", "Size", Value::Vector3([4.0, 1.0, 2.0]))
        .add_property(
            "StringValue",
            PropertyInfo::new("Value", ValueType::String).with_default(Value::string("")),
        )
        .add_property(
            "IntValue",
            PropertyInfo::new("Value", ValueType::Int).with_default(Value::Int(0)),
        )
        .add_property(
            "ObjectValue",
            PropertyInfo::new("Value", ValueType::Instance).with_default(Value::Instance(None)),
        );
    Rc::new(b.build())
}

pub fn model() -> Rc<RefCell<DataModel>> {
    Rc::new(RefCell::new(DataModel::new(class_db())))
}

/// Creates an instance of `class` named `name`.
pub fn named(dm: &Rc<RefCell<DataModel>>, class: &str, name: &str) -> InstanceId {
    let mut dm = dm.borrow_mut();
    let id = dm.create(class).unwrap();
    dm.set(id, "Name", Value::string(name)).unwrap();
    id
}
