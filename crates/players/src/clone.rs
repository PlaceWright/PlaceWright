//! Copying a subtree, as `Instance:Clone` does.

use std::collections::BTreeMap;

use placewright_core::{DataModel, Error, InstanceId, Value};

/// Copies an instance and everything under it. The copy has no parent. A reference
/// from inside the subtree to an instance inside it points at that instance's copy;
/// any other reference is kept as it is.
pub(crate) fn clone_tree(model: &mut DataModel, source: InstanceId) -> Result<InstanceId, Error> {
    let mut originals = vec![source];
    originals.extend(model.descendants(source)?);

    let mut copies = BTreeMap::new();
    for original in &originals {
        let class = model.class_name(*original)?;
        let copy = model.create_unchecked(&class)?;
        let name = model.name(*original)?;
        model.set(copy, "Name", Value::String(name))?;
        copies.insert(*original, copy);
    }
    for original in &originals {
        let copy = copies[original];
        let properties: Vec<(String, Value)> = model
            .properties(*original)?
            .map(|(name, value)| (name.to_owned(), value.clone()))
            .collect();
        for (name, value) in properties {
            let value = match value {
                Value::Instance(Some(target)) => {
                    Value::Instance(Some(copies.get(&target).copied().unwrap_or(target)))
                }
                other => other,
            };
            model.set_unchecked(copy, &name, value)?;
        }
    }
    for original in originals.iter().skip(1) {
        let parent = model.parent(*original)?.and_then(|p| copies.get(&p));
        model.set_parent(copies[original], parent.copied())?;
    }
    Ok(copies[&source])
}
