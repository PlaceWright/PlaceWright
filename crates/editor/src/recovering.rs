//! Putting changes back into a place that was opened again, which its files could not take:
//! the place is made what it was, by changes that can be taken back and are not saved yet.
//!
//! Instances of the two have nothing in common but what they are, so each is found again by
//! that: one that is the same in all first, then by name and class, and then one of another
//! name or place.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};

use crate::commands::Edit;

/// Attributes that are the files' own, and not the place's.
const OF_FILES: &str = "Rojo_";

/// Another for each time a place is made.
const NEVER_THE_SAME: [&str; 2] = ["UniqueId", "HistoryId"];

const ATTRIBUTES: &str = "Attributes";

/// Makes a place what `wanted`, a whole place in a file's form, is. Gives what could not be.
pub(crate) fn make_as(edit: &mut Edit<'_>, wanted: &[u8]) -> Result<Vec<String>, String> {
    let read = |bytes: &[u8]| {
        let read = placewright_place::load_with_report(bytes, edit.model().class_db());
        read.map(|(model, _)| model).map_err(|why| why.to_string())
    };
    let wanted = read(wanted)?;
    // What a file does not hold is then missing in both, and is left alone.
    let now = read(&placewright_project::whole_place(edit.model())?)?;
    let mut found = Found::default();
    found.find_here(&now, edit.model());
    let pairs = Pairs::of(&now, &wanted);
    let mut joining = Joining {
        edit,
        now: &now,
        wanted: &wanted,
        found,
        troubles: Vec::new(),
    };
    joining.place(&pairs);
    joining.set_all(&pairs);
    Ok(joining.troubles)
}

fn class(model: &DataModel, id: InstanceId) -> Rc<str> {
    model.class_name(id).unwrap_or_else(|_| "".into())
}

fn name(model: &DataModel, id: InstanceId) -> Rc<str> {
    model.name(id).unwrap_or_else(|_| "".into())
}

fn children(model: &DataModel, id: InstanceId) -> Vec<InstanceId> {
    model.children(id).unwrap_or_default()
}

/// What is set of a property, unless that is what it is by default.
fn value<'m>(model: &'m DataModel, id: InstanceId, stored: &str) -> Option<&'m Value> {
    let value = model.set_value(id, stored).ok().flatten()?;
    let default = model.class_db().default(&class(model, id), stored);
    (default != Some(value) && !matches!(value, Value::Nil | Value::Instance(None)))
        .then_some(value)
}

/// What an instance and all in it are, without its name.
fn likeness(model: &DataModel, id: InstanceId, of: &mut HashMap<InstanceId, Rc<str>>) -> Rc<str> {
    if let Some(known) = of.get(&id) {
        return known.clone();
    }
    let mut words = class(model, id).to_string();
    for (stored, _) in model.properties(id).into_iter().flatten() {
        match value(model, id, stored) {
            Some(Value::Instance(_)) | None => {}
            Some(_) if stored == ATTRIBUTES || NEVER_THE_SAME.contains(&stored) => {}
            Some(value) => words += &format!("\0{stored}={value:?}"),
        }
    }
    let mut inside: Vec<String> = children(model, id)
        .into_iter()
        .map(|child| format!("{}\0{}", name(model, child), likeness(model, child, of)))
        .collect();
    inside.sort_unstable();
    words += &format!("\0{inside:?}");
    // Long words of a few would else be held again by each that they are in.
    let words: Rc<str> = match words.len() {
        0..=128 => words.into(),
        _ => hash(&words).into(),
    };
    of.insert(id, words.clone());
    words
}

fn hash(words: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let half = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (salt, words).hash(&mut hasher);
        hasher.finish()
    };
    format!("{:x}{:x}", half(0), half(1))
}

/// Which instance of what is there is which of what is wanted.
#[derive(Default)]
struct Pairs {
    same: Vec<(InstanceId, InstanceId)>,
    /// Those of them that are somewhere else.
    moved: Vec<(InstanceId, InstanceId)>,
    /// What is there and not wanted, and what is wanted and not there, with all in them.
    extra: Vec<InstanceId>,
    missing: Vec<InstanceId>,
}

impl Pairs {
    fn of(now: &DataModel, wanted: &DataModel) -> Pairs {
        let mut pairs = Pairs::default();
        let (mut of_now, mut of_wanted) = (HashMap::new(), HashMap::new());
        let mut left = Vec::new();
        let services = children(now, now.root());
        for service in children(wanted, wanted.root()) {
            let is_it = |other: &&InstanceId| class(now, **other) == class(wanted, service);
            left.extend(services.iter().find(is_it).map(|other| (*other, service)));
        }
        loop {
            while let Some((one, other)) = left.pop() {
                pairs.same.push((one, other));
                let (mut ours, mut theirs) = (children(now, one), children(wanted, other));
                let named = |model: &DataModel, id| (name(model, id), class(model, id));
                take_pairs(&mut ours, &mut theirs, &mut left, |one, other| {
                    named(now, one) == named(wanted, other)
                        && likeness(now, one, &mut of_now)
                            == likeness(wanted, other, &mut of_wanted)
                });
                take_pairs(&mut ours, &mut theirs, &mut left, |one, other| {
                    named(now, one) == named(wanted, other)
                });
                pairs.extra.append(&mut ours);
                pairs.missing.append(&mut theirs);
            }
            // Of what is left, one of the same content has another name or is elsewhere, and
            // one of the same name is elsewhere with something else changed.
            let (extra, missing) = (&mut pairs.extra, &mut pairs.missing);
            take_pairs(extra, missing, &mut left, |one, other| {
                class(now, one) == class(wanted, other)
                    && likeness(now, one, &mut of_now) == likeness(wanted, other, &mut of_wanted)
            });
            take_pairs(extra, missing, &mut left, |one, other| {
                class(now, one) == class(wanted, other) && name(now, one) == name(wanted, other)
            });
            pairs.moved.extend(&left);
            if left.is_empty() {
                return pairs;
            }
        }
    }
}

/// Takes those of two lists that go together out of them.
fn take_pairs(
    ours: &mut Vec<InstanceId>,
    theirs: &mut Vec<InstanceId>,
    pairs: &mut Vec<(InstanceId, InstanceId)>,
    mut fits: impl FnMut(InstanceId, InstanceId) -> bool,
) {
    theirs.retain(|other| {
        let at = ours.iter().position(|one| fits(*one, *other));
        pairs.extend(at.map(|at| (ours.remove(at), *other)));
        at.is_none()
    });
}

/// The instances of the place that is open, by what is read of it and by what is wanted.
#[derive(Default)]
struct Found {
    now: HashMap<InstanceId, InstanceId>,
    wanted: HashMap<InstanceId, InstanceId>,
}

impl Found {
    /// Finds which instance each of `now` was read of. Both are in one order.
    fn find_here(&mut self, now: &DataModel, here: &DataModel) {
        let mut left = vec![(now.root(), here.root())];
        while let Some((of, one)) = left.pop() {
            self.now.insert(of, one);
            let mut ones = children(here, one);
            let is_root = one == here.root();
            for child in children(now, of) {
                let is_it = |other: &InstanceId| {
                    class(now, child) == class(here, *other)
                        && (is_root || name(now, child) == name(here, *other))
                };
                let at = ones.iter().position(is_it);
                left.extend(at.map(|at| (child, ones.remove(at))));
            }
        }
    }
}

struct Joining<'j, 'e> {
    edit: &'j mut Edit<'e>,
    now: &'j DataModel,
    wanted: &'j DataModel,
    found: Found,
    troubles: Vec<String>,
}

impl Joining<'_, '_> {
    fn note<T>(&mut self, done: Result<T, String>) -> Option<T> {
        done.map_err(|why| self.troubles.push(why)).ok()
    }

    /// Puts every instance where it is wanted.
    fn place(&mut self, pairs: &Pairs) {
        for (one, other) in &pairs.same {
            if let Some(here) = self.found.now.get(one) {
                self.found.wanted.insert(*other, *here);
            }
        }
        for (one, other) in &pairs.moved {
            let (Some(here), Some(parent)) = (self.here(*one), self.parent_of(*other)) else {
                continue;
            };
            if self.edit.model().parent(here).ok().flatten() != Some(parent) {
                let done = self.edit.set_parent(here, parent);
                self.note(done);
            }
            if name(self.now, *one) != name(self.wanted, *other) {
                let name = Value::String(name(self.wanted, *other));
                let done = self.edit.set(here, "Name", name);
                self.note(done);
            }
        }
        for missing in &pairs.missing {
            let Some(parent) = self.parent_of(*missing) else {
                continue;
            };
            let made = self.edit.copy_from(self.wanted, *missing);
            let Some(made) = self.note(made) else {
                continue;
            };
            let mut left = vec![(*missing, made)];
            while let Some((of, copy)) = left.pop() {
                self.found.wanted.insert(of, copy);
                let inside = children(self.edit.model(), copy);
                left.extend(children(self.wanted, of).into_iter().zip(inside));
            }
            let done = self.edit.set_parent(made, parent);
            self.note(done);
        }
        for extra in &pairs.extra {
            if let Some(here) = self.here(*extra) {
                let done = self.edit.remove(here);
                self.note(done);
            }
        }
    }

    fn here(&self, of: InstanceId) -> Option<InstanceId> {
        self.found.now.get(&of).copied()
    }

    fn parent_of(&self, wanted: InstanceId) -> Option<InstanceId> {
        let parent = self.wanted.parent(wanted).ok().flatten()?;
        self.found.wanted.get(&parent).copied()
    }

    /// Gives every instance the properties that are wanted.
    fn set_all(&mut self, pairs: &Pairs) {
        for (one, other) in &pairs.same {
            let Some(here) = self.here(*one) else {
                continue;
            };
            let names = |model: &DataModel, id| -> Vec<Rc<str>> {
                let all = model.properties(id).into_iter().flatten();
                all.map(|(name, _)| name.into()).collect()
            };
            let mut all = names(self.now, *one);
            all.append(&mut names(self.wanted, *other));
            all.sort_unstable();
            all.dedup();
            all.retain(|stored| !NEVER_THE_SAME.contains(&&**stored));
            for stored in all {
                self.set(here, *one, *other, &stored);
            }
        }
        // What is in a copy names what is in it, and nothing else yet.
        for missing in &pairs.missing {
            let inside = self.wanted.descendants(*missing).unwrap_or_default();
            for of in std::iter::once(*missing).chain(inside) {
                let held = self.wanted.properties(of).into_iter().flatten();
                let named: Vec<(Rc<str>, InstanceId)> = held
                    .filter_map(|(stored, value)| match value {
                        Value::Instance(Some(to)) => Some((stored.into(), *to)),
                        _ => None,
                    })
                    .collect();
                for (stored, to) in named {
                    let found = &self.found.wanted;
                    if let (Some(here), Some(to)) = (found.get(&of), found.get(&to)) {
                        let done = self.edit.put_back(*here, &stored, Some((*to).into()));
                        self.note(done);
                    }
                }
            }
        }
    }

    fn set(&mut self, here: InstanceId, one: InstanceId, other: InstanceId, stored: &Rc<str>) {
        if &**stored == ATTRIBUTES {
            return self.set_attributes(here, one, other);
        }
        let named = |value: Option<&Value>, found: &HashMap<InstanceId, InstanceId>| match value {
            Some(Value::Instance(Some(to))) => found.get(to).map(|to| Value::from(*to)),
            value => value.cloned(),
        };
        let is = named(value(self.now, one, stored), &self.found.now);
        let wanted = named(value(self.wanted, other, stored), &self.found.wanted);
        if is != wanted {
            let done = self.edit.put_back(here, stored, wanted);
            self.note(done);
        }
    }

    fn set_attributes(&mut self, here: InstanceId, one: InstanceId, other: InstanceId) {
        let all = |model: &DataModel, id| -> HashMap<String, Value> {
            let all = placewright_classdata::attributes(model, id).into_iter();
            let all = all.map(|(name, value)| (name.to_string(), value));
            all.filter(|(name, _)| !name.starts_with(OF_FILES))
                .collect()
        };
        let (is, wanted) = (all(self.now, one), all(self.wanted, other));
        for name in is.keys().filter(|name| !wanted.contains_key(*name)) {
            let done = self.edit.set_attribute(here, name, None);
            self.note(done);
        }
        for (name, value) in &wanted {
            if is.get(name) != Some(value) {
                let done = self.edit.set_attribute(here, name, Some(value));
                self.note(done);
            }
        }
    }
}
