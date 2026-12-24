//! The meshes and images a running game makes, across the wire: those are in no pack. A
//! client is sent one, whole and once, before the first change or the first use of a
//! remote that names it, and told when the server drops it.
//!
//! It goes this way only. No message of a client's carries such a file, so a client
//! cannot have the server or another client hold what it made.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::made::{split, Made, SCHEME};
use placewright_core::remote::{Argument, Carried, RemoteLeaf, RemoteMessage};
use placewright_core::{DataModel, Value};

use crate::messages::message::{Change, ToClient};
use crate::messages::wire::WireValue;

/// What a client holds of the files made on the server.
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
        messages.extend(named.filter_map(|name| self.first(&made, name)));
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

    /// The messages to send before a use of a remote.
    pub(crate) fn before_remote(
        &mut self,
        model: &DataModel,
        message: &RemoteMessage,
    ) -> Vec<ToClient> {
        let mut named = Vec::new();
        for arg in arguments(message) {
            names_in(arg, &mut named);
        }
        if named.is_empty() {
            return Vec::new();
        }
        let made = Made::of(model);
        let named = named.into_iter();
        named.filter_map(|name| self.first(&made, name)).collect()
    }

    /// The file of this name, if the client does not have it as it is.
    fn first(&mut self, made: &Made, name: &str) -> Option<ToClient> {
        // One edited by hand stays where it was made, as Roblox has it.
        let (serial, bytes) = (made.serial(name)?, made.shared(name)?);
        let told = self.told.insert(name.into(), serial);
        (told != Some(serial)).then(|| ToClient::Made {
            name: name.to_owned(),
            bytes: bytes.to_vec(),
        })
    }
}

fn arguments(message: &RemoteMessage) -> &[Argument] {
    match message {
        RemoteMessage::Event { args, .. } | RemoteMessage::Invoke { args, .. } => args,
        RemoteMessage::Return { result, .. } => result.as_deref().unwrap_or_default(),
    }
}

/// The files an argument names, those in its tables included.
fn names_in<'a>(arg: &'a Argument, named: &mut Vec<&'a str>) {
    match arg {
        Carried::Leaf(RemoteLeaf::Value(Value::Content(Some(name))))
            if name.starts_with(SCHEME) =>
        {
            named.push(split(name).0);
        }
        Carried::Nil | Carried::Leaf(_) => {}
        Carried::Array(list) => list.iter().for_each(|arg| names_in(arg, named)),
        Carried::Map(map) => map.iter().for_each(|(_, arg)| names_in(arg, named)),
    }
}
