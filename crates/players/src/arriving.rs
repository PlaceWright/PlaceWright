//! Where the first character of a player who was teleported here is to appear.

use std::cell::RefCell;

use placewright_core::{DataModel, InstanceId};

/// The name of the `SpawnLocation` a teleport named, attached to the `Player` before its
/// first character is made. It counts once.
#[derive(Debug, Default)]
pub struct ArriveAt(RefCell<String>);

impl ArriveAt {
    pub fn set(&self, spawn: &str) {
        spawn.clone_into(&mut self.0.borrow_mut());
    }
}

/// The name for the character about to be made, if there is one.
pub(crate) fn take(model: &DataModel, player: InstanceId) -> Option<String> {
    let at = model.attached::<ArriveAt>(player).ok()?.0.take();
    (!at.is_empty()).then_some(at)
}
