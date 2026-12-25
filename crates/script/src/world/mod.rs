//! The methods of `Workspace`, its terrain, materials and camera.

pub(crate) mod camera;
pub(crate) mod cells;
pub(crate) mod contacts;
pub(crate) mod groups;
pub(crate) mod host;
pub(crate) mod joining;
pub(crate) mod materials;
pub(crate) mod movers;
pub(crate) mod params;
pub(crate) mod parts;
pub(crate) mod paths;
pub(crate) mod queries;
pub(crate) mod streaming;
pub(crate) mod terrain;
pub(crate) mod wires;

use std::rc::Rc;

use placewright_core::{InstanceId, Listener, Signal, Value};

use crate::runtime::Shared;

/// Calls `take` with each instance of `class` in `Workspace`, and with each that enters it
/// from now on.
pub(crate) fn on_arrival(
    shared: &Rc<Shared>,
    class: &'static str,
    take: impl Fn(&Shared, InstanceId) + 'static,
) {
    let mut model = shared.model.borrow_mut();
    let Some(workspace) = model.service("Workspace") else {
        return;
    };
    for id in model.descendants(workspace).unwrap_or_default() {
        if model.is_a(id, class) == Ok(true) {
            take(shared, id);
        }
    }
    let weak = Rc::downgrade(shared);
    let arrived: Listener = Rc::new(move |args: &[Value]| {
        let (Some(shared), Some(Value::Instance(Some(id)))) = (weak.upgrade(), args.first()) else {
            return;
        };
        if shared.model.borrow().is_a(*id, class) == Ok(true) {
            take(&shared, *id);
        }
    });
    let _ = model.connect(workspace, Signal::DescendantAdded, arrived);
}
