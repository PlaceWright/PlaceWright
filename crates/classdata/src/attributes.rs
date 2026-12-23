//! The attributes of an instance, as core values.

use placewright_core::{DataModel, InstanceId, Value};
use rbx_types::Variant;

use crate::{convert, other_variant};

/// An instance's attributes, by name, in the names' order.
pub fn attributes(model: &DataModel, id: InstanceId) -> Vec<(String, Value)> {
    let Ok(properties) = model.properties(id) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (_, value) in properties {
        let Value::Other(other) = value else {
            continue;
        };
        if let Some(Variant::Attributes(attributes)) = other_variant(other) {
            for (name, value) in attributes.iter() {
                // A text attribute is kept as bytes.
                let value = match value {
                    Variant::BinaryString(bytes) => {
                        Value::string(String::from_utf8_lossy(bytes.as_ref()))
                    }
                    value => convert(value, None, &|_| None),
                };
                found.push((name.clone(), value));
            }
        }
    }
    found
}
