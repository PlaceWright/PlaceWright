//! How a game's pack says people look: its outfits, its users and everyone. The host
//! brings the list, which `placewright_native::details` writes.

use std::collections::BTreeMap;

use placewright_core::{DataModel, InstanceId};
use serde_json::{Map, Value as Json};

use super::choice::{Choice, Offer};
use super::look;

/// What the pack says, and the descriptions made of it so far.
#[derive(Debug, Default)]
pub(crate) struct Offered {
    /// Whether the host is still to bring it.
    pub(crate) coming: bool,
    list: Map<String, Json>,
    /// What players may choose, if they do.
    pub(crate) offer: Option<Offer>,
    made: BTreeMap<(&'static str, i64), InstanceId>,
}

/// The parts of the list, each by id.
const OUTFITS: &str = "Outfits";
const USERS: &str = "Users";

/// The part that says how everyone looks of whom nothing else is known.
const EVERYONE: &str = "Everyone";

impl Offered {
    pub(crate) fn read(list: &[u8]) -> Offered {
        let list: Map<String, Json> = serde_json::from_slice(list).unwrap_or_default();
        Offered {
            offer: Offer::read(&list),
            list,
            ..Offered::default()
        }
    }

    /// The description of an outfit. It stays as it is: what is given out is a copy.
    pub(crate) fn outfit(&mut self, model: &mut DataModel, id: i64) -> Option<InstanceId> {
        self.get(model, OUTFITS, id)
    }

    /// The description of a user, or else of everyone.
    pub(crate) fn of_user(&mut self, model: &mut DataModel, user: i64) -> Option<InstanceId> {
        let own = self.get(model, USERS, user);
        own.or_else(|| self.get(model, EVERYONE, 0))
    }

    /// The description that what a player chose makes, as far as it is offered. `None` if
    /// it chose nothing.
    pub(crate) fn chosen(&self, model: &mut DataModel, text: &str) -> Option<InstanceId> {
        let offer = self.offer.as_ref()?;
        let choice = Choice::read(text, offer);
        if choice == Choice::default() {
            return None;
        }
        look::read(model, &choice.look(offer, self.list.get(EVERYONE))).ok()
    }

    fn get(&mut self, model: &mut DataModel, part: &'static str, id: i64) -> Option<InstanceId> {
        if let Some(made) = self.made.get(&(part, id)) {
            return Some(*made);
        }
        let mut told = self.list.get(part)?;
        if part != EVERYONE {
            told = told.get(id.to_string())?;
        }
        let made = look::read(model, told.as_object()?).ok()?;
        self.made.insert((part, id), made);
        Some(made)
    }
}
