//! What `Workspace` says of the world: its gravity, its wind and the camera in use.

use crate::{DataModel, InstanceId};

/// `Workspace.Gravity` of a new place, in studs per second squared.
pub const DEFAULT_GRAVITY: f32 = 196.2;

/// `Workspace.Gravity`, or that of a new place where it says none.
pub fn gravity(model: &DataModel) -> f32 {
    model
        .service("Workspace")
        .map_or(DEFAULT_GRAVITY, |workspace| {
            model.read(workspace).number("Gravity", DEFAULT_GRAVITY)
        })
}

/// `Workspace.GlobalWind`, or no wind where it says none.
pub fn wind(model: &DataModel) -> [f32; 3] {
    model
        .service("Workspace")
        .and_then(|workspace| model.read(workspace).finite_vector("GlobalWind"))
        .unwrap_or_default()
}

/// The instance `Workspace.CurrentCamera` names.
pub fn current_camera(model: &DataModel) -> Option<InstanceId> {
    model
        .read(model.service("Workspace")?)
        .instance("CurrentCamera")
}
