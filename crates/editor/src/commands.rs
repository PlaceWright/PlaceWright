//! Changing a place, and taking changes back. Every change is made through an [`Edit`],
//! which writes down what was there before, and a [`History`] keeps what was done in steps:
//! one press of undo takes back one step, however much was changed in it.
//!
//! This is the one way in for whoever changes a place: the panels, the tools of the view,
//! and plugins. It is come to by [`State::edit`](crate::State::edit).

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::{DataModel, Error, InstanceId, Value};

/// How many steps can be taken back.
const MOST_STEPS: usize = 1000;

/// What a place has one of, whether or not anyone made it, and is no service.
const ONE_OF_EACH: &[&str] = &["Terrain", "StarterPlayerScripts", "StarterCharacterScripts"];

/// Where an instance is in the tree: its parent, and which of that one's children it is.
type Within = Option<(InstanceId, usize)>;

/// One thing that changed, with what it was and what it became.
#[derive(Clone, Debug)]
enum Change {
    /// A property by the name it is stored under, or `Name`. `None` is not set at all.
    Property {
        id: InstanceId,
        stored: Rc<str>,
        before: Option<Value>,
        after: Option<Value>,
    },
    Place {
        id: InstanceId,
        before: Within,
        after: Within,
    },
}

/// What was changed in one go.
#[derive(Debug)]
pub struct Step {
    /// What was done, as it is called in the menu.
    pub name: String,
    changes: Vec<Change>,
    /// What was selected before it, and after it once it is taken back.
    selected: [Vec<InstanceId>; 2],
    /// Which state of the place it led from and to.
    states: [u64; 2],
}

/// What was done to a place, to be taken back and done again.
#[derive(Debug, Default)]
pub struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    /// A step still being made, as while something is dragged.
    open: Option<Open>,
    /// The state the place is in, by a number of its own: taken back to a state, it has that
    /// number again.
    state: u64,
    states: u64,
    /// Another for every change, whichever way.
    revision: u64,
    /// What the place was when it was opened, where it was changed since.
    first: First,
}

#[derive(Debug)]
struct Open {
    name: String,
    changes: Changes,
    selected: Vec<InstanceId>,
    state: u64,
}

/// Changes one on top of another. A property that is changed again and again, as where a
/// part is while it is dragged, is one change.
#[derive(Debug, Default)]
struct Changes {
    all: Vec<Change>,
    at: HashMap<(InstanceId, Rc<str>), usize>,
}

impl Changes {
    fn push(&mut self, change: Change) {
        if let Change::Property {
            id, stored, after, ..
        } = &change
        {
            let key = (*id, stored.clone());
            if let Some(at) = self.at.get(&key) {
                if let Change::Property { after: last, .. } = &mut self.all[*at] {
                    last.clone_from(after);
                }
                return;
            }
            self.at.insert(key, self.all.len());
        }
        self.all.push(change);
    }

    /// Those that came to something.
    fn finish(self) -> Vec<Change> {
        let real = |change: &Change| match change {
            Change::Property { before, after, .. } => before != after,
            Change::Place { before, after, .. } => before != after,
        };
        self.all.into_iter().filter(real).collect()
    }
}

/// What a place was at first, of all that was ever changed in it.
#[derive(Debug, Default)]
pub struct First {
    properties: HashMap<(InstanceId, Rc<str>), Option<Value>>,
    parents: HashMap<InstanceId, Option<InstanceId>>,
    children: HashMap<InstanceId, Vec<InstanceId>>,
    /// Another whenever anything may have another name.
    names: u64,
}

impl First {
    fn note_property(&mut self, id: InstanceId, stored: &Rc<str>, before: &Option<Value>) {
        self.names += u64::from(&**stored == "Name");
        let key = (id, stored.clone());
        self.properties.entry(key).or_insert_with(|| before.clone());
    }

    fn note_place(&mut self, model: &DataModel, id: InstanceId, to: Option<InstanceId>) {
        let from = model.parent(id).ok().flatten();
        self.parents.entry(id).or_insert(from);
        for parent in from.into_iter().chain(to) {
            let children = || model.children(parent).unwrap_or_default();
            self.children.entry(parent).or_insert_with(children);
        }
    }

    /// Every property that is not what it was at first, by the name it is stored under, and
    /// what it was.
    pub fn properties<'a>(
        &'a self,
        model: &'a DataModel,
    ) -> impl Iterator<Item = (InstanceId, &'a Rc<str>, &'a Option<Value>)> + 'a {
        let all = self.properties.iter();
        let all = all.map(|((id, stored), before)| (*id, stored, before));
        all.filter(|(id, stored, before)| now(model, *id, stored) != **before)
    }

    /// What a property was at first, if it was ever changed: `Some(None)` is not set at all.
    pub fn property(&self, id: InstanceId, stored: &Rc<str>) -> Option<Option<&Value>> {
        let before = self.properties.get(&(id, stored.clone()))?;
        Some(before.as_ref())
    }

    /// Every instance that has another parent than at first, and the one it had.
    pub fn parents<'a>(
        &'a self,
        model: &'a DataModel,
    ) -> impl Iterator<Item = (InstanceId, Option<InstanceId>)> + 'a {
        let all = self.parents.iter().map(|(id, parent)| (*id, *parent));
        all.filter(|(id, parent)| model.parent(*id).ok().flatten() != *parent)
    }

    /// The children an instance had at first, if it was ever given one or lost one.
    pub fn children(&self, id: InstanceId) -> Option<&[InstanceId]> {
        self.children.get(&id).map(Vec::as_slice)
    }

    /// Every instance that was ever given a child or lost one.
    pub fn parents_touched(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.children.keys().copied()
    }
}

/// What is stored of an instance now.
pub(crate) fn now(model: &DataModel, id: InstanceId, stored: &str) -> Option<Value> {
    match stored {
        "Name" => model.name(id).ok().map(Value::String),
        _ => model.set_value(id, stored).ok().flatten().cloned(),
    }
}

/// Where an instance is now.
fn within(model: &DataModel, id: InstanceId) -> Within {
    let parent = model.parent(id).ok().flatten()?;
    let at = model.place_among(id).ok().flatten()?;
    Some((parent, at))
}

/// Makes a change, or takes it back.
fn apply(model: &mut DataModel, change: &Change, back: bool) -> Result<(), Error> {
    match change {
        Change::Property {
            id,
            stored,
            before,
            after,
        } => {
            let value = if back { before } else { after };
            match (&**stored, value) {
                ("Name", Some(name)) => model.set(*id, "Name", name.clone()),
                _ => model.put_back(*id, stored, value.clone()),
            }
        }
        Change::Place { id, before, after } => {
            let to = if back { before } else { after };
            model.set_parent(*id, to.map(|(parent, _)| parent))?;
            match to {
                Some((_, at)) => model.put_among(*id, *at),
                None => Ok(()),
            }
        }
    }
}

impl History {
    /// What would be taken back next.
    pub fn undo_name(&self) -> Option<&str> {
        self.done.last().map(|step| step.name.as_str())
    }

    /// What would be done again next.
    pub fn redo_name(&self) -> Option<&str> {
        self.undone.last().map(|step| step.name.as_str())
    }

    /// The number of the state the place is in: the same number, the same place.
    pub fn state(&self) -> u64 {
        self.state
    }

    /// Another whenever anything was changed or taken back.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Another whenever anything may have another name.
    pub fn names(&self) -> u64 {
        self.first.names
    }

    /// What the place was when it was opened.
    pub fn first(&self) -> &First {
        &self.first
    }

    /// How many steps could be taken back.
    pub fn len(&self) -> usize {
        self.done.len()
    }

    pub fn is_empty(&self) -> bool {
        self.done.is_empty()
    }

    /// Whether a step is being made that is not finished.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Starts a step that several edits are to be one of. One that was open is finished.
    pub(crate) fn begin(&mut self, name: &str, selected: &[InstanceId]) {
        self.finish();
        self.open = Some(Open {
            name: name.to_owned(),
            changes: Changes::default(),
            selected: selected.to_vec(),
            state: self.state,
        });
    }

    /// Ends the step that is open. Returns whether anything was done in it.
    pub(crate) fn finish(&mut self) -> bool {
        let Some(open) = self.open.take() else {
            return false;
        };
        let changes = open.changes.finish();
        if changes.is_empty() {
            self.state = open.state;
            return false;
        }
        self.states += 1;
        self.state = self.states;
        self.undone.clear();
        if self.done.len() == MOST_STEPS {
            self.done.remove(0);
        }
        self.done.push(Step {
            name: open.name,
            changes,
            selected: [open.selected, Vec::new()],
            states: [open.state, self.state],
        });
        true
    }

    /// Takes back all that was done in the step that is open.
    pub(crate) fn cancel(&mut self, model: &mut DataModel) -> Option<Vec<InstanceId>> {
        let open = self.open.take()?;
        take_back(model, &open.changes.all);
        self.first.names += 1;
        self.state = open.state;
        self.revision += 1;
        Some(open.selected)
    }

    /// Makes changes in the step that is open. If that fails, none of them is made.
    pub(crate) fn edit<R>(
        &mut self,
        model: &mut DataModel,
        does: impl FnOnce(&mut Edit<'_>) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut edit = Edit {
            model,
            changes: Changes::default(),
            first: &mut self.first,
        };
        let done = does(&mut edit);
        let changes = edit.changes;
        self.revision += 1;
        if done.is_err() {
            take_back(model, &changes.all);
        } else if let Some(open) = &mut self.open {
            // Until it is finished the place is in no state it was ever in.
            self.states += 1;
            self.state = self.states;
            for change in changes.all {
                open.changes.push(change);
            }
        }
        done
    }

    /// Takes back all that was done in the step that is open, which goes on.
    pub(crate) fn start_over(&mut self, model: &mut DataModel) {
        if let Some(open) = &mut self.open {
            take_back(model, &std::mem::take(&mut open.changes).all);
            self.first.names += 1;
            self.revision += 1;
        }
    }

    /// Takes back the last step, and gives what was selected before it.
    pub(crate) fn undo(
        &mut self,
        model: &mut DataModel,
        selected: &[InstanceId],
    ) -> Option<(String, Vec<InstanceId>)> {
        self.finish();
        let mut step = self.done.pop()?;
        take_back(model, &step.changes);
        self.first.names += 1;
        step.selected[1] = selected.to_vec();
        self.state = step.states[0];
        self.revision += 1;
        let told = (step.name.clone(), step.selected[0].clone());
        self.undone.push(step);
        Some(told)
    }

    /// Does again what was last taken back, and gives what was selected after it.
    pub(crate) fn redo(&mut self, model: &mut DataModel) -> Option<(String, Vec<InstanceId>)> {
        self.finish();
        let step = self.undone.pop()?;
        for change in &step.changes {
            // Each was made once from this very state, and can be again.
            let _ = apply(model, change, false);
        }
        self.first.names += 1;
        self.state = step.states[1];
        self.revision += 1;
        let told = (step.name.clone(), step.selected[1].clone());
        self.done.push(step);
        Some(told)
    }
}

fn take_back(model: &mut DataModel, changes: &[Change]) {
    for change in changes.iter().rev() {
        // What was there before can be there again.
        let _ = apply(model, change, true);
    }
}

/// The way to change a place: what is done through it can be taken back.
///
/// An instance taken out of the place is kept, so that it is the same one when that is taken
/// back. One made here is in no place until it is given a parent.
pub struct Edit<'a> {
    model: &'a mut DataModel,
    changes: Changes,
    first: &'a mut First,
}

impl Edit<'_> {
    /// The place as it is now, with what was changed so far.
    pub fn model(&self) -> &DataModel {
        self.model
    }

    /// The properties that were changed so far, each by the name it is stored under.
    pub(crate) fn changed_properties(&self) -> impl Iterator<Item = (InstanceId, &str)> + '_ {
        self.changes.all.iter().filter_map(|change| match change {
            Change::Property { id, stored, .. } => Some((*id, &**stored)),
            Change::Place { .. } => None,
        })
    }

    /// Sets a property, by its name for scripts.
    pub fn set(&mut self, id: InstanceId, property: &str, value: Value) -> Result<(), String> {
        match property {
            "Parent" => match value {
                Value::Instance(Some(parent)) => return self.set_parent(id, parent),
                _ => return self.remove(id),
            },
            "Name" if self.is_service(id) => {
                let name = self.name(id);
                return Err(format!("{name} is a service, and keeps its name"));
            }
            _ => {}
        }
        self.writing(id, &self.stored(id, property), |model| {
            model.set(id, property, value)
        })
    }

    /// Puts a property back to what it is for a new instance of its class.
    pub fn reset(&mut self, id: InstanceId, property: &str) -> Result<(), String> {
        self.writing(id, &self.stored(id, property), |model| {
            model.reset(id, property)
        })
    }

    /// Gives an instance an attribute, or takes it away.
    pub fn set_attribute(
        &mut self,
        id: InstanceId,
        name: &str,
        value: Option<&Value>,
    ) -> Result<(), String> {
        if let Some(fault) = placewright_classdata::attribute_name_fault(name) {
            return Err(fault.to_owned());
        }
        let mut fits = true;
        self.writing(id, &["Attributes".into()], |model| {
            fits = placewright_classdata::set_attribute(model, id, name, value)?.is_ok();
            Ok(())
        })?;
        match fits {
            true => Ok(()),
            false => Err(format!("the attribute {name} cannot have such a value")),
        }
    }

    pub fn add_tag(&mut self, id: InstanceId, tag: &str) -> Result<(), String> {
        self.writing(id, &[placewright_core::tags::PROPERTY.into()], |model| {
            model.add_tag(id, tag)
        })
    }

    pub fn remove_tag(&mut self, id: InstanceId, tag: &str) -> Result<(), String> {
        self.writing(id, &[placewright_core::tags::PROPERTY.into()], |model| {
            model.remove_tag(id, tag)
        })
    }

    /// A new instance, in no place yet.
    pub fn create(&mut self, class: &str) -> Result<InstanceId, String> {
        self.model.create(class).map_err(words)
    }

    /// A copy of an instance with all that is in it, in no place yet. `None` for one whose
    /// `Archivable` is off, which has none.
    pub fn copy(&mut self, id: InstanceId) -> Result<Option<InstanceId>, String> {
        self.may_leave(id, "copied")?;
        self.model.clone_archivable(id).map_err(words)
    }

    /// A copy of an instance of another place, in no place yet.
    pub fn copy_from(&mut self, other: &DataModel, id: InstanceId) -> Result<InstanceId, String> {
        self.model.copy_from(other, id).map_err(words)
    }

    /// Has copies name one another, as what they were copied from did: whose property, which
    /// one, and what it is to name.
    pub(crate) fn join(
        &mut self,
        all: Vec<(InstanceId, Rc<str>, InstanceId)>,
    ) -> Result<(), String> {
        for (id, stored, to) in all {
            self.put_back(id, &stored, Some(to.into()))?;
        }
        Ok(())
    }

    /// Puts a property to what was stored of it, by the name it is stored under.
    pub(crate) fn put_back(
        &mut self,
        id: InstanceId,
        stored: &Rc<str>,
        value: Option<Value>,
    ) -> Result<(), String> {
        self.writing(id, std::slice::from_ref(stored), |model| {
            model.put_back(id, stored, value)
        })
    }

    /// Puts an instance in another, after all that is in it.
    pub fn set_parent(&mut self, id: InstanceId, parent: InstanceId) -> Result<(), String> {
        if parent == self.model.root() {
            return Err("only services are beside the services".to_owned());
        }
        self.may_leave(id, "moved")?;
        self.place(id, Some(parent))
    }

    /// Takes an instance out of the place, with all that is in it.
    pub fn remove(&mut self, id: InstanceId) -> Result<(), String> {
        self.may_leave(id, "deleted")?;
        self.place(id, None)
    }

    /// Makes an instance the one of that number among its parent's children, from 0.
    pub fn put_among(&mut self, id: InstanceId, at: usize) -> Result<(), String> {
        let before = within(self.model, id);
        self.first
            .note_place(self.model, id, before.map(|(parent, _)| parent));
        self.model.put_among(id, at).map_err(words)?;
        let after = within(self.model, id);
        self.changes.push(Change::Place { id, before, after });
        Ok(())
    }

    /// Moves an instance, with all that is in it, so that its pivot is there.
    pub fn pivot_to(
        &mut self,
        id: InstanceId,
        to: placewright_core::value::CFrame,
    ) -> Result<(), String> {
        let all = self.with_all_in(id);
        // The second is what a model's `WorldPivot` is stored as.
        let only = ["CFrame", "WorldPivotData"];
        self.watching(&all, Some(&only), |model| {
            placewright_core::model::pivot_to(model, id, to)
        })
    }

    /// Makes a model so many times as large as it was made, about its pivot.
    pub fn scale_to(&mut self, id: InstanceId, to: f32) -> Result<(), String> {
        let all = self.with_all_in(id);
        self.watching(&all, None, |model| {
            placewright_core::scale::scale_to(model, id, to)
        })
    }

    fn with_all_in(&self, id: InstanceId) -> Vec<InstanceId> {
        let below = self.model.descendants(id).unwrap_or_default();
        std::iter::once(id).chain(below).collect()
    }

    fn place(&mut self, id: InstanceId, parent: Option<InstanceId>) -> Result<(), String> {
        let before = within(self.model, id);
        self.first.note_place(self.model, id, parent);
        self.model.set_parent(id, parent).map_err(words)?;
        let after = within(self.model, id);
        self.changes.push(Change::Place { id, before, after });
        Ok(())
    }

    fn name(&self, id: InstanceId) -> String {
        let name = self.model.name(id);
        name.map_or_else(|_| "it".to_owned(), |name| name.to_string())
    }

    fn is_service(&self, id: InstanceId) -> bool {
        self.model.parent(id).ok().flatten() == Some(self.model.root())
    }

    /// Whether an instance may be taken from where it is: the services and what there is one
    /// of, such as the terrain, may not.
    fn may_leave(&self, id: InstanceId, done: &str) -> Result<(), String> {
        match may_leave(self.model, id) {
            true => Ok(()),
            false => Err(format!("{} cannot be {done}", self.name(id))),
        }
    }

    /// The names a property is stored under.
    fn stored(&self, id: InstanceId, property: &str) -> Vec<Rc<str>> {
        let Ok(class) = self.model.class_name(id) else {
            return Vec::new();
        };
        let classes = self.model.class_db();
        if let Some(spread) = classes.spread(&class, property) {
            return spread.over.clone();
        }
        let link = classes.link(&class, property);
        vec![link.map_or_else(|| property.into(), |link| link.stored.clone())]
    }

    /// Does something that changes these stored properties of an instance and nothing else.
    fn writing(
        &mut self,
        id: InstanceId,
        stored: &[Rc<str>],
        does: impl FnOnce(&mut DataModel) -> Result<(), Error>,
    ) -> Result<(), String> {
        let before: Vec<_> = stored
            .iter()
            .map(|name| now(self.model, id, name))
            .collect();
        does(self.model).map_err(words)?;
        for (stored, before) in stored.iter().zip(before) {
            self.changed(id, stored, before);
        }
        Ok(())
    }

    /// Does something that changes properties of these instances and nothing else. `only`
    /// are the ones it may change, where that is known: with many instances it is quicker.
    fn watching(
        &mut self,
        ids: &[InstanceId],
        only: Option<&[&str]>,
        does: impl FnOnce(&mut DataModel) -> Result<(), Error>,
    ) -> Result<(), String> {
        let held = |model: &DataModel, id: InstanceId| -> Vec<(Rc<str>, Option<Value>)> {
            match only {
                Some(names) => {
                    let named = names.iter().map(|name| ((*name).into(), *name));
                    named
                        .map(|(own, name)| (own, now(model, id, name)))
                        .collect()
                }
                None => {
                    let all = model.properties(id).into_iter().flatten();
                    all.map(|(name, value)| (name.into(), Some(value.clone())))
                        .collect()
                }
            }
        };
        let before: Vec<_> = ids.iter().map(|id| (*id, held(self.model, *id))).collect();
        let done = does(self.model);
        for (id, before) in before {
            let known: HashSet<Rc<str>> = before.iter().map(|(name, _)| name.clone()).collect();
            let new = self.model.properties(id).into_iter().flatten();
            let new = new.map(|(name, _)| name).filter(|name| {
                only.is_none_or(|only| only.contains(name)) && !known.contains(*name)
            });
            let new: Vec<(Rc<str>, Option<Value>)> = new.map(|name| (name.into(), None)).collect();
            for (stored, was) in before.into_iter().chain(new) {
                self.changed(id, &stored, was);
            }
        }
        done.map_err(words)
    }

    /// Writes down what a stored property was, if it is another now.
    fn changed(&mut self, id: InstanceId, stored: &Rc<str>, before: Option<Value>) {
        let after = now(self.model, id, stored);
        if before == after {
            return;
        }
        self.first.note_property(id, stored, &before);
        self.changes.push(Change::Property {
            id,
            stored: stored.clone(),
            before,
            after,
        });
    }
}

fn words(error: Error) -> String {
    error.to_string()
}

/// Whether an instance may be deleted, copied and moved in the tree: a service may not, nor
/// what a place has one of whether or not anyone made it, such as the terrain.
pub fn may_leave(model: &DataModel, id: InstanceId) -> bool {
    let Ok(class) = model.class_name(id) else {
        return false;
    };
    if id == model.root() || model.parent(id).ok().flatten() == Some(model.root()) {
        return false;
    }
    !ONE_OF_EACH.contains(&&*class)
}

/// Those of some instances that none of the others holds: what is moved or deleted takes
/// what is in it along.
pub fn outermost(model: &DataModel, ids: &[InstanceId]) -> Vec<InstanceId> {
    let all: HashSet<InstanceId> = ids.iter().copied().collect();
    let held = |id: InstanceId| {
        let mut at = model.parent(id).ok().flatten();
        while let Some(parent) = at {
            if all.contains(&parent) {
                return true;
            }
            at = model.parent(parent).ok().flatten();
        }
        false
    };
    ids.iter().copied().filter(|id| !held(*id)).collect()
}
