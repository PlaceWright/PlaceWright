//! Which script made an instance, and at which line of it, for a tool that shows a game as it
//! runs. Nothing is written down until such a tool asks for it.

use std::cell::RefCell;

use mlua::Lua;
use placewright_core::{DataModel, InstanceId};

use super::unbuilt;
use crate::runtime::{Runtime, Shared};

/// A script by the name its errors have, and a line of it.
pub type Maker = (String, usize);

/// What is kept with an instance that a script made.
#[derive(Default)]
struct MadeBy(RefCell<Option<Maker>>);

/// Writes down that the script which runs now made this one.
pub(super) fn note(lua: &Lua, shared: &Shared, id: InstanceId) {
    if !shared.notes_makers.get() {
        return;
    }
    if let Ok(made) = shared.model.borrow().attached::<MadeBy>(id) {
        *made.0.borrow_mut() = unbuilt::place(lua);
    }
}

impl Runtime {
    /// Has every instance that a script makes from now on remember that script, for
    /// [`maker_of`](Self::maker_of).
    pub fn note_makers(&self) {
        self.shared.notes_makers.set(true);
    }

    /// The script that made an instance, or what it is in, as it made that.
    pub fn maker_of(&self, id: InstanceId) -> Option<Maker> {
        self.maker_in(&self.shared.model.borrow(), id)
    }

    /// The same for one who holds the tree.
    pub fn maker_in(&self, model: &DataModel, id: InstanceId) -> Option<Maker> {
        if !self.shared.notes_makers.get() {
            return None;
        }
        let above = |id: &InstanceId| model.parent(*id).ok().flatten();
        std::iter::successors(Some(id), above).find_map(|id| {
            let made = model.attached::<MadeBy>(id).ok()?;
            let made = made.0.borrow();
            made.clone()
        })
    }
}
