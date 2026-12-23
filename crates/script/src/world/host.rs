//! The host's simulated world, which answers what scripts ask of parts.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use placewright_core::world::PartWorld;

use crate::world::contacts::Bound;

/// What this crate keeps of the world the host simulates. Without a host's, nothing
/// is where anything is asked for.
#[derive(Default)]
pub(crate) struct WorldState {
    host: RefCell<Option<Rc<dyn PartWorld>>>,
    /// Who is told of the contacts of a part.
    pub(crate) bound: RefCell<Vec<Bound>>,
    pub(crate) last_bound: Cell<u64>,
}

impl WorldState {
    pub(crate) fn set(&self, host: Rc<dyn PartWorld>) {
        *self.host.borrow_mut() = Some(host);
    }

    pub(crate) fn host(&self) -> Option<Rc<dyn PartWorld>> {
        self.host.borrow().clone()
    }
}
