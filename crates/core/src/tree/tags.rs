//! Tags: short texts an instance is marked with, by which others find it.
//!
//! The tree keeps an instance's tags as one property, `Tags`, the way a place file and
//! the wire carry them, and keeps an index of the tagged instances that are in the tree.
//! The index follows every change however it is made, by a script, a host, a copy or the
//! other side, and `CollectionService` tells of each: an instance is told of when it is in
//! the tree and has the tag, and again when either stops being so.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use crate::tree::datamodel::{DataModel, Error, InstanceId, Signal};
use crate::value::{OtherValue, Value};

/// The property an instance's tags are kept in.
pub const PROPERTY: &str = "Tags";

/// The service that tells of tags.
pub const SERVICE: &str = "CollectionService";

/// The tags of one instance, in the order they were added, each once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags(Rc<[Rc<str>]>);

impl Tags {
    /// The tags given, without those that are empty or repeated.
    pub fn new<T: AsRef<str>>(tags: impl IntoIterator<Item = T>) -> Tags {
        let mut kept: Vec<Rc<str>> = Vec::new();
        for tag in tags {
            let tag = tag.as_ref();
            if !tag.is_empty() && !kept.iter().any(|known| **known == *tag) {
                kept.push(tag.into());
            }
        }
        Tags(kept.into())
    }

    /// The tags in a property's value, if it holds any.
    pub fn of(value: &Value) -> Option<&Tags> {
        match value {
            Value::Other(other) => other.payload(),
            _ => None,
        }
    }

    /// Each tag.
    pub fn iter(&self) -> impl Iterator<Item = &Rc<str>> {
        self.0.iter()
    }

    /// Whether `tag` is one of them.
    pub fn has(&self, tag: &str) -> bool {
        self.0.iter().any(|known| **known == *tag)
    }
}

impl From<Tags> for Value {
    fn from(tags: Tags) -> Value {
        Value::Other(OtherValue::new(PROPERTY, tags))
    }
}

/// The signal of `CollectionService` for an instance that comes to have a tag in the tree.
/// A script cannot make a signal of this name in another way, because no event has a space
/// in its name.
pub fn added_signal(tag: &str) -> Signal {
    Signal::named(format!("Tagged {tag}"))
}

/// The signal for one that no longer does.
pub fn removed_signal(tag: &str) -> Signal {
    Signal::named(format!("Untagged {tag}"))
}

/// The tagged instances in the tree, by tag, in the order they were made.
#[derive(Default)]
pub(crate) struct TagIndex {
    by_tag: HashMap<Rc<str>, BTreeMap<u64, InstanceId>>,
    /// Whether any instance was ever tagged. Without tags a move costs nothing more.
    pub(crate) used: bool,
}

impl DataModel {
    /// The instance's tags.
    pub fn tags(&self, id: InstanceId) -> Result<Tags, Error> {
        let value = self.set_value(id, PROPERTY)?;
        Ok(value.and_then(Tags::of).cloned().unwrap_or_default())
    }

    /// Marks an instance with a tag. Nothing happens if it has it or the tag is empty.
    pub fn add_tag(&mut self, id: InstanceId, tag: &str) -> Result<(), Error> {
        let tags = self.tags(id)?;
        if tag.is_empty() || tags.has(tag) {
            return Ok(());
        }
        let more = tags.iter().map(|tag| &**tag).chain([tag]);
        self.set_unchecked(id, PROPERTY, Tags::new(more).into())
    }

    /// Takes a tag off an instance. Nothing happens if it does not have it.
    pub fn remove_tag(&mut self, id: InstanceId, tag: &str) -> Result<(), Error> {
        let tags = self.tags(id)?;
        if !tags.has(tag) {
            return Ok(());
        }
        let left = tags.iter().filter(|known| ***known != *tag);
        self.set_unchecked(id, PROPERTY, Tags::new(left).into())
    }

    /// The instances in the tree that have the tag, in the order they were made.
    pub fn tagged(&self, tag: &str) -> Vec<InstanceId> {
        let found = self.tag_index.by_tag.get(tag);
        found.map_or_else(Vec::new, |found| found.values().copied().collect())
    }

    /// Every tag an instance in the tree has, by name.
    pub fn all_tags(&self) -> Vec<Rc<str>> {
        let mut all: Vec<_> = self.tag_index.by_tag.keys().cloned().collect();
        all.sort();
        all
    }

    /// Follows a change of an instance's `Tags` from `before` to `after`.
    pub(crate) fn retag(&mut self, id: InstanceId, before: Option<&Value>, after: &Value) {
        let tags = |value: Option<&Value>| value.and_then(Tags::of).cloned().unwrap_or_default();
        let (before, after) = (tags(before), tags(Some(after)));
        self.tag_index.used = true;
        if self.is_descendant_of(id, self.root()) != Ok(true) {
            return;
        }
        for tag in before.iter().filter(|tag| !after.has(tag)) {
            self.untell(id, tag);
        }
        for tag in after.iter().filter(|tag| !before.has(tag)) {
            self.tell(id, tag);
        }
    }

    /// Follows instances that came into the tree, or went out of it.
    pub(crate) fn tagged_moved(&mut self, moved: &[InstanceId], arrived: bool) {
        for &id in moved {
            let Ok(tags) = self.tags(id) else { continue };
            for tag in tags.iter() {
                if arrived {
                    self.tell(id, tag);
                } else {
                    self.untell(id, tag);
                }
            }
        }
    }

    fn tell(&mut self, id: InstanceId, tag: &Rc<str>) {
        let Ok(serial) = self.serial(id) else { return };
        let holders = self.tag_index.by_tag.entry(tag.clone()).or_default();
        let is_first = holders.is_empty();
        holders.insert(serial, id);
        let Some(service) = self.service(SERVICE) else {
            return;
        };
        if is_first {
            self.fire_named(service, "TagAdded", &[Value::String(tag.clone())]);
        }
        let _ = self.fire(service, &added_signal(tag), &[Value::Instance(Some(id))]);
    }

    fn untell(&mut self, id: InstanceId, tag: &Rc<str>) {
        let Ok(serial) = self.serial(id) else { return };
        let Some(holders) = self.tag_index.by_tag.get_mut(tag) else {
            return;
        };
        holders.remove(&serial);
        let was_last = holders.is_empty();
        if was_last {
            self.tag_index.by_tag.remove(tag);
        }
        let Some(service) = self.service(SERVICE) else {
            return;
        };
        let _ = self.fire(service, &removed_signal(tag), &[Value::Instance(Some(id))]);
        if was_last {
            self.fire_named(service, "TagRemoved", &[Value::String(tag.clone())]);
        }
    }
}
