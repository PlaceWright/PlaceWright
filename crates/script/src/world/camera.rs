//! The current camera: what the host reads to draw a frame, and the viewport size it
//! reports.

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;

/// What the host needs of the current camera to draw a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    /// The camera instance: `Workspace.CurrentCamera`.
    pub instance: InstanceId,
    /// Where the camera is and how it is turned. It looks along the frame's look
    /// direction, the opposite of the rotation's third column.
    pub cframe: CFrame,
    /// The vertical field of view, in degrees.
    pub field_of_view: f32,
}

/// `Workspace.CurrentCamera`, if it is a camera that still exists.
fn current(model: &DataModel) -> Option<InstanceId> {
    let workspace = model.service("Workspace")?;
    match model.get(workspace, "CurrentCamera").ok()? {
        Value::Instance(Some(camera)) if model.is_a(camera, "Camera").unwrap_or(false) => {
            Some(camera)
        }
        _ => None,
    }
}

/// The current camera as the host draws it, or `None` if there is none.
pub(crate) fn view(shared: &Shared) -> Option<CameraView> {
    let model = shared.model.borrow();
    let instance = current(&model)?;
    let Value::CFrame(cframe) = model.get(instance, "CFrame").ok()? else {
        return None;
    };
    let field_of_view = match model.get(instance, "FieldOfView") {
        Ok(Value::Number(degrees)) => degrees as f32,
        Ok(Value::Int(degrees)) => degrees as f32,
        _ => 70.0,
    };
    Some(CameraView {
        instance,
        cframe,
        field_of_view,
    })
}

/// The current camera. If the workspace names none, its first `Camera` child becomes
/// the current one, and if it has none, a new one is made.
fn ensure(model: &mut DataModel) -> Option<InstanceId> {
    if let Some(camera) = current(model) {
        return Some(camera);
    }
    let workspace = model.service("Workspace")?;
    let camera = match model.find_first_child_of_class(workspace, "Camera").ok()? {
        Some(camera) => camera,
        None => {
            let camera = model.create("Camera").ok()?;
            model.set_parent(camera, Some(workspace)).ok()?;
            camera
        }
    };
    model
        .set(workspace, "CurrentCamera", Value::Instance(Some(camera)))
        .ok()?;
    Some(camera)
}

/// Sets the size of what the host draws into, in pixels, as the current camera's
/// `ViewportSize`. Scripts cannot set that property; the host can.
pub(crate) fn set_viewport_size(shared: &Shared, size: [f32; 2]) {
    {
        let mut model = shared.model.borrow_mut();
        let Some(camera) = ensure(&mut model) else {
            return;
        };
        let _ = model.set_unchecked(camera, "ViewportSize", Value::Vector2(size));
    }
    flush_if_immediate(shared);
}
