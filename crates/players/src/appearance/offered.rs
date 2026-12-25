//! How a game's pack says people look: its outfits, its users and everyone. The host
//! brings the list, which `placewright_native::details` writes.

use std::collections::BTreeMap;

use placewright_core::{DataModel, InstanceId};
use serde_json::{Map, Value as Json};

use super::look;

/// What the pack says, and the descriptions made of it so far.
#[derive(Debug, Default)]
pub(crate) struct Offered {
    /// Whether the host is still to bring it.
    pub(crate) coming: bool,
    list: Map<String, Json>,
    made: BTreeMap<(&'static str, i64), InstanceId>,
}

/// The parts of the list, each by id.
const OUTFITS: &str = "Outfits";
const USERS: &str = "Users";

/// The part that says how everyone looks of whom nothing else is known.
const EVERYONE: &str = "Everyone";

impl Offered {
    pub(crate) fn read(list: &[u8]) -> Offered {
        Offered {
            list: serde_json::from_slice(list).unwrap_or_default(),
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
