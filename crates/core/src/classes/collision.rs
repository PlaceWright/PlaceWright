//! Collision groups: which parts collide with which, by the group each names.
//!
//! The groups of a place are kept where a place file keeps them, in the bytes of
//! `Workspace.CollisionGroupData`, so that they load with the place and reach a
//! client with every other property. The bytes, as Studio's own files hold them: a
//! version, 1; how many groups follow; and for each group its number, the length of
//! its mask, 4, the mask with the lowest byte first, the length of its name, and the
//! name. Bit `n` of a group's mask says it collides with the group numbered `n`.

use std::collections::BTreeMap;
use std::rc::Rc;

use crate::{DataModel, InstanceId, Value};

/// The group a part is in unless it says another.
pub const DEFAULT: &str = "Default";

/// The most groups a place may have, `Default` included.
pub const MOST: usize = 32;

/// The property of a world root that keeps its groups.
pub const PROPERTY: &str = "CollisionGroupData";

const VERSION: u8 = 1;
const MASK_BYTES: u8 = 4;

/// One group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub name: Rc<str>,
    /// Bit `n`: whether it collides with the group numbered `n`.
    pub mask: u32,
}

/// The groups of a place, by number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollisionGroups {
    groups: BTreeMap<u8, Group>,
}

impl Default for CollisionGroups {
    fn default() -> Self {
        let everything = Group {
            name: DEFAULT.into(),
            mask: u32::MAX,
        };
        CollisionGroups {
            groups: BTreeMap::from([(0, everything)]),
        }
    }
}

impl CollisionGroups {
    /// The groups a world root keeps; only `Default` if it keeps none, or none that
    /// can be read.
    pub fn of(model: &DataModel, world: InstanceId) -> CollisionGroups {
        model
            .read(world)
            .bytes(PROPERTY)
            .and_then(|bytes| CollisionGroups::decode(&bytes))
            .unwrap_or_default()
    }

    /// The groups of `Workspace`.
    pub fn of_workspace(model: &DataModel) -> CollisionGroups {
        model
            .service("Workspace")
            .map(|workspace| CollisionGroups::of(model, workspace))
            .unwrap_or_default()
    }

    /// Keeps the groups in a world root.
    pub fn keep(&self, model: &mut DataModel, world: InstanceId) -> Result<(), crate::Error> {
        model.set_unchecked(world, PROPERTY, Value::Bytes(self.encode().into()))
    }

    /// Reads the bytes. `None` for bytes that are not groups.
    pub fn decode(bytes: &[u8]) -> Option<CollisionGroups> {
        let (&[version, count], mut rest) = bytes.split_first_chunk::<2>()?;
        if version != VERSION {
            return None;
        }
        let mut read = CollisionGroups::default();
        for _ in 0..count {
            let (&[number, MASK_BYTES], after) = rest.split_first_chunk::<2>()? else {
                return None;
            };
            let (mask, after) = after.split_first_chunk::<4>()?;
            let (&length, after) = after.split_first()?;
            let (name, after) = after.split_at_checked(usize::from(length))?;
            rest = after;
            if usize::from(number) >= MOST {
                return None;
            }
            let group = Group {
                name: std::str::from_utf8(name).ok()?.into(),
                mask: u32::from_le_bytes(*mask),
            };
            read.groups.insert(number, group);
        }
        Some(read)
    }

    /// The bytes a place file keeps.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = vec![VERSION, self.groups.len() as u8];
        for (number, group) in &self.groups {
            bytes.extend([*number, MASK_BYTES]);
            bytes.extend(group.mask.to_le_bytes());
            let name = group.name.as_bytes();
            let length = name.len().min(usize::from(u8::MAX));
            bytes.push(length as u8);
            bytes.extend(&name[..length]);
        }
        bytes
    }

    /// Which groups each collides with: bit `m` of the mask at `n` says `n` and `m` do.
    /// A number no group has collides with everything, and so everything with it.
    pub fn masks(&self) -> [u32; MOST] {
        let there = self.groups.keys().fold(0u32, |all, n| all | 1 << n);
        std::array::from_fn(|n| {
            let group = self.groups.get(&(n as u8));
            group.map_or(u32::MAX, |group| group.mask | !there)
        })
    }

    /// Every group, by number.
    pub fn iter(&self) -> impl Iterator<Item = (u8, &Group)> {
        self.groups.iter().map(|(number, group)| (*number, group))
    }

    /// The number of a group, if there is one of that name.
    pub fn number(&self, name: &str) -> Option<u8> {
        self.iter()
            .find(|(_, group)| &*group.name == name)
            .map(|(number, _)| number)
    }

    /// The group of a number.
    pub fn group(&self, number: u8) -> Option<&Group> {
        self.groups.get(&number)
    }

    /// Adds a group that collides with every other, at the lowest number free, and
    /// gives the number. `None` if there are as many as there may be.
    pub fn register(&mut self, name: &str) -> Option<u8> {
        let number = (0..MOST as u8).find(|number| !self.groups.contains_key(number))?;
        for group in self.groups.values_mut() {
            group.mask |= 1 << number;
        }
        let group = Group {
            name: name.into(),
            mask: u32::MAX,
        };
        self.groups.insert(number, group);
        Some(number)
    }

    /// Takes a group away. False if there was none of that name, or it is `Default`.
    pub fn unregister(&mut self, name: &str) -> bool {
        match self.number(name) {
            None | Some(0) => false,
            Some(number) => self.groups.remove(&number).is_some(),
        }
    }

    /// Gives a group another name. False if there was none of that name.
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let group = self
            .number(from)
            .and_then(|number| self.groups.get_mut(&number));
        group.map(|group| group.name = to.into()).is_some()
    }

    /// Says whether two groups collide. False if either is no group.
    pub fn set_collidable(&mut self, one: &str, two: &str, collide: bool) -> bool {
        let (Some(one), Some(two)) = (self.number(one), self.number(two)) else {
            return false;
        };
        for (from, to) in [(one, two), (two, one)] {
            if let Some(group) = self.groups.get_mut(&from) {
                if collide {
                    group.mask |= 1 << to;
                } else {
                    group.mask &= !(1 << to);
                }
            }
        }
        true
    }

    /// Whether two groups collide: a name that is no group's collides with everything.
    pub fn collidable(&self, one: &str, two: &str) -> bool {
        match (self.number(one), self.number(two)) {
            (Some(one), Some(two)) => self.collide(one, two),
            _ => true,
        }
    }

    /// Whether the groups of two numbers collide. One that is no group collides with
    /// everything.
    pub fn collide(&self, one: u8, two: u8) -> bool {
        match (self.groups.get(&one), self.groups.get(&two)) {
            (Some(group), Some(_)) => group.mask & (1 << two) != 0,
            _ => true,
        }
    }

    /// Whether every group collides with every other, so that nothing need be asked.
    pub fn all_collide(&self) -> bool {
        self.groups
            .values()
            .all(|group| self.groups.keys().all(|n| group.mask & (1 << n) != 0))
    }
}

/// The name of the group a part is in, whether or not there is such a group.
pub fn group_of(model: &DataModel, part: InstanceId) -> Rc<str> {
    model
        .read(part)
        .text("CollisionGroup")
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| DEFAULT.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes Studio saved for a place with two groups of its own, each of which
    /// passes through the other.
    const SAVED: &[u8] = b"\x01\x03\
        \x00\x04\xff\xff\xff\xff\x07Default\
        \x01\x04\xfb\xff\xff\xff\x05PassA\
        \x02\x04\xfd\xff\xff\xff\x05PassB";

    #[test]
    fn a_saved_place_reads_and_writes_back_as_it_was() {
        let groups = CollisionGroups::decode(SAVED).unwrap();
        assert_eq!(groups.number("PassB"), Some(2));
        assert!(!groups.collidable("PassA", "PassB"));
        assert!(groups.collidable("PassA", "PassA"));
        assert!(groups.collidable("PassA", "Default"));
        assert!(groups.collidable("PassA", "NoSuchGroup"));
        assert!(!groups.all_collide());
        assert_eq!(groups.encode(), SAVED);
    }

    #[test]
    fn the_same_groups_made_by_hand_are_those_bytes() {
        let mut groups = CollisionGroups::default();
        assert_eq!(groups.register("PassA"), Some(1));
        assert_eq!(groups.register("PassB"), Some(2));
        assert!(groups.all_collide());
        assert!(groups.set_collidable("PassB", "PassA", false));
        assert_eq!(groups.encode(), SAVED);
        assert!(!groups.set_collidable("PassB", "Nobody", false));
    }

    #[test]
    fn a_number_taken_again_collides_with_everything() {
        let mut groups = CollisionGroups::decode(SAVED).unwrap();
        assert!(!groups.unregister(DEFAULT));
        assert!(groups.unregister("PassB"));
        assert_eq!(groups.register("New"), Some(2));
        assert!(groups.collidable("PassA", "New"));
        assert!(groups.rename("New", "Newer"));
        assert_eq!(groups.number("Newer"), Some(2));
    }

    #[test]
    fn there_are_no_more_than_the_most() {
        let mut groups = CollisionGroups::default();
        for n in 1..MOST {
            assert!(groups.register(&format!("g{n}")).is_some());
        }
        assert_eq!(groups.register("one more"), None);
    }

    #[test]
    fn damaged_bytes_are_no_groups() {
        for length in 0..SAVED.len() {
            assert_eq!(CollisionGroups::decode(&SAVED[..length]), None);
        }
        assert_eq!(CollisionGroups::decode(&[2, 0]), None);
    }
}
