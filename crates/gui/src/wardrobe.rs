//! Which style sheets there are, and dressing what they are linked to: what each rule
//! says is worked out when a sheet, an object or what it is in changes.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};

use crate::sheets::{linked, query_holds, Dress, Place, Seen, Sheet};
use crate::tree::{Tree, What};

/// The classes styles are made of.
const CLASSES: [&str; 5] = [
    "StyleSheet",
    "StyleRule",
    "StyleDerive",
    "StyleLink",
    "StyleQuery",
];

/// The sheets in use, and what is to be dressed again.
#[derive(Default)]
pub(crate) struct Wardrobe {
    sheets: BTreeMap<InstanceId, Rc<Sheet>>,
    /// Everything styles are made of, as of when the sheets were read.
    sources: BTreeSet<InstanceId>,
    /// Whether everything is to be dressed again.
    all: bool,
    /// Else what is, with what is in it.
    todo: BTreeSet<InstanceId>,
    place: Option<Place>,
    /// Whether anything may go by sizes, and the sizes it went by.
    by_size: bool,
    sizes: BTreeMap<usize, [f32; 2]>,
}

fn is_source(model: &DataModel, id: InstanceId) -> bool {
    CLASSES
        .iter()
        .any(|class| model.is_a(id, class) == Ok(true))
}

impl Wardrobe {
    pub fn property_changed(&mut self, model: &DataModel, id: InstanceId, property: &str) {
        // What this module itself writes, and what changes as things move.
        if self.all || matches!(property, "IsActive" | "SelectorError" | "CFrame") {
            return;
        }
        if self.sources.contains(&id) || is_source(model, id) {
            self.all = true;
        } else if matches!(property, "Name" | "Tags") {
            self.todo.insert(id);
        }
    }

    pub fn moved(&mut self, model: &DataModel, id: InstanceId) {
        if self.all {
            return;
        }
        let gone = |id: &InstanceId| !model.contains(*id);
        if self.sources.contains(&id) || is_source(model, id) || self.sources.iter().any(gone) {
            self.all = true;
        } else {
            self.todo.insert(id);
        }
    }
}

impl Tree {
    /// Dresses what a changed style, or a change to it or round it, may dress otherwise.
    pub fn dress(&mut self, model: &mut DataModel, place: Place) {
        let mut wardrobe = std::mem::take(&mut self.wardrobe);
        let mut todo = std::mem::take(&mut wardrobe.todo);
        // The rest of the moods is for whoever tells scripts of them.
        todo.extend(&self.moods);
        let had = !wardrobe.sources.is_empty();
        if wardrobe.all || wardrobe.place != Some(place) {
            wardrobe.place = Some(place);
            wardrobe.all = false;
            wardrobe.sheets.clear();
            let all = CLASSES.iter().flat_map(|class| model.instances_of(class));
            wardrobe.sources = all.collect();
            wardrobe.by_size = model.instances_of("StyleQuery").next().is_some();
            todo = self
                .layers
                .iter()
                .map(|layer| self.get(*layer).id)
                .collect();
        }
        if had || !wardrobe.sources.is_empty() {
            for id in todo {
                let Some(index) = self.find(id) else {
                    continue;
                };
                let mut above: Vec<Seen> = Vec::new();
                let mut outer = Vec::new();
                let mut at = self.get(index).parent;
                while let Some(up) = at {
                    outer.push(up);
                    at = self.get(up).parent;
                }
                let layer = self.get(self.get(index).layer).id;
                let mut sheet = None;
                let mut at = model.parent(layer).ok().flatten();
                while let (None, Some(up)) = (sheet, at) {
                    sheet = linked(model, up);
                    at = model.parent(up).ok().flatten();
                }
                for up in outer.into_iter().rev() {
                    sheet = linked(model, self.get(up).id).or(sheet);
                    above.push(self.seen(up));
                }
                self.dress_all_in(model, &mut wardrobe, index, sheet, &mut above, place);
            }
        }
        self.wardrobe = wardrobe;
    }

    fn seen(&self, index: usize) -> Seen {
        let node = self.get(index);
        let able = self.object(index).is_none_or(|object| object.interactable);
        Seen {
            id: node.id,
            state: if able { node.state as u32 } else { 3 },
            size: node.place.size,
        }
    }

    fn dress_all_in(
        &mut self,
        model: &mut DataModel,
        wardrobe: &mut Wardrobe,
        index: usize,
        sheet: Option<InstanceId>,
        above: &mut Vec<Seen>,
        place: Place,
    ) {
        let node = self.get(index);
        let id = node.id;
        if matches!(node.what, What::World) {
            return;
        }
        if model.is_a(id, "StyleQuery") == Ok(true) {
            let size = above.last().map_or([0.0; 2], |host| host.size);
            let holds = Value::Bool(query_holds(model, id, size, &place));
            if model.get(id, "IsActive").as_ref() != Ok(&holds) {
                let _ = model.set_unchecked(id, "IsActive", holds);
            }
            return;
        }
        let sheet = linked(model, id).or(sheet);
        above.push(self.seen(index));
        if wardrobe.by_size {
            wardrobe.sizes.insert(index, self.get(index).place.size);
        }
        let dress = match sheet {
            Some(sheet) => {
                let read = wardrobe.sheets.entry(sheet).or_insert_with(|| {
                    let read = Sheet::read(model, sheet);
                    Rc::new(read)
                });
                wardrobe.by_size |= read.asks();
                read.dress(model, above, &place)
            }
            None => Dress::default(),
        };
        let node = self.get_mut(index);
        let first = !std::mem::replace(&mut node.dressed, true);
        let node = self.get(index);
        if *self.eases.goal(id).unwrap_or(&node.dress) != dress {
            let mut eases = std::mem::take(&mut self.eases);
            let shown = if first {
                dress
            } else {
                eases.turn(model, id, &self.get(index).dress, dress)
            };
            self.eases = eases;
            self.wear(model, index, shown);
        }
        for child in self.get(index).children.clone() {
            self.dress_all_in(model, wardrobe, child, sheet, above, place);
        }
        above.pop();
    }

    pub(crate) fn wear(&mut self, model: &DataModel, index: usize, dress: Dress) {
        let before = std::mem::replace(&mut self.get_mut(index).dress, dress);
        let after = &self.get(index).dress;
        let names = before.own.values.keys().chain(after.own.values.keys());
        let changed: BTreeSet<Rc<str>> = names
            .filter(|name| before.own.values.get(*name) != after.own.values.get(*name))
            .cloned()
            .collect();
        let parts = before.made != after.made || changed.contains("Style");
        if before.made != after.made || !changed.is_empty() {
            let mut told = changed.clone();
            if before.made != after.made {
                told.insert("".into());
            }
            let id = self.get(index).id;
            self.restyled.push((id, told));
        }
        for property in &changed {
            self.changed(model, index, property);
        }
        if parts {
            let owner = match self.get(index).what {
                What::Component => self.owner(index),
                _ => Some(index),
            };
            if let Some(owner) = owner {
                self.reread_parts(model, owner);
                self.get_mut(owner).words = None;
                self.disturb(owner);
            }
        }
    }

    /// Whether what styles went by is another size now, and so is to be dressed again.
    pub fn sizes_matter(&mut self) -> bool {
        if !self.wardrobe.by_size {
            return false;
        }
        let sizes = std::mem::take(&mut self.wardrobe.sizes);
        for (index, size) in &sizes {
            if let Some(node) = self.held(*index).filter(|node| node.place.size != *size) {
                let id = node.id;
                self.wardrobe.todo.insert(id);
            }
        }
        self.wardrobe.sizes = sizes;
        !self.wardrobe.todo.is_empty()
    }
}
