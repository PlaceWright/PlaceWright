//! What scripts have drawn into each `WireframeHandleAdornment`, on its way to whatever
//! shows it: its lines are no properties, so the tree does not hold them. And, on its way
//! back, what was drawn of the adornments that can be taken hold of.

use std::collections::HashMap;
use std::rc::Rc;

use crate::value::CFrame;
use crate::{DataModel, InstanceId, Signal};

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

/// Which part of an adornment the pointer is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// The one thing a `HandleAdornment` is.
    Whole,
    /// The handle on a face, by the number of its `NormalId` item.
    Face(u32),
    /// The ring about an axis, by the number of its `Axis` item.
    Ring(u32),
}

/// What stands before a handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleDepth {
    /// Solid things hide it.
    Hidden,
    /// It shows through them.
    Through,
    /// It lies on everything, and on those of a lower number.
    OnTop(i32),
}

/// An adornment as it was drawn, for the pointer to find: whatever draws them says what
/// it drew, so that what is seen is what is pressed.
#[derive(Clone, Debug, PartialEq)]
pub struct Handle {
    pub id: InstanceId,
    pub grip: Grip,
    /// Where it stands. Its look direction is the way a face's handle is pulled, and the
    /// axis a ring turns about.
    pub at: CFrame,
    /// In the world, anticlockwise seen from outside: from behind they are not there.
    pub triangles: Vec<[[f32; 3]; 3]>,
    /// In the world, from one end to the other, each so many pixels wide.
    pub lines: Vec<([f32; 3], [f32; 3], f32)>,
    pub depth: HandleDepth,
}

/// The classes whose handles the pointer can take hold of, and what each tells of it.
pub const HANDLE_SIGNALS: [(&str, &[&str]); 3] = [
    ("Handles", GRIPPED),
    ("ArcHandles", GRIPPED),
    ("HandleAdornment", TOUCHED),
];

const GRIPPED: &[&str] = &[
    "MouseButton1Down",
    "MouseButton1Up",
    "MouseDrag",
    "MouseEnter",
    "MouseLeave",
];

const TOUCHED: &[&str] = &[
    "MouseButton1Down",
    "MouseButton1Up",
    "MouseEnter",
    "MouseLeave",
];

/// Whether the pointer can take hold of an adornment: it is in a `PlayerGui` or the
/// `CoreGui`, and a script listens to what it tells.
pub fn is_live(model: &DataModel, id: InstanceId) -> bool {
    let signals = HANDLE_SIGNALS.iter();
    let listened = signals
        .filter(|(class, _)| model.is_a(id, class) == Ok(true))
        .flat_map(|(_, signals)| signals.iter())
        .any(|signal| model.is_listened(id, &Signal::named(*signal)));
    let mut at = if listened {
        model.parent(id).ok().flatten()
    } else {
        None
    };
    while let Some(id) = at {
        if matches!(model.class_name(id).as_deref(), Ok("PlayerGui" | "CoreGui")) {
            return true;
        }
        at = model.parent(id).ok().flatten();
    }
    false
}
