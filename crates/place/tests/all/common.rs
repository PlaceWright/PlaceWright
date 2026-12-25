//! Helpers shared by the place tests: describing a tree as text so two can be compared.

use placewright_classdata::other_variant;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_testkit::tree;

/// A value as text. Unlike `==` on values, this looks inside `Other`, and it names an
/// instance by its path, so it can compare values from two trees.
pub fn describe(model: &DataModel, value: &Value) -> String {
    match value {
        Value::Instance(Some(id)) => format!("Instance({})", model.full_name(*id).unwrap()),
        Value::Other(other) => format!("Other({}, {:?})", other.type_name(), other_variant(other)),
        plain => format!("{plain:?}"),
    }
}

fn describe_into(
    model: &DataModel,
    id: InstanceId,
    depth: usize,
    with: bool,
    out: &mut Vec<String>,
) {
    let indent = "  ".repeat(depth);
    let class = model.class_name(id).unwrap();
    let name = model.name(id).unwrap();
    out.push(format!("{indent}[{class}] {name}"));
    if with {
        let mut properties: Vec<_> = model.properties(id).unwrap().collect();
        properties.sort_by_key(|(name, _)| *name);
        for (name, value) in properties {
            out.push(format!("{indent}  {name} = {}", describe(model, value)));
        }
    }
    for child in model.children(id).unwrap() {
        describe_into(model, child, depth + 1, with, out);
    }
}

/// One block of lines per service, in tree order: the service and everything under it,
/// each with its explicitly set properties if `with_properties`.
pub fn blocks(model: &DataModel, with_properties: bool) -> Vec<Vec<String>> {
    model
        .children(model.root())
        .unwrap()
        .into_iter()
        .map(|service| {
            let mut out = Vec::new();
            describe_into(model, service, 0, with_properties, &mut out);
            out
        })
        .collect()
}

/// The whole tree as lines, in tree order.
pub fn lines(model: &DataModel, with_properties: bool) -> Vec<String> {
    blocks(model, with_properties).concat()
}

/// The whole tree as lines, with the services in order of their first line (class and
/// name). Everything below a service stays in tree order.
pub fn lines_by_service(model: &DataModel, with_properties: bool) -> Vec<String> {
    let mut blocks = blocks(model, with_properties);
    blocks.sort_by(|a, b| a[0].cmp(&b[0]));
    blocks.concat()
}

/// The first few places where two lists of lines differ, for a failure message.
pub fn differences(left: &[String], right: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for index in 0..left.len().max(right.len()) {
        let (a, b) = (left.get(index), right.get(index));
        if a != b {
            found.push(format!(
                "line {}:\n  left:  {a:?}\n  right: {b:?}",
                index + 1
            ));
            if found.len() == 10 {
                break;
            }
        }
    }
    found
}

/// The instance at a path of names from the root, such as `Workspace.Baseplate.Texture`.
pub fn at(model: &DataModel, path: &str) -> InstanceId {
    path.split('.').fold(model.root(), |parent, name| {
        model
            .find_first_child(parent, name)
            .unwrap()
            .unwrap_or_else(|| panic!("no `{name}` in `{path}`"))
    })
}

/// A property of the instance at a path.
pub fn get(model: &DataModel, path: &str, property: &str) -> Value {
    tree::get(model, at(model, path), property)
}
