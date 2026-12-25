//! What a script reads from an instance that the tree does not keep as it is read: what
//! follows from other properties, and the services the root and the workspace name.

use placewright_core::{constraint, effects, model, DataModel, InstanceId, Value};

use crate::runtime::Shared;

/// The value, or `None` for a property that reads as the tree keeps it.
pub(crate) fn read(shared: &Shared, model: &DataModel, id: InstanceId, key: &str) -> Option<Value> {
    let service = |class: &str| Some(Value::Instance(model.service(class)));
    if id == model.root() {
        match key {
            "Workspace" | "workspace" => return service("Workspace"),
            "RunService" => return service("RunService"),
            "lighting" => return service("Lighting"),
            _ => {}
        }
    }
    match key {
        model::WORLD_PIVOT if model.is_a(id, model::CLASS) == Ok(true) => {
            Some(Value::CFrame(match model.read(id).cframe(key) {
                Some(own) => own,
                None => model::pivot(model, id),
            }))
        }
        "FrameNumber" if model.is_a(id, "RunService") == Ok(true) => {
            Some(Value::Int(shared.frames.get()))
        }
        // A file does not store `Workspace.Terrain`: it is the workspace's one `Terrain`,
        // wherever that is among its children.
        "Terrain" if model.is_a(id, "Workspace") == Ok(true) => {
            match model.read(id).instance(key) {
                Some(_) => None,
                None => {
                    let found = model.find_first_child_of_class(id, key).ok().flatten();
                    Some(Value::Instance(found))
                }
            }
        }
        _ => constraint::worked_out(model, id, key)
            .or_else(|| effects::worked_out(model, id, key))
            .or_else(|| crate::playback::animation::worked_out(model, id, key))
            .or_else(|| crate::playback::sound::worked_out(shared, model, id, key))
            .or_else(|| crate::characters::worked_out(model, id, key))
            .or_else(|| crate::solid::worked_out(model, id, key))
            .or_else(|| crate::world::parts::worked_out(shared, id, key))
            .or_else(|| crate::world::cells::worked_out(model, id, key))
            .or_else(|| crate::interface::worked_out(shared, model, id, key))
            .or_else(|| crate::camera::worked_out(model, id, key))
            .or_else(|| crate::localization::worked_out(shared, model, id, key)),
    }
}
