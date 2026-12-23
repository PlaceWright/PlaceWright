//! Who simulates each loose part: what scripts asked for, and how it is now. A game
//! server keeps it with its `Workspace`; whoever runs the physics decides it anew each
//! turn.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::tree::datamodel::DataModel;
use crate::InstanceId;

/// Who a script says is to simulate a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Whoever is near, or else the server.
    Auto,
    Server,
    Player(InstanceId),
}

/// The owners of a server's loose parts. Kept with the `Workspace` by
/// [`DataModel::attached`].
#[derive(Debug, Default)]
pub struct Ownership {
    /// What was asked of each part, with a number that is higher the later it was.
    wishes: RefCell<HashMap<InstanceId, (u64, Wish)>>,
    /// The player who simulates each part that the server does not.
    owners: RefCell<HashMap<InstanceId, InstanceId>>,
    /// The parts that are not anchored but held to one that is.
    held: RefCell<HashSet<InstanceId>>,
    /// The characters that are no player's and that a client was given: on the server
    /// all of them, on a client its own.
    given: RefCell<HashSet<InstanceId>>,
    /// How many times something was asked, and whether that was since the last turn.
    asked: Cell<u64>,
    fresh: Cell<bool>,
}

impl Ownership {
    /// The ownership kept with the tree's `Workspace`, if it has one.
    pub fn of(model: &DataModel) -> Option<Rc<Ownership>> {
        model.attached(model.service("Workspace")?).ok()
    }

    /// Asks who is to simulate a part, and with it all that is connected to it.
    pub fn ask(&self, part: InstanceId, wish: Wish) {
        self.asked.set(self.asked.get() + 1);
        self.fresh.set(true);
        let mut wishes = self.wishes.borrow_mut();
        wishes.insert(part, (self.asked.get(), wish));
        let mut owners = self.owners.borrow_mut();
        match wish {
            Wish::Player(player) => {
                owners.insert(part, player);
            }
            Wish::Server => {
                owners.remove(&part);
            }
            // It stays with whoever has it until the next turn.
            Wish::Auto => {}
        }
    }

    /// Whether something was asked since this was last called.
    pub fn take_asked(&self) -> bool {
        self.fresh.replace(false)
    }

    /// Says which characters that are no player's a client simulates.
    pub fn give(&self, characters: HashSet<InstanceId>) {
        *self.given.borrow_mut() = characters;
    }

    /// Whether a character that is no player's is a client's to simulate: on a client,
    /// this one's.
    pub fn is_given(&self, character: InstanceId) -> bool {
        self.given.borrow().contains(&character)
    }

    /// Whether a part is held to an anchored one, as of the last turn.
    pub fn is_held(&self, part: InstanceId) -> bool {
        self.held.borrow().contains(&part)
    }

    /// What was asked last of any of the parts.
    pub fn wish<'a>(&self, parts: impl IntoIterator<Item = &'a InstanceId>) -> Wish {
        let wishes = self.wishes.borrow();
        let last = parts
            .into_iter()
            .filter_map(|part| wishes.get(part))
            .max_by_key(|(n, _)| *n);
        last.map_or(Wish::Auto, |(_, wish)| *wish)
    }

    /// The player who simulates a part, or `None` for the server.
    pub fn owner(&self, part: InstanceId) -> Option<InstanceId> {
        self.owners.borrow().get(&part).copied()
    }

    /// Says how it is now: the player who simulates each part the server does not, and
    /// the parts held to an anchored one. What was asked of the parts `keep` says no to is
    /// forgotten.
    pub fn settle(
        &self,
        owners: HashMap<InstanceId, InstanceId>,
        held: HashSet<InstanceId>,
        keep: impl Fn(InstanceId) -> bool,
    ) {
        *self.owners.borrow_mut() = owners;
        *self.held.borrow_mut() = held;
        self.wishes.borrow_mut().retain(|part, _| keep(*part));
    }
}
