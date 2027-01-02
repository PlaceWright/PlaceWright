//! Copying an instance with everything under it.

use std::collections::HashMap;

use crate::tree::datamodel::{DataModel, Error, InstanceId};
use crate::value::Value;

impl DataModel {
    /// Copies an instance and everything under it. The copy has no parent. A reference
    /// from inside the subtree to an instance inside it points at that instance's copy;
    /// any other reference is kept as it is. `Archivable` is not asked: this is the
    /// engine's own copy, of a starter container's contents or a character.
    pub fn clone_tree(&mut self, source: InstanceId) -> Result<InstanceId, Error> {
        let mut originals = vec![source];
        originals.extend(self.descendants(source)?);
        self.copy_all(source, &originals)
    }

    /// As [`clone_tree`](Self::clone_tree), but the way `Instance:Clone` does it: an
    /// instance whose `Archivable` is false is left out, with everything under it.
    /// `None` if that is the instance itself.
    pub fn clone_archivable(&mut self, source: InstanceId) -> Result<Option<InstanceId>, Error> {
        let mut originals = Vec::new();
        let mut stack = vec![source];
        while let Some(id) = stack.pop() {
            if matches!(self.get(id, "Archivable"), Ok(Value::Bool(false))) {
                continue;
            }
            originals.push(id);
            stack.extend(self.children(id)?.into_iter().rev());
        }
        if originals.is_empty() {
            return Ok(None);
        }
        self.copy_all(source, &originals).map(Some)
    }

    /// Copies an instance of another tree, and everything under it, into this one. The
    /// copy has no parent. A reference to an instance outside the subtree is none.
    pub fn copy_from(
        &mut self,
        other: &DataModel,
        source: InstanceId,
    ) -> Result<InstanceId, Error> {
        let mut originals = vec![source];
        originals.extend(other.descendants(source)?);
        let mut copies: HashMap<InstanceId, InstanceId> = HashMap::new();
        for &original in &originals {
            let copy = self.create_unchecked(&other.class_name(original)?)?;
            self.set(copy, "Name", Value::String(other.name(original)?))?;
            copies.insert(original, copy);
        }
        for (original, &copy) in &copies {
            for (name, value) in other.properties(*original)? {
                let value = match value {
                    Value::Instance(to) => {
                        Value::Instance(to.and_then(|to| copies.get(&to).copied()))
                    }
                    other => other.clone(),
                };
                self.set_unchecked(copy, name, value)?;
            }
        }
        for original in originals.iter().skip(1) {
            let parent = other.parent(*original)?;
            let parent = parent.and_then(|parent| copies.get(&parent).copied());
            self.set_parent(copies[original], parent)?;
        }
        Ok(copies[&source])
    }

    /// Copies an instance alone, with none of those under it. The copy has no parent.
    pub fn copy_alone(&mut self, source: InstanceId) -> Result<InstanceId, Error> {
        self.copy_all(source, &[source])
    }

    /// Copies the instances listed, `source` first and parents before their children.
    fn copy_all(
        &mut self,
        source: InstanceId,
        originals: &[InstanceId],
    ) -> Result<InstanceId, Error> {
        let mut copies: HashMap<InstanceId, InstanceId> = HashMap::new();
        for &original in originals {
            let class = self.class_name(original)?;
            let copy = self.create_unchecked(&class)?;
            let name = self.name(original)?;
            self.set(copy, "Name", Value::String(name))?;
            copies.insert(original, copy);
        }
        let copy_of = |id: InstanceId| copies.get(&id).copied().ok_or(Error::StaleInstance);
        for &original in originals {
            let copy = copy_of(original)?;
            let class = self.class_name(original)?;
            let properties: Vec<(String, Value)> = self
                .properties(original)?
                .map(|(name, value)| (name.to_owned(), value.clone()))
                .collect();
            for (name, value) in properties {
                // Of a sound or a video, what is of its own playing alone.
                if crate::sound::is_of_one_playing(&name)
                    || crate::video::is_of_one_playing(&class, &name)
                {
                    continue;
                }
                let value = match value {
                    Value::Instance(Some(target)) => {
                        Value::Instance(Some(copy_of(target).unwrap_or(target)))
                    }
                    other => other,
                };
                self.set_unchecked(copy, &name, value)?;
            }
        }
        for &original in originals.iter().skip(1) {
            let parent = self.parent(original)?.and_then(|id| copy_of(id).ok());
            self.set_parent(copy_of(original)?, parent)?;
        }
        copy_of(source)
    }
}
