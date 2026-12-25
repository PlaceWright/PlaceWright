//! A tree of a test's own: making one, putting instances in it and reading what they hold.
//! A read of what is not there, or is of another type, panics, which fails the test.

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::places::classes;

/// An empty tree, with the class data of every class there is.
pub fn model() -> DataModel {
    DataModel::new(classes())
}

/// A new instance of any class in another, named for its class.
///
/// # Panics
/// If the tree does not take it.
pub fn child(model: &mut DataModel, class: &str, parent: InstanceId) -> InstanceId {
    let id = model.create_unchecked(class).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

/// As [`child`], with a name of its own, which it has before it is put in the other.
///
/// # Panics
/// If the tree does not take it.
pub fn named(model: &mut DataModel, class: &str, name: &str, parent: InstanceId) -> InstanceId {
    let id = model.create_unchecked(class).unwrap();
    model.set(id, "Name", Value::string(name)).unwrap();
    model.set_parent(id, Some(parent)).unwrap();
    id
}

/// What an instance's property is.
///
/// # Panics
/// If it has none of that name.
pub fn get(model: &DataModel, id: InstanceId, property: &str) -> Value {
    let value = model.get(id, property);
    value.unwrap_or_else(|error| panic!("{property}: {error}"))
}

/// The `CFrame` of a part, or of whatever else has one.
///
/// # Panics
/// If it has none.
pub fn cframe(model: &DataModel, id: InstanceId) -> CFrame {
    frame(model, id, "CFrame")
}

/// A property that is a `CFrame`, such as `C0`.
///
/// # Panics
/// If it is not one.
pub fn frame(model: &DataModel, id: InstanceId, property: &str) -> CFrame {
    match get(model, id, property) {
        Value::CFrame(frame) => frame,
        other => panic!("{property} is {other:?}"),
    }
}

/// Where the `CFrame` of a part is.
///
/// # Panics
/// If it has none.
pub fn position(model: &DataModel, id: InstanceId) -> [f32; 3] {
    cframe(model, id).position
}

/// A property that is a `Vector3`.
///
/// # Panics
/// If it is not one.
pub fn vector(model: &DataModel, id: InstanceId, property: &str) -> [f32; 3] {
    match get(model, id, property) {
        Value::Vector3(vector) => vector,
        other => panic!("{property} is {other:?}"),
    }
}

/// Whether each of the three numbers is within `by` of the other's.
pub fn near(a: [f32; 3], b: [f32; 3], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}
