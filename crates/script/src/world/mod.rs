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
pub(crate) mod terrain;
pub(crate) mod wires;

use std::rc::Rc;

use placewright_core::{InstanceId, Value};

use crate::runtime::Shared;

const PERSISTENT_LOADED: &str = "PersistentLoaded";
pub(crate) const SIGNALS: (&str, &[&str]) = ("Workspace", &[PERSISTENT_LOADED]);

/// Fires `Workspace.PersistentLoaded` for a player whose client has the persistent models,
/// as it has every other: the whole place is sent before it joins.
pub(crate) fn persistent_loaded(shared: &Rc<Shared>, player: InstanceId) {
    let workspace = shared.model.borrow().service("Workspace");
    if let Some(workspace) = workspace {
        let player = [Value::Instance(Some(player))];
        crate::runtime::signal::fire(shared, workspace, PERSISTENT_LOADED, &player);
    }
}
