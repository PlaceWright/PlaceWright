//! What scripts have drawn into each `WireframeHandleAdornment`, on its way to whatever
//! shows it: its lines are no properties, so the tree does not hold them.

use std::collections::HashMap;
use std::rc::Rc;

use crate::InstanceId;

/// The class.
pub const WIREFRAME: &str = "WireframeHandleAdornment";

/// One line or label, in the space of what the adornment is on, as the adornment's
/// properties were when it was added.
#[derive(Clone, Debug, PartialEq)]
pub struct WireMark {
    pub shape: WireShape,
    pub color: [f32; 3],
    /// 0 shows it, 1 hides it.
    pub transparency: f32,
    /// How wide a line is, in pixels.
    pub thickness: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WireShape {
    Line {
        from: [f32; 3],
        to: [f32; 3],
    },
    /// `size` is the height of a line of it, in pixels.
    Text {
        at: [f32; 3],
        text: Rc<str>,
        size: f32,
    },
}

/// The marks of each adornment that has any, in the order they were added.
pub type Wires = HashMap<InstanceId, Vec<WireMark>>;
