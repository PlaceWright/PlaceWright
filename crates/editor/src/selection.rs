//! What is selected: one list that the explorer, the view and the properties all go by.

use placewright_core::{DataModel, InstanceId};

#[derive(Debug, Default)]
pub struct Selection {
    /// In the order they were selected.
    ids: Vec<InstanceId>,
    revision: u64,
}

/// What a click makes of what was selected before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// This alone.
    Only,
    /// This as well, or no longer.
    Toggle,
}

impl Selection {
    pub fn ids(&self) -> &[InstanceId] {
        &self.ids
    }

    /// The one selected last.
    pub fn last(&self) -> Option<InstanceId> {
        self.ids.last().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn contains(&self, id: InstanceId) -> bool {
        self.ids.contains(&id)
    }

    /// Another whenever something else is selected.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn set(&mut self, ids: impl IntoIterator<Item = InstanceId>) {
        let ids: Vec<_> = ids.into_iter().collect();
        if self.ids != ids {
            self.ids = ids;
            self.revision += 1;
        }
    }

    pub fn clear(&mut self) {
        self.set([]);
    }

    pub fn pick(&mut self, id: InstanceId, pick: Pick) {
        match pick {
            Pick::Only => self.set([id]),
            Pick::Toggle => {
                let mut ids = self.ids.clone();
                match ids.iter().position(|other| *other == id) {
                    Some(at) => drop(ids.remove(at)),
                    None => ids.push(id),
                }
                self.set(ids);
            }
        }
    }
}

/// Every part an instance is or holds.
pub fn parts_of(model: &DataModel, id: InstanceId) -> Vec<InstanceId> {
    let is_part = |id: &InstanceId| model.is_a(*id, "BasePart").unwrap_or(false);
    let below = model.descendants(id).unwrap_or_default();
    std::iter::once(id).chain(below).filter(is_part).collect()
}
