//! What an instance keeps its set properties in.

use std::rc::Rc;

use crate::value::Value;

/// How many more there is room for once there is none: a game has a hundred thousand
/// instances with a few properties each, so what is left over of each counts.
const MORE: usize = 2;

/// Values by name, in the order of the names, close together.
#[derive(Default)]
pub(super) struct Properties(Vec<(Rc<str>, Value)>);

impl Properties {
    fn find(&self, name: &str) -> Result<usize, usize> {
        self.0.binary_search_by(|(own, _)| (**own).cmp(name))
    }

    /// The value under a name. Most names differ in length, so that going over them all
    /// compares fewer letters than a search by their order does.
    pub(super) fn get(&self, name: &str) -> Option<&Value> {
        let mut all = self.0.iter();
        all.find_map(|(own, value)| (**own == *name).then_some(value))
    }

    /// The name and the value that are there, to change the value where it is.
    pub(super) fn get_mut(&mut self, name: &str) -> Option<(&Rc<str>, &mut Value)> {
        let at = self.find(name).ok()?;
        let (name, value) = &mut self.0[at];
        Some((name, value))
    }

    /// Puts a value under a name, and gives the one that was there.
    pub(super) fn insert(&mut self, name: Rc<str>, value: Value) -> Option<Value> {
        match self.find(&name) {
            Ok(at) => Some(std::mem::replace(&mut self.0[at].1, value)),
            Err(at) => {
                if self.0.len() == self.0.capacity() {
                    self.0.reserve_exact(MORE);
                }
                self.0.insert(at, (name, value));
                None
            }
        }
    }

    /// The name as it is kept, if there is a value under it.
    pub(super) fn name(&self, name: &str) -> Option<Rc<str>> {
        self.find(name).ok().map(|at| self.0[at].0.clone())
    }

    /// Takes a value out.
    pub(super) fn remove(&mut self, name: &str) {
        if let Ok(at) = self.find(name) {
            self.0.remove(at);
        }
    }

    /// Each name and value, in the order of the names.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&Rc<str>, &Value)> {
        self.0.iter().map(|(name, value)| (name, value))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn they_are_kept_as_a_sorted_map_keeps_them() {
        let (mut own, mut map) = (Properties::default(), BTreeMap::new());
        let mut n = 7_u32;
        for turn in 0..2000 {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let name: Rc<str> = format!("P{}", (n >> 16) % 40).into();
            let value = Value::Number(f64::from(turn));
            assert_eq!(
                own.insert(name.clone(), value.clone()),
                map.insert(name, value)
            );
            assert!(own.iter().eq(map.iter()));
            assert_eq!(own.get("P5"), map.get("P5"));
        }
    }
}
