//! Finding the instances that nothing can reach any more, a few at a time: those that were
//! destroyed, and those that never were and have no parent.
//!
//! The tree counts how many properties name each instance. A destroyed one that no property
//! names and that its host does not use is garbage. So is one that only others such name,
//! round in a circle too: a [`Collector`] goes from an instance to all that it names, and
//! what is named from nowhere else, and used by nobody, goes with it.
//!
//! One that was not destroyed may come back, and is found from anything over or under it.
//! So what is looked at is the topmost instance of such a tree, and the tree goes as a whole
//! or stays as a whole. Only those the host [left to scripts](DataModel::leave_to_scripts)
//! are looked at: it may hold any other by its id.

use std::collections::VecDeque;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use super::{DataModel, InstanceId, TreeChange};
use crate::tree::classdb::ClassInfo;
use crate::value::Value;

/// The most instances looked at together. A circle of more is never let go.
const MOST_TOGETHER: usize = 1024;

/// The same for a tree that was not destroyed, which can only go as a whole.
const MOST_IN_TREE: usize = 8192;

/// How far a collector is with an instance.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Stage {
    /// It waits to be looked at.
    waits: bool,
    /// It was destroyed long enough ago, or left to scripts.
    due: bool,
    /// It was left to scripts and waits to be looked at for that.
    loose: bool,
}

impl Stage {
    /// It is destroyed only now, and its time starts again.
    pub(super) fn not_due(&mut self) {
        self.due = false;
    }
}

/// What happened to destroyed instances since the collector last looked.
#[derive(Debug, Default)]
pub(super) struct LetGo {
    pub(super) destroyed: Vec<InstanceId>,
    /// Those that are due and that the last property let go of.
    unnamed: Vec<InstanceId>,
    /// Those that were left to scripts.
    loose: Vec<InstanceId>,
}

/// Finds the destroyed instances of one tree that can be [released](DataModel::release).
/// There is one for a tree at most.
#[derive(Debug, Default)]
pub struct Collector {
    /// What is to be looked at and from when on, the soonest first.
    waiting: VecDeque<(f64, InstanceId)>,
    /// The same of those that were left to scripts, each with what of its tree was in use
    /// when it was last looked at.
    loose: VecDeque<(f64, InstanceId, Option<InstanceId>)>,
}

/// What became of the instances left to scripts that were looked at.
#[derive(Debug, Default)]
pub struct Loose {
    /// The groups that can go.
    pub groups: Vec<Vec<InstanceId>>,
    /// Those that stay for now, each with one of its tree that is in use, if that is why.
    pub kept: Vec<(InstanceId, Option<InstanceId>)>,
    /// Those that are not looked at again: they have a parent, or are gone.
    pub settled: Vec<InstanceId>,
}

/// What a look at one left to scripts came to, and how many were looked at for it.
enum Look {
    Free(Vec<InstanceId>, usize),
    Kept(Option<InstanceId>, usize),
    /// There are too many under it.
    TooLarge(usize),
}

/// An instance that is looked at with others.
struct Seen {
    id: InstanceId,
    /// How many times those looked at name it.
    named: u32,
    kept: bool,
    /// Whether it is of the tree that is looked at, which was not destroyed.
    own: bool,
}

/// Instances looked at together, in the order they were found.
#[derive(Default)]
struct Together {
    all: Vec<Seen>,
    at: FxHashMap<InstanceId, usize>,
}

impl Together {
    /// The place of an instance, which is added if it is new.
    fn place(&mut self, id: InstanceId) -> usize {
        *self.at.entry(id).or_insert_with(|| {
            self.all.push(Seen {
                id,
                named: 0,
                kept: false,
                own: false,
            });
            self.all.len() - 1
        })
    }
}

impl Collector {
    /// One for a tree, which from now on is told of what is destroyed there.
    pub fn new(model: &mut DataModel) -> Self {
        model.let_go.get_or_insert_default();
        Collector::default()
    }

    /// How many destroyed instances wait to be looked at.
    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    /// Whether none waits.
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Looks at about `most` instances of those that were destroyed `after` seconds before
    /// `now`, and finds the ones that can go: in groups that are let go as a whole. What
    /// cannot go yet is looked at again after as long.
    ///
    /// `is_used` says whether the host has a use for an instance that no property tells
    /// of. Whoever is given a group [frees](Self::free) it before anything else is done to
    /// the tree.
    pub fn find(
        &mut self,
        model: &mut DataModel,
        (now, after): (f64, f64),
        most: usize,
        is_used: impl Fn(&DataModel, InstanceId) -> bool,
    ) -> Vec<Vec<InstanceId>> {
        let Some(let_go) = &mut model.let_go else {
            return Vec::new();
        };
        let mut unnamed = std::mem::take(&mut let_go.unnamed);
        for id in std::mem::take(&mut let_go.destroyed) {
            self.wait(model, id, now + after);
        }
        let mut found = Vec::new();
        let mut looked = 0;
        while looked < most {
            let id = match unnamed.pop() {
                Some(id) => id,
                None => match self.waiting.front() {
                    Some((from, id)) if *from <= now => {
                        let id = *id;
                        self.waiting.pop_front();
                        if let Ok(instance) = model.inst_mut(id) {
                            instance.stage.waits = false;
                            instance.stage.due = true;
                        }
                        id
                    }
                    _ => break,
                },
            };
            looked += 1;
            if !model.contains(id) {
                continue;
            }
            let (group, count) = model.unreachable_from(id, &is_used);
            looked += count;
            if group.is_empty() {
                self.wait(model, id, now + after);
            } else {
                found.push(group);
            }
        }
        // The rest have their turn next.
        if let Some(let_go) = &mut model.let_go {
            let_go.unnamed.append(&mut unnamed);
        }
        found
    }

    /// How many of those left to scripts wait to be looked at.
    pub fn loose_len(&self) -> usize {
        self.loose.len()
    }

    /// As [`find`](Self::find), of the instances that were
    /// [left to scripts](DataModel::leave_to_scripts) and have no parent.
    pub fn find_loose(
        &mut self,
        model: &mut DataModel,
        (now, after): (f64, f64),
        most: usize,
        is_used: impl Fn(&DataModel, InstanceId) -> bool,
    ) -> Loose {
        let mut found = Loose::default();
        let Some(let_go) = &mut model.let_go else {
            return found;
        };
        let new = let_go.loose.drain(..);
        self.loose.extend(new.map(|id| (now + after, id, None)));
        let mut looked = 0;
        while looked < most && self.loose.front().is_some_and(|(from, ..)| *from <= now) {
            let Some((_, id, last)) = self.loose.pop_front() else {
                break;
            };
            looked += 1;
            // One that was destroyed since waits among those, and what is under another
            // goes or stays with that.
            let is_loose = model
                .inst(id)
                .is_ok_and(|i| !i.destroyed && i.parent.is_none());
            if let Ok(instance) = model.inst_mut(id) {
                instance.stage.loose = is_loose;
                if !instance.destroyed {
                    instance.stage.due = is_loose;
                }
            }
            if !is_loose {
                found.settled.push(id);
                continue;
            }
            // What was in use most often still is.
            let still =
                last.filter(|last| model.top_of(*last) == Some(id) && is_used(model, *last));
            let look = match still {
                Some(still) => Look::Kept(Some(still), 0),
                None => model.look_at_tree(id, &is_used),
            };
            match look {
                Look::Free(group, count) => {
                    looked += count;
                    found.groups.push(group);
                }
                Look::Kept(by, count) => {
                    looked += count;
                    self.loose.push_back((now + after, id, by));
                    found.kept.push((id, by));
                }
                Look::TooLarge(count) => {
                    looked += count;
                    if let Ok(instance) = model.inst_mut(id) {
                        instance.stage.loose = false;
                        instance.stage.due = false;
                    }
                    found.settled.push(id);
                }
            }
        }
        found
    }

    fn wait(&mut self, model: &mut DataModel, id: InstanceId, from: f64) {
        if let Ok(instance) = model.inst_mut(id) {
            if !std::mem::replace(&mut instance.stage.waits, true) {
                self.waiting.push_back((from, id));
            }
        }
    }

    /// Frees a group, and gives those of it that were still there.
    pub fn free(model: &mut DataModel, mut group: Vec<InstanceId>) -> Vec<InstanceId> {
        model.end(&group);
        group.retain(|id| model.release(*id).is_ok());
        group
    }
}

impl DataModel {
    /// Counts one more property that names an instance.
    pub(super) fn now_named(&mut self, target: InstanceId) {
        if let Ok(instance) = self.inst_mut(target) {
            instance.named = instance.named.saturating_add(1);
        }
    }

    /// A property no longer has a value: if that named an instance, it is one fewer.
    pub(super) fn no_longer_named(&mut self, value: &Value) {
        let Value::Instance(Some(target)) = value else {
            return;
        };
        let Ok(instance) = self.inst_mut(*target) else {
            return;
        };
        instance.named = instance.named.saturating_sub(1);
        if instance.named == 0 && instance.destroyed && instance.stage.due {
            if let Some(let_go) = &mut self.let_go {
                let_go.unnamed.push(*target);
            }
        }
    }

    /// Leaves an instance that has no parent to scripts: once they, and all else, can come
    /// to it no more, a [`Collector`] frees it with all that is under it, though it was never
    /// destroyed. The host says so of what it made for a script, or took out of the tree for
    /// one, and holds by no id of its own that has to go on naming it. It may be called
    /// for one that has a parent, or is left already: then it does nothing.
    pub fn leave_to_scripts(&mut self, id: InstanceId) {
        let Some(let_go) = &mut self.let_go else {
            return;
        };
        let Some(instance) = self
            .slots
            .get_mut(id.index as usize)
            .filter(|slot| slot.generation == id.generation)
            .and_then(|slot| slot.instance.as_mut())
        else {
            return;
        };
        let is_service = |info: &Rc<ClassInfo>| info.tags().service;
        if instance.parent.is_none()
            && !instance.destroyed
            && !instance.stage.loose
            && id != self.root
            && !instance.info.as_ref().is_some_and(is_service)
        {
            instance.stage.loose = true;
            let_go.loose.push(id);
        }
    }

    /// Has an instance, and all that is over and under it, stay until it is destroyed,
    /// though it is [left to scripts](Self::leave_to_scripts): the host knows it by its id.
    pub fn hold(&mut self, id: InstanceId) {
        if let Ok(instance) = self.inst_mut(id) {
            instance.is_hosts = true;
        }
    }

    /// The topmost instance over one, or itself.
    fn top_of(&self, id: InstanceId) -> Option<InstanceId> {
        let mut top = id;
        while let Some(parent) = self.inst(top).ok()?.parent {
            top = parent;
        }
        Some(top)
    }

    /// Whether an instance is due to be let go, or is under one that is.
    fn is_due(&self, id: InstanceId) -> bool {
        let top = self.top_of(id).and_then(|top| self.inst(top).ok());
        top.is_some_and(|top| top.stage.due)
    }

    /// Whether the host [holds](Self::hold) an instance that was not destroyed. A client's
    /// holds all that its server told it of.
    pub fn is_held_by_host(&self, id: InstanceId) -> bool {
        self.inst(id)
            .is_ok_and(|instance| instance.is_hosts && !instance.destroyed)
    }

    /// Takes a group that nothing can reach out of what is under what, and has it be
    /// destroyed where it was not. No script can listen to any of it, so that only the host
    /// is told.
    fn end(&mut self, group: &[InstanceId]) {
        let mut ended = Vec::new();
        let mut moved = false;
        for &id in group {
            let Ok(instance) = self.inst_mut(id) else {
                continue;
            };
            if std::mem::replace(&mut instance.destroyed, true) {
                instance.children.clear();
                continue;
            }
            instance.parent_locked = true;
            instance.children = Vec::new();
            let from = instance.parent.take();
            moved |= from.is_some();
            self.note(|| TreeChange::Parent { id, from });
            self.fire_named(id, super::DESTROYED, &[]);
            ended.push(id);
        }
        self.moves += u64::from(moved);
        let cutoff = self.next_seq;
        for id in ended {
            let connections = self
                .inst_mut(id)
                .map(|i| std::mem::take(&mut i.connections));
            for connection in connections.unwrap_or_default() {
                connection.cutoff.set(cutoff);
                self.connections.remove(&connection.id);
            }
        }
    }

    /// Looks at the tree under an instance that has no parent and was not destroyed, and at
    /// what it names.
    fn look_at_tree(
        &self,
        start: InstanceId,
        is_used: &impl Fn(&DataModel, InstanceId) -> bool,
    ) -> Look {
        let is_used = |id| self.is_held_by_host(id) || is_used(self, id);
        let mut together = Together::default();
        together.place(start);
        together.all[0].own = true;
        let (mut next, mut own) = (0, 1);
        while let Some((id, is_own)) = together.all.get(next).map(|seen| (seen.id, seen.own)) {
            if own > MOST_IN_TREE {
                return Look::TooLarge(next);
            }
            if together.all.len() - own > MOST_TOGETHER {
                return Look::Kept(None, next);
            }
            if is_used(id) {
                // It keeps the whole of its own tree.
                if is_own {
                    return Look::Kept(Some(id), next);
                }
                together.all[next].kept = true;
            } else {
                self.spread_from(&mut together, id);
                if is_own {
                    for child in self.children_of(id) {
                        let at = together.place(child);
                        own += usize::from(!std::mem::replace(&mut together.all[at].own, true));
                    }
                }
            }
            next += 1;
        }
        self.keep_what_is_reached(&mut together);
        if together.all[0].kept {
            return Look::Kept(None, next);
        }
        let free = together.all.iter().filter(|seen| !seen.kept);
        Look::Free(free.map(|seen| seen.id).collect(), next)
    }

    /// Adds what an instance names, and what is next to it, to those looked at.
    fn spread_from(&self, together: &mut Together, id: InstanceId) {
        let Ok(instance) = self.inst(id) else {
            return;
        };
        for (_, value) in instance.properties.iter() {
            if let Value::Instance(Some(target)) = value {
                if self.is_due(*target) {
                    let at = together.place(*target);
                    together.all[at].named += 1;
                }
            }
        }
        // One is found through its parent, and its parent through it.
        for other in instance.children.iter().copied().chain(instance.parent) {
            together.place(other);
        }
    }

    /// Marks what is in use, or named from elsewhere, and all that can be reached from it.
    fn keep_what_is_reached(&self, together: &mut Together) {
        let mut keeping = Vec::new();
        for (at, seen) in together.all.iter_mut().enumerate() {
            let named = self.inst(seen.id).map_or(0, |instance| instance.named);
            seen.kept |= named > seen.named;
            if seen.kept {
                keeping.push(at);
            }
        }
        while let Some(at) = keeping.pop() {
            let Ok(instance) = self.inst(together.all[at].id) else {
                continue;
            };
            let named = instance
                .properties
                .iter()
                .filter_map(|(_, value)| match value {
                    Value::Instance(target) => *target,
                    _ => None,
                });
            let near = instance.children.iter().copied().chain(instance.parent);
            for other in named.chain(near) {
                if let Some(other) = together.at.get(&other).copied() {
                    if !std::mem::replace(&mut together.all[other].kept, true) {
                        keeping.push(other);
                    }
                }
            }
        }
    }

    /// The instances that can be reached from one and from nowhere else, with it first, and
    /// how many were looked at. None if it is itself in use.
    fn unreachable_from(
        &self,
        start: InstanceId,
        is_used: &impl Fn(&DataModel, InstanceId) -> bool,
    ) -> (Vec<InstanceId>, usize) {
        if is_used(self, start) {
            return (Vec::new(), 0);
        }
        let mut together = Together::default();
        together.place(start);
        let mut next = 0;
        while let Some(id) = together.all.get(next).map(|seen| seen.id) {
            if together.all.len() > MOST_TOGETHER {
                // One that nothing names can go by itself, and others after it.
                let alone = self.inst(start).is_ok_and(|instance| {
                    instance.named == 0 && instance.parent.is_none() && instance.children.is_empty()
                });
                let group = if alone { vec![start] } else { Vec::new() };
                return (group, next);
            }
            if next > 0 && (self.is_held_by_host(id) || is_used(self, id)) {
                together.all[next].kept = true;
            } else {
                self.spread_from(&mut together, id);
            }
            next += 1;
        }
        self.keep_what_is_reached(&mut together);
        if together.all[0].kept {
            return (Vec::new(), next);
        }
        let free = together.all.iter().filter(|seen| !seen.kept);
        (free.map(|seen| seen.id).collect(), next)
    }
}
