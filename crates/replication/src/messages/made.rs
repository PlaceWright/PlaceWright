//! The meshes a running game makes, across the wire: solid modelling's, which are in no
//! pack. A client is sent one, whole and once, before the first change that names it,
//! and told to forget it when the server drops it.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::made::{split, Made, SCHEME};
use placewright_core::{DataModel, Value};

use crate::messages::message::{Change, ToClient};
use crate::messages::wire::WireValue;

/// What a client holds of the meshes made on the server.
#[derive(Debug, Default)]
pub(crate) struct ViewMade {
    /// The name of each and which putting of it was sent.
    told: BTreeMap<Rc<str>, u64>,
    drops: u64,
}

impl ViewMade {
    /// The messages to send before `changes`.
    pub(crate) fn before(&mut self, model: &DataModel, changes: &[Change]) -> Vec<ToClient> {
        let mut messages = Vec::new();
        let named = changes.iter().filter_map(|change| match change {
            Change::Set {
                value: WireValue::Plain(Value::Content(Some(name))),
                ..
            } if name.starts_with(SCHEME) => Some(split(name).0),
            _ => None,
        });
        let mut named = named.peekable();
        if named.peek().is_none() && self.told.is_empty() {
            return messages;
        }
        let made = Made::of(model);
        for name in named {
            // One edited by hand stays where it was made, as Roblox has it.
            let (Some(serial), Some(bytes)) = (made.serial(name), made.shared(name)) else {
                continue;
            };
            if self.told.insert(name.into(), serial) != Some(serial) {
                messages.push(ToClient::Made {
                    name: name.to_owned(),
                    bytes: bytes.to_vec(),
                });
            }
        }
        if self.drops != made.drops() {
            self.drops = made.drops();
            self.told.retain(|name, _| {
                let stays = made.serial(name).is_some();
                if !stays {
                    messages.push(ToClient::Made {
                        name: name.to_string(),
                        bytes: Vec::new(),
                    });
                }
                stays
            });
        }
        messages
    }
}
