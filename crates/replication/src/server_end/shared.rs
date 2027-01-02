//! A script that every client has from its own build, and what becomes of it in a character
//! once the server's scripts change it.
//!
//! Each side puts its own copy into a character, so nothing is told of one that is as it
//! came. Once the server's copy differs from that, the client whose character it is in is
//! told which of its own instances are the server's, by [`Change::Own`], then what differs;
//! from then on the script is told like any instance.
//!
//! [`Change::Own`]: crate::Change::Own

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, TreeChange, Value};

use crate::server_end::server::Skip;
use crate::server_end::view::ClientView;

/// An instance and all under it, as every client has it before the game changes it.
#[derive(Debug)]
pub(super) struct Original {
    pub(super) class: Rc<str>,
    pub(super) name: Rc<str>,
    properties: Vec<(String, Value)>,
    pub(super) children: Vec<Rc<Original>>,
}

impl Original {
    fn of(model: &DataModel, id: InstanceId) -> Option<Original> {
        let children = model.children(id).ok()?.into_iter();
        Some(Original {
            class: model.class_name(id).ok()?,
            name: model.name(id).ok()?,
            properties: model
                .properties(id)
                .ok()?
                .map(|(name, value)| (name.to_owned(), value.clone()))
                .collect(),
            children: children
                .filter_map(|child| Original::of(model, child).map(Rc::new))
                .collect(),
        })
    }

    /// Whether an instance is called and made as this one.
    pub(super) fn is_named(&self, model: &DataModel, id: InstanceId) -> bool {
        model.name(id).is_ok_and(|name| name == self.name)
            && model.class_name(id).is_ok_and(|class| class == self.class)
    }

    /// Whether the original has that value of a property too.
    pub(super) fn holds(&self, property: &str, value: &Value) -> bool {
        let mut all = self.properties.iter();
        all.any(|(name, held)| name == property && held == value)
    }

    /// Whether an instance and all under it is as this one.
    fn is(&self, model: &DataModel, id: InstanceId) -> bool {
        let (Ok(properties), Ok(children)) = (model.properties(id), model.children(id)) else {
            return false;
        };
        let mut count = 0;
        let mut same = properties.inspect(|_| count += 1);
        self.is_named(model, id)
            && same.all(|(name, value)| self.holds(name, value))
            && count == self.properties.len()
            && children.len() == self.children.len()
            && (self.children.iter().zip(children)).all(|(own, child)| own.is(model, child))
    }
}

/// What is known of the copy in one character.
#[derive(Debug)]
struct Copy {
    script: InstanceId,
    state: State,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Nobody is told of it.
    AsItCame,
    /// It is told like any instance.
    Changed,
    /// The server's scripts took it out of the character.
    Gone,
}

/// The script, and its copies.
#[derive(Debug, Default)]
pub(super) struct Shared {
    original: Option<Rc<Original>>,
    /// By what each copy was put in.
    copies: HashMap<InstanceId, Copy>,
    /// What each copy that is as it came is made of, and which it is part of.
    parts: HashMap<InstanceId, InstanceId>,
}

impl Shared {
    /// Takes an instance, as it is now, for what every client has.
    pub(super) fn share(&mut self, model: &DataModel, id: InstanceId) {
        self.original = Original::of(model, id).map(Rc::new);
    }

    /// Takes in what changed in the tree, and has each client look again at what it is to
    /// be told of.
    pub(super) fn gather(
        &mut self,
        model: &DataModel,
        skip: Option<Skip>,
        journal: &[TreeChange],
        views: &mut [&mut ClientView],
    ) {
        let (Some(original), Some(skip)) = (self.original.clone(), skip) else {
            return;
        };
        // The characters whose copy is to be looked at.
        let mut doubtful = BTreeSet::new();
        for change in journal {
            match change {
                TreeChange::Property { id, .. } => doubtful.extend(self.parts.get(id)),
                TreeChange::Parent { id, from } => {
                    let now = model.parent(*id).ok().flatten();
                    for id in [Some(*id), *from, now].into_iter().flatten() {
                        doubtful.extend(self.parts.get(&id));
                    }
                    let Some(holder) = now.or(*from) else {
                        continue;
                    };
                    if let Some(copy) = self.copies.get(&holder) {
                        if copy.script == *id {
                            doubtful.insert(holder);
                        }
                    } else if original.is_named(model, *id) && skip(model, *id) {
                        let (script, state) = (*id, State::AsItCame);
                        self.copies.insert(holder, Copy { script, state });
                        let all = model.descendants(script).unwrap_or_default();
                        let parts = all.into_iter().chain([script]);
                        self.parts.extend(parts.map(|part| (part, holder)));
                        doubtful.insert(holder);
                    }
                }
            }
        }
        for holder in doubtful {
            let Some(copy) = self.copies.get_mut(&holder) else {
                continue;
            };
            let script = copy.script;
            if model.is_destroyed(holder) != Ok(false) {
                self.copies.remove(&holder);
            } else if model.parent(script) != Ok(Some(holder)) {
                copy.state = State::Gone;
                for view in &mut *views {
                    if !view.knows(script) {
                        view.taken.push(holder);
                    }
                }
            } else if copy.state != State::Changed && !original.is(model, script) {
                copy.state = State::Changed;
                for view in &mut *views {
                    view.note_moved(script);
                }
            } else {
                continue;
            }
            self.parts.retain(|_, of| *of != holder);
        }
    }

    fn state(&self, view: &ClientView, model: &DataModel, holder: InstanceId) -> Option<State> {
        let copy = self.copies.get(&holder)?;
        (view.character(model) == Some(holder)).then_some(copy.state)
    }

    /// What an instance was as it came, if it is a copy this client is told of: one that
    /// was changed, in its own player's character.
    pub(super) fn told(
        &self,
        model: &DataModel,
        view: &ClientView,
        id: InstanceId,
    ) -> Option<&Rc<Original>> {
        let holder = model.parent(id).ok()??;
        let is_it = self.copies.get(&holder)?.script == id;
        let told = is_it && self.state(view, model, holder) == Some(State::Changed);
        self.original.as_ref().filter(|_| told)
    }

    /// The original of what was taken out of this client's own character, if it was.
    pub(super) fn taken(
        &self,
        model: &DataModel,
        view: &ClientView,
        holder: InstanceId,
    ) -> Option<&Rc<Original>> {
        let gone = self.state(view, model, holder) == Some(State::Gone);
        self.original.as_ref().filter(|_| gone)
    }
}
