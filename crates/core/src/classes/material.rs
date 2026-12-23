//! `MaterialService` and the `MaterialVariant`s in it.

use crate::{DataModel, InstanceId, Value};

/// The service that holds the variants.
pub const SERVICE: &str = "MaterialService";

/// The name of the variant that stands in for a base material wherever a part names
/// none, by the material's name: what `MaterialService` keeps under `GrassName` and
/// the like.
pub fn override_of(model: &DataModel, material: &str) -> Option<std::rc::Rc<str>> {
    model
        .read(model.service(SERVICE)?)
        .text(&format!("{material}Name"))
}

/// The `MaterialVariant` of a name and base material under `MaterialService`: the
/// first found, as Studio uses only one of several alike.
pub fn find_variant(model: &DataModel, base: u32, name: &str) -> Option<InstanceId> {
    if name.is_empty() {
        return None;
    }
    let service = model.service(SERVICE)?;
    model.descendants(service).ok()?.into_iter().find(|&id| {
        let of = model.read(id);
        of.is("MaterialVariant")
            && model.name(id).is_ok_and(|n| &*n == name)
            && matches!(of.value("BaseMaterial"), Some(Value::Enum(item)) if item.value == base)
    })
}
