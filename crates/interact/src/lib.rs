//! What a player reaches for in the world: `ClickDetector`, `ProximityPrompt` and
//! `DragDetector`. See `.claude/docs/design/interaction.md`.
//!
//! A client's [`Interact`] follows the pointer and the keys, fires the signals there and
//! says a [`Word`] of each to the server. [`step`] runs on both sides after each step of
//! the simulation: it answers the words heard, and moves what is dragged on this side.
//! Neither runs a script: what a script gave a `DragDetector` is a function in
//! [`Functions`], called with nothing borrowed.

mod client;
mod drag;
mod motion;
mod prompt;
mod prompt_look;
mod reach;
mod server;

use std::cell::RefCell;
use std::rc::Rc;

use placewright_core::value::CFrame;
use placewright_core::word::INTERACT;
use placewright_core::world::PartWorld;
use placewright_core::{DataModel, InstanceId, Value};

pub use client::Interact;
pub use drag::{reference_frame, restart, Constrain, Functions, Permit, Style, Styled};
pub use prompt::{input_hold_begin, input_hold_end};
pub use reach::detector_for;
pub use server::step;

/// The kinds of [`Word`](placewright_core::word::Word) said between the sides.
mod words {
    use super::INTERACT;

    pub const HOVER_ENTER: u8 = INTERACT;
    pub const HOVER_LEAVE: u8 = INTERACT + 1;
    pub const CLICK: u8 = INTERACT + 2;
    pub const RIGHT_CLICK: u8 = INTERACT + 3;
    pub const HOLD_BEGAN: u8 = INTERACT + 4;
    pub const HOLD_ENDED: u8 = INTERACT + 5;
    pub const TRIGGERED: u8 = INTERACT + 6;
    pub const TRIGGER_ENDED: u8 = INTERACT + 7;
    pub const DRAG_START: u8 = INTERACT + 8;
    pub const DRAG_CONTINUE: u8 = INTERACT + 9;
    pub const DRAG_END: u8 = INTERACT + 10;
}

/// A tree that anything may borrow.
pub type Model = Rc<RefCell<DataModel>>;

/// What this side keeps with the root of its tree.
#[derive(Default)]
struct Stage {
    world: RefCell<Option<Rc<dyn PartWorld>>>,
    drags: RefCell<Vec<drag::Drag>>,
}

fn stage(model: &DataModel) -> Rc<Stage> {
    model
        .attached(model.root())
        .unwrap_or_else(|_| Rc::default())
}

/// Says which world parts of the tree are in: what rays meet, and what a physical drag
/// pushes. Whoever attaches the simulation does.
pub fn set_world(model: &DataModel, world: Rc<dyn PartWorld>) {
    *stage(model).world.borrow_mut() = Some(world);
}

/// A ray as signals and scripts have it.
pub fn ray_value((origin, direction): ([f32; 3], [f32; 3])) -> Value {
    let v = |[x, y, z]: [f32; 3]| rbx_types::Vector3::new(x, y, z);
    let ray = rbx_types::Ray::new(v(origin), v(direction));
    placewright_classdata::opaque(&rbx_types::Variant::Ray(ray))
}

fn player_value(player: Option<InstanceId>) -> Value {
    Value::Instance(player)
}

/// The numbers a frame crosses as: its position and its rows.
fn numbers_of(frame: &CFrame) -> [f32; 12] {
    let mut out = [0.0; 12];
    out[..3].copy_from_slice(&frame.position);
    for (row, at) in frame.rotation.iter().zip([3, 6, 9]) {
        out[at..at + 3].copy_from_slice(row);
    }
    out
}

fn frame_from(at: impl Fn(usize) -> f32) -> CFrame {
    let row = |from: usize| [at(from), at(from + 1), at(from + 2)];
    CFrame {
        position: row(0),
        rotation: [row(3), row(6), row(9)],
    }
    .orthonormalized()
}
