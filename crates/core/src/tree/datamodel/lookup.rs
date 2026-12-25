//! Finding instances by where they are in the tree, by name and by class.

use super::{DataModel, Error, InstanceId};

impl DataModel {
    /// The instance's children, in the order they were added.
    pub fn children(&self, id: InstanceId) -> Result<Vec<InstanceId>, Error> {
        Ok(self.inst(id)?.children.clone())
    }

    /// Every instance under this one, parents before their children.
    pub fn descendants(&self, id: InstanceId) -> Result<Vec<InstanceId>, Error> {
        self.inst(id)?;
        let mut all = self.subtree(id, false);
        all.remove(0);
        Ok(all)
    }

    /// The first child with that name.
    pub fn find_first_child(
        &self,
        id: InstanceId,
        name: &str,
    ) -> Result<Option<InstanceId>, Error> {
        let instance = self.inst(id)?;
        Ok(instance
            .children
            .iter()
            .copied()
            .find(|&child| self.inst(child).is_ok_and(|c| &*c.name == name)))
    }

    /// The first child of exactly that class.
    pub fn find_first_child_of_class(
        &self,
        id: InstanceId,
        class: &str,
    ) -> Result<Option<InstanceId>, Error> {
        let instance = self.inst(id)?;
        Ok(instance
            .children
            .iter()
            .copied()
            .find(|&child| self.inst(child).is_ok_and(|c| &*c.class == class)))
    }

    /// The names from the topmost ancestor down to the instance, joined by dots. The
    /// root is left out, except when it is the instance asked about.
    pub fn full_name(&self, id: InstanceId) -> Result<String, Error> {
        self.inst(id)?;
        let mut names: Vec<&str> = self
            .chain_from(Some(id))
            .filter(|&a| a != self.root || a == id)
            .filter_map(|a| self.inst(a).ok().map(|i| &*i.name))
            .collect();
        names.reverse();
        Ok(names.join("."))
    }

    /// Whether the instance's class is `class` or inherits from it.
    pub fn is_a(&self, id: InstanceId, class: &str) -> Result<bool, Error> {
        Ok(self.classes.is_a(&self.inst(id)?.class, class))
    }

    /// Whether `ancestor` is the instance's parent, or its parent's parent, and so on.
    pub fn is_descendant_of(&self, id: InstanceId, ancestor: InstanceId) -> Result<bool, Error> {
        let parent = self.inst(id)?.parent;
        Ok(self.chain_from(parent).any(|a| a == ancestor))
    }

    /// `start` and then each of its ancestors, nearest first.
    pub(super) fn chain_from(
        &self,
        start: Option<InstanceId>,
    ) -> impl Iterator<Item = InstanceId> + '_ {
        let mut next = start;
        std::iter::from_fn(move || {
            let current = next?;
            next = self.inst(current).ok().and_then(|i| i.parent);
            Some(current)
        })
    }

    /// `id` and its descendants, parents before children. With `reverse_children`,
    /// each instance's children come last to first, so that reversing the whole list
    /// gives children before parents in insertion order.
    pub(super) fn subtree(&self, id: InstanceId, reverse_children: bool) -> Vec<InstanceId> {
        let mut out = Vec::new();
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            out.push(current);
            if let Ok(instance) = self.inst(current) {
                if reverse_children {
                    stack.extend(instance.children.iter());
                } else {
                    stack.extend(instance.children.iter().rev());
                }
            }
        }
        out
    }
}
