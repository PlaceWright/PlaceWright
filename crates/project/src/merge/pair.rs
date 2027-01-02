//! Which instances of two versions of a file are one.
//!
//! An id tells it where both have one. Then, from the top down, the children of two that
//! are one are matched by name and class, and several alike by what is stated of them. What
//! is left was moved or renamed, and is found by what it has in it, or it was added or
//! removed. A wrong match can make a question that need not be asked, and loses nothing.

use std::collections::{HashMap, VecDeque};

use super::version::{is_same, Key, Kind, Val, Version, ROOT};

/// Lists of more than this many pairs are matched in order and not each with each.
const MOST: usize = 250_000;

/// How much of two must be the same for them to be one that was moved or renamed.
const ALIKE: f64 = 0.5;

/// More children than this are only counted.
const COUNTED: usize = 200;

pub(super) struct Pairs<'v> {
    a: &'v Version,
    b: &'v Version,
    pub to: Vec<Option<usize>>,
    back: Vec<Option<usize>>,
    /// Pairs whose children are not matched yet.
    left: Vec<(usize, usize)>,
    /// How many of each version are the same in all, by their hash.
    whole: [HashMap<u64, usize>; 2],
    /// Two of one name that are not alike are one though each may be somewhere else.
    is_last: bool,
}

/// The items of `b` that those of `a` became.
pub(super) fn pair(a: &Version, b: &Version) -> Vec<Option<usize>> {
    let mut pairs = Pairs::new(a, b);
    pairs.join(ROOT, ROOT);
    pairs.tops();
    if a.kind == Kind::Project {
        // No two can have one name there, so a node is its place in the tree.
        pairs.drain();
        return pairs.to;
    }
    pairs.ids(|_| true, |_| true);
    pairs.drain();
    loop {
        let before = pairs.count();
        pairs.moved_whole();
        pairs.renamed(false);
        pairs.moved();
        pairs.renamed(true);
        if pairs.count() == before {
            if pairs.is_last {
                return pairs.to;
            }
            // What was left for something better has found none.
            pairs.is_last = true;
            let known = pairs.to.iter().enumerate();
            pairs.left = known.filter_map(|(a, b)| Some((a, (*b)?))).collect();
            pairs.drain();
        }
    }
}

impl<'v> Pairs<'v> {
    pub fn new(a: &'v Version, b: &'v Version) -> Pairs<'v> {
        let whole = [a, b].map(|version| {
            let mut counts: HashMap<u64, usize> = HashMap::new();
            for item in &version.items {
                *counts.entry(item.full).or_default() += 1;
            }
            counts
        });
        Pairs {
            a,
            b,
            whole,
            is_last: false,
            to: vec![None; a.items.len()],
            back: vec![None; b.items.len()],
            left: Vec::new(),
        }
    }

    /// Marks two as one whose children are seen to already.
    pub fn known(&mut self, a: Option<usize>, b: Option<usize>) {
        if let Some(a) = a {
            self.to[a] = Some(b.unwrap_or(usize::MAX));
        }
        if let Some(b) = b {
            self.back[b] = Some(a.unwrap_or(usize::MAX));
        }
    }

    fn join(&mut self, a: usize, b: usize) {
        self.to[a] = Some(b);
        self.back[b] = Some(a);
        self.left.push((a, b));
    }

    fn count(&self) -> usize {
        self.to.iter().flatten().count()
    }

    /// The one instance at the top of a file is the same one, whatever it is called.
    fn tops(&mut self) {
        if let ([a], [b]) = (
            self.a.items[ROOT].children.as_slice(),
            self.b.items[ROOT].children.as_slice(),
        ) {
            if self.to[*a].is_none() && self.back[*b].is_none() {
                self.join(*a, *b);
            }
        }
    }

    fn ids(&mut self, of_a: impl Fn(usize) -> bool, of_b: impl Fn(usize) -> bool) {
        for which in 0..2 {
            // An id that two have tells nothing.
            let mut owners: HashMap<&str, Option<usize>> = HashMap::new();
            for (at, item) in self.b.items.iter().enumerate() {
                if let Some(id) = &item.ids[which] {
                    let owner = owners.entry(id).or_insert(Some(at));
                    *owner = owner.filter(|owner| *owner == at);
                }
            }
            for (at, item) in self.a.items.iter().enumerate() {
                let id = item.ids[which].as_deref();
                let to = id.and_then(|id| owners.get(id).copied().flatten());
                if let Some(to) = to {
                    if self.to[at].is_none() && self.back[to].is_none() && of_a(at) && of_b(to) {
                        self.join(at, to);
                    }
                }
            }
        }
    }

    fn free(&self, a: usize, b: usize) -> (Vec<usize>, Vec<usize>) {
        let of_a = self.a.items[a].children.iter().copied();
        let of_b = self.b.items[b].children.iter().copied();
        (
            of_a.filter(|at| self.to[*at].is_none()).collect(),
            of_b.filter(|at| self.back[*at].is_none()).collect(),
        )
    }

    fn drain(&mut self) {
        while let Some((a, b)) = self.left.pop() {
            let (of_a, of_b) = self.free(a, b);
            let by_name = self.a.kind == Kind::Project;
            let name_a = |at: usize| {
                let item = &self.a.items[at];
                let class = if by_name { "" } else { item.class.as_str() };
                (item.name.as_str(), class)
            };
            let name_b = |at: usize| {
                let item = &self.b.items[at];
                let class = if by_name { "" } else { item.class.as_str() };
                (item.name.as_str(), class)
            };
            for (of_a, of_b) in grouped(of_a, of_b, name_a, name_b) {
                self.alike(of_a, of_b, None);
            }
        }
    }

    /// Matches instances that are alike: first those that are the same in all, then those
    /// that are the same but for what is under them, then the most like.
    fn alike(&mut self, mut of_a: Vec<usize>, mut of_b: Vec<usize>, least: Option<f64>) {
        if let ([a], [b], None) = (of_a.as_slice(), of_b.as_slice(), least) {
            if !self.is_elsewhere(*a, *b) {
                self.join(*a, *b);
            }
            return;
        }
        for whole in [true, false] {
            let mut by: HashMap<u64, VecDeque<usize>> = HashMap::new();
            for at in &of_b {
                let item = &self.b.items[*at];
                let hash = if whole { item.full } else { item.own };
                by.entry(hash).or_default().push_back(*at);
            }
            for a in &of_a {
                let item = &self.a.items[*a];
                if least.is_some() && !(whole && self.says_something(self.a, *a)) {
                    continue;
                }
                let hash = if whole { item.full } else { item.own };
                let to = by.get_mut(&hash).and_then(VecDeque::pop_front);
                if let Some(b) = to {
                    self.join(*a, b);
                }
            }
            of_a.retain(|at| self.to[*at].is_none());
            of_b.retain(|at| self.back[*at].is_none());
        }
        let mut found: Vec<(f64, usize, usize, usize)> = Vec::new();
        let mut look = |i: usize, j: usize| {
            let (same, part) = self.likeness(of_a[i], of_b[j]);
            let is_one = match least {
                Some(least) => same > 0 && part >= least,
                None => part >= ALIKE || !self.is_elsewhere(of_a[i], of_b[j]),
            };
            if is_one {
                found.push((part, i.abs_diff(j), i, j));
            }
        };
        if of_a.len().saturating_mul(of_b.len()) > MOST {
            (0..of_a.len().min(of_b.len())).for_each(|i| look(i, i));
        } else {
            for i in 0..of_a.len() {
                (0..of_b.len()).for_each(|j| look(i, j));
            }
        }
        found.sort_by(|a, b| {
            b.0.total_cmp(&a.0)
                .then((a.1, a.2, a.3).cmp(&(b.1, b.2, b.3)))
        });
        for (_, _, i, j) in found {
            if self.to[of_a[i]].is_none() && self.back[of_b[j]].is_none() {
                self.join(of_a[i], of_b[j]);
            }
        }
    }

    /// Whether two of one name and place are little alike, and one of them is as it was in
    /// another place: it was moved there, and something else has its name.
    fn is_elsewhere(&self, a: usize, b: usize) -> bool {
        let (full_a, full_b) = (self.a.items[a].full, self.b.items[b].full);
        let is_moved = (self.says_something(self.a, a) && self.whole[1].contains_key(&full_a))
            || (self.says_something(self.b, b) && self.whole[0].contains_key(&full_b));
        !self.is_last && full_a != full_b && is_moved && self.likeness(a, b).1 < ALIKE
    }

    /// Whether there is enough stated of an instance to know it by.
    fn says_something(&self, version: &Version, at: usize) -> bool {
        let item = &version.items[at];
        let named = |key: &&Key| matches!(key, Key::Name | Key::Class);
        item.values.keys().filter(|key| !named(key)).count() + item.children.len() > 0
    }

    /// How many things of two are the same, and what part that is of all they have.
    fn likeness(&self, a: usize, b: usize) -> (usize, f64) {
        let (a, b) = (&self.a.items[a], &self.b.items[b]);
        let named = |key: &Key| matches!(key, Key::Name | Key::Class);
        let (mut same, mut all) = (0, 0);
        for (key, of_a) in a.values.iter().filter(|(key, _)| !named(key)) {
            all += 1;
            same += usize::from(match (of_a, b.values.get(key)) {
                (Val::Link(a, _), Some(Val::Link(b, _))) => {
                    self.to[*a] == Some(*b) || self.a.items[*a].name == self.b.items[*b].name
                }
                (_, Some(of_b)) => is_same(key, (&a.class, of_a), (&b.class, of_b)),
                _ => false,
            });
        }
        let only_b = |key: &&Key| !named(key) && !a.values.contains_key(*key);
        all += b.values.keys().filter(only_b).count();
        let (of_a, of_b) = (a.children.len(), b.children.len());
        all += of_a.max(of_b);
        if of_a.max(of_b) <= COUNTED {
            let mut names: HashMap<(&str, &str), usize> = HashMap::new();
            for at in &b.children {
                let item = &self.b.items[*at];
                *names.entry((&item.name, &item.class)).or_default() += 1;
            }
            for at in &a.children {
                let item = &self.a.items[*at];
                let left = names.get_mut(&(item.name.as_str(), item.class.as_str()));
                if let Some(left) = left.filter(|left| **left > 0) {
                    *left -= 1;
                    same += 1;
                }
            }
        } else {
            same += of_a.min(of_b);
        }
        (
            same,
            if all == 0 {
                0.0
            } else {
                same as f64 / all as f64
            },
        )
    }

    /// What is as it was, in another parent.
    fn moved_whole(&mut self) {
        let mut by: HashMap<u64, VecDeque<usize>> = HashMap::new();
        for (at, item) in self.b.items.iter().enumerate() {
            if self.back[at].is_none() {
                by.entry(item.full).or_default().push_back(at);
            }
        }
        for at in 0..self.a.items.len() {
            if self.to[at].is_some() || !self.says_something(self.a, at) {
                continue;
            }
            let Some(found) = by.get_mut(&self.a.items[at].full) else {
                continue;
            };
            while let Some(to) = found.pop_front() {
                if self.back[to].is_none() {
                    self.join(at, to);
                    self.drain();
                    break;
                }
            }
        }
    }

    /// What has another name in the same parent, and is as it was, or `changed` too.
    fn renamed(&mut self, changed: bool) {
        for a in 0..self.a.items.len() {
            let Some(b) = self.to[a] else { continue };
            let (of_a, of_b) = self.free(a, b);
            if of_a.is_empty() || of_b.is_empty() {
                continue;
            }
            let (items_a, items_b) = (&self.a.items, &self.b.items);
            let key = |class: &str, hash: u64| (class.to_owned(), if changed { 0 } else { hash });
            let of = grouped(
                of_a,
                of_b,
                |at| key(&items_a[at].class, items_a[at].nameless),
                |at| key(&items_b[at].class, items_b[at].nameless),
            );
            for (of_a, of_b) in of {
                if changed {
                    self.alike(of_a, of_b, Some(ALIKE));
                } else if self.says_something(self.a, of_a[0]) {
                    for (a, b) in of_a.into_iter().zip(of_b) {
                        self.join(a, b);
                    }
                }
            }
            self.drain();
        }
    }

    /// What has its name in another parent, and was changed too.
    fn moved(&mut self) {
        let of_a = (0..self.a.items.len()).filter(|at| self.to[*at].is_none());
        let of_b = (0..self.b.items.len()).filter(|at| self.back[*at].is_none());
        let (items_a, items_b) = (&self.a.items, &self.b.items);
        let name_a = |at: usize| (items_a[at].name.as_str(), items_a[at].class.as_str());
        let name_b = |at: usize| (items_b[at].name.as_str(), items_b[at].class.as_str());
        for (mut of_a, mut of_b) in grouped(of_a.collect(), of_b.collect(), name_a, name_b) {
            of_a.retain(|at| self.to[*at].is_none());
            of_b.retain(|at| self.back[*at].is_none());
            self.alike(of_a, of_b, Some(ALIKE));
            self.drain();
        }
    }

    /// Matches what both sides added, where `a` and `b` are ours and theirs and what the
    /// common version has is [`known`](Pairs::known). Two are one if they have one id or are
    /// the same in all; others that are only called alike are two. `seeds` are those that
    /// both have, and whether the common version has it too.
    pub fn added(mut self, seeds: &[(usize, usize, bool)]) -> Vec<(usize, usize)> {
        let is_project = self.a.kind == Kind::Project;
        self.is_last = true;
        let (to, back) = (self.to.clone(), self.back.clone());
        let mut found = Vec::new();
        self.tops();
        if !is_project {
            self.ids(|at| to[at].is_none(), |at| back[at].is_none());
        }
        for (a, b, is_common) in seeds {
            if is_project || !is_common {
                self.left.push((*a, *b));
                continue;
            }
            let (of_a, of_b) = self.free(*a, *b);
            let (items_a, items_b) = (&self.a.items, &self.b.items);
            let same = grouped(of_a, of_b, |at| items_a[at].full, |at| items_b[at].full);
            for (of_a, of_b) in same {
                for (a, b) in of_a.into_iter().zip(of_b) {
                    self.join(a, b);
                }
            }
        }
        self.drain();
        for (at, is_known) in to.iter().enumerate() {
            if let (None, Some(to)) = (is_known, self.to[at]) {
                found.push((at, to));
            }
        }
        found
    }
}

/// Those of each side that have one key, in the order of the first of each in `a`, for keys
/// that both have.
fn grouped<K: std::hash::Hash + Eq>(
    of_a: Vec<usize>,
    of_b: Vec<usize>,
    key_a: impl Fn(usize) -> K,
    key_b: impl Fn(usize) -> K,
) -> Vec<(Vec<usize>, Vec<usize>)> {
    let mut groups: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    let mut by: HashMap<K, usize> = HashMap::new();
    for at in of_a {
        let index = *by.entry(key_a(at)).or_insert(groups.len());
        if index == groups.len() {
            groups.push(Default::default());
        }
        groups[index].0.push(at);
    }
    for at in of_b {
        if let Some(index) = by.get(&key_b(at)) {
            groups[*index].1.push(at);
        }
    }
    groups.retain(|(_, of_b)| !of_b.is_empty());
    groups
}
