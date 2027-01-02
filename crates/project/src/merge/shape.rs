//! The joined tree by the answers so far: what is in it, and where.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::version::{Key, Val, ROOT};
use super::{Ask, Merge, Pick, Side, SIDES};
use crate::reader::ID;

pub(super) struct Shape {
    pub unanswered: Side,
    /// The children of each, in order. What is not in the joined file is in none.
    pub children: Vec<Vec<usize>>,
    pub is_there: Vec<bool>,
    /// Ids to be given to instances that would be without, as a reference is made by one.
    pub given: HashMap<usize, String>,
}

/// A value of the joined file.
pub(super) enum Got<'m> {
    /// As this version has it.
    Of(Side, &'m Val),
    Made(&'m Val),
    /// Of the terrain of this number.
    Ground(usize),
}

/// Instances that are where `unanswered` has them, to be in no circle.
#[derive(Default)]
struct Over {
    nodes: BTreeSet<usize>,
    /// Those that are put at the top, since even that leaves a circle.
    cut: BTreeSet<usize>,
}

/// What is above each instance, or a way from one that leads back to it.
enum Above {
    Tree(Vec<usize>),
    Circle(Vec<usize>),
}

impl Merge {
    fn answer_to(&self, pick: &Pick, unanswered: Side) -> Side {
        match pick {
            Pick::From(side) => *side,
            Pick::Ask(asked) => self.questions[*asked].answer.unwrap_or(unanswered),
            Pick::Made(_) | Pick::Ground(_) => Side::Ours,
        }
    }

    /// Whose text a JSON file is written over.
    pub(super) fn base(&self, unanswered: Side) -> Side {
        self.answer_to(&self.base, unanswered)
    }

    /// The version that says all of an instance which not both sides have.
    fn whole(&self, node: usize, unanswered: Side) -> Option<Side> {
        let of = &self.nodes[node];
        if let (Some(_), Some(_), None) = (of.of[1], of.of[2], of.deleted) {
            return None;
        }
        let side = match of.deleted {
            Some(asked) => self.questions[asked].answer.unwrap_or(unanswered),
            None => Side::Ours,
        };
        let sides = [side, Side::Ours, Side::Theirs, Side::Common];
        sides
            .into_iter()
            .find(|side| of.of[*side as usize].is_some())
    }

    fn is_there(&self, node: usize, unanswered: Side) -> bool {
        let of = &self.nodes[node];
        let Some(asked) = of.deleted else {
            return !of.is_gone;
        };
        let side = self.questions[asked].answer.unwrap_or(unanswered);
        of.of[side as usize].is_some()
    }

    /// What the joined file states, or nothing.
    pub(super) fn get(&self, node: usize, key: &Key, unanswered: Side) -> Option<Got<'_>> {
        if let Some(side) = self.whole(node, unanswered) {
            return Some(Got::Of(side, self.val(node, side, key)?));
        }
        let pick = self.nodes[node].picks.get(key);
        match pick {
            Some(Pick::Made(val)) => return Some(Got::Made(val)),
            Some(Pick::Ground(at)) => return Some(Got::Ground(*at)),
            _ => {}
        }
        let mut side = pick.map_or(Side::Ours, |pick| self.answer_to(pick, unanswered));
        let has_none = self.nodes[node].of[side as usize].is_none();
        if has_none && matches!(key, Key::Name | Key::Class) {
            // Both added it, and it is to be called something.
            side = Side::Ours;
        }
        Some(Got::Of(side, self.val(node, side, key)?))
    }

    fn text_of(&self, node: usize, key: &Key, unanswered: Side) -> Option<String> {
        match self.get(node, key, unanswered)? {
            Got::Of(_, val) | Got::Made(val) => match val {
                Val::Text(node) => node.text().map(str::to_owned),
                Val::Value(rbx_types::Variant::String(text)) => Some(text.clone()),
                _ => None,
            },
            Got::Ground(_) => None,
        }
    }

    pub(super) fn name_of(&self, node: usize, shape: &Shape) -> String {
        let stated = self.text_of(node, &Key::Name, shape.unanswered);
        stated.unwrap_or_else(|| self.short_name(node))
    }

    pub(super) fn class_of(&self, node: usize, shape: &Shape) -> String {
        let stated = self.text_of(node, &Key::Class, shape.unanswered);
        let any = || {
            let sides = [Side::Ours, Side::Theirs, Side::Common].into_iter();
            sides.filter_map(|side| self.class_in(node, side)).next()
        };
        stated.unwrap_or_else(|| any().unwrap_or_default().to_owned())
    }

    /// The id that references to an instance are made by.
    pub(super) fn id_of(&self, node: usize, shape: &Shape) -> Option<String> {
        if let Some(given) = shape.given.get(&node) {
            return Some(given.clone());
        }
        self.stated_id(node, shape.unanswered)
    }

    fn stated_id(&self, node: usize, unanswered: Side) -> Option<String> {
        let by_attribute = self.text_of(node, &Key::Attribute(ID.to_owned()), unanswered);
        by_attribute.or_else(|| {
            let field = self.id_field(node)?;
            self.text_of(node, &Key::Field(field.to_owned()), unanswered)
        })
    }

    /// The field of an instance that says its id, if it may have one.
    pub(super) fn id_field(&self, node: usize) -> Option<&'static str> {
        use super::version::Kind;
        match self.versions[0].kind {
            Kind::Project => Some("$id"),
            Kind::Meta => Some("id"),
            Kind::Model => (self.parent_in_any(node) == Some(ROOT)).then_some("id"),
            Kind::Dom(_) => None,
        }
    }

    /// What each is in, or a circle.
    fn above(&self, unanswered: Side, is_there: &[bool], over: &Over) -> Above {
        let is_json = self.versions[0].kind.is_json();
        let parents = (0..self.nodes.len()).map(|node| {
            if node == ROOT || !is_there[node] {
                return ROOT;
            }
            if over.cut.contains(&node) {
                // A JSON file has one at its top.
                let mut nodes = 0..self.nodes.len();
                let top = nodes.find(|at| is_there[*at] && self.parent_in_any(*at) == Some(ROOT));
                return top.filter(|_| is_json).unwrap_or(ROOT);
            }
            let side = match self.whole(node, unanswered) {
                Some(side) => side,
                None if over.nodes.contains(&node) => unanswered,
                None => self.answer_to(&self.nodes[node].parent, unanswered),
            };
            let others: &[Side] = match side {
                Side::Ours => &[Side::Ours, Side::Theirs, Side::Common],
                Side::Theirs => &[Side::Theirs, Side::Ours, Side::Common],
                Side::Common => &[Side::Common],
            };
            let mut of = others.iter().filter_map(|side| self.parent_in(node, *side));
            of.find(|parent| is_there[*parent]).unwrap_or_else(|| {
                // What it was in is gone, so it is in what that was in.
                let above = |at: &usize| self.parent_in(*at, side);
                let mut above = std::iter::successors(Some(node), above).skip(1);
                above.find(|at| is_there[*at]).unwrap_or(ROOT)
            })
        });
        let parents: Vec<usize> = parents.collect();
        // 0 for not looked at, 1 for on this way, 2 for one that leads to the top.
        let mut seen = vec![0u8; parents.len()];
        seen[ROOT] = 2;
        for start in 0..parents.len() {
            let mut way = Vec::new();
            let mut at = start;
            while seen[at] == 0 {
                seen[at] = 1;
                way.push(at);
                at = parents[at];
            }
            if seen[at] == 1 {
                let from = way.iter().position(|on| *on == at).unwrap_or(0);
                return Above::Circle(way.split_off(from));
            }
            for at in way {
                seen[at] = 2;
            }
        }
        Above::Tree(parents)
    }

    /// Instances that are in each other by what is settled or answered.
    pub(super) fn circle(&self) -> Option<Vec<usize>> {
        let unanswered = Side::Ours;
        // Where it is not said yet whether something is deleted, it may be there.
        let is_asked = |node: usize| {
            let asked = self.nodes[node].deleted;
            asked.is_some_and(|asked| self.questions[asked].answer.is_none())
        };
        let is_there = (0..self.nodes.len())
            .map(|node| is_asked(node) || self.is_there(node, unanswered))
            .collect::<Vec<bool>>();
        let mut over = Over::default();
        loop {
            let Above::Circle(circle) = self.above(unanswered, &is_there, &over) else {
                return None;
            };
            let is_open = |node: &usize| match self.nodes[*node].parent {
                Pick::Ask(asked) => self.questions[asked].answer.is_none(),
                _ => is_asked(*node),
            };
            if !circle.iter().any(is_open) {
                let asked = |node: &usize| match self.nodes[*node].parent {
                    Pick::Ask(asked) => Some(asked),
                    _ => None,
                };
                // Where one answer is for all of them already, there is no more to ask.
                let first = asked(&circle[0]);
                let is_one = first.is_some() && circle.iter().all(|node| asked(node) == first);
                return (!is_one).then_some(circle);
            }
            self.widen(&mut over, circle);
        }
    }

    /// Adds the instances of a circle, and those that are asked about with them.
    fn widen(&self, over: &mut Over, circle: Vec<usize>) {
        let before = over.nodes.len();
        let first = circle[0];
        for node in circle {
            over.nodes.insert(node);
            if let Pick::Ask(asked) = self.nodes[node].parent {
                if let Ask::Parent(with) = &self.asks[asked] {
                    over.nodes.extend(with);
                }
            }
        }
        if over.nodes.len() == before {
            over.cut.insert(first);
        }
    }

    pub(super) fn shape(&self, unanswered: Side) -> Shape {
        let is_there = (0..self.nodes.len()).map(|node| self.is_there(node, unanswered));
        let is_there: Vec<bool> = is_there.collect();
        let mut over = Over::default();
        let parents = loop {
            match self.above(unanswered, &is_there, &over) {
                Above::Tree(parents) => break parents,
                Above::Circle(circle) => self.widen(&mut over, circle),
            }
        };
        let mut children = vec![Vec::new(); self.nodes.len()];
        for (node, parent) in parents.iter().enumerate() {
            if node != ROOT && is_there[node] {
                children[*parent].push(node);
            }
        }
        for (node, children) in children.iter_mut().enumerate() {
            if !children.is_empty() {
                *children = self.in_order(node, std::mem::take(children), unanswered);
            }
        }
        let mut shape = Shape {
            unanswered,
            children,
            is_there,
            given: HashMap::new(),
        };
        shape.given = self.ids_to_give(&shape);
        shape
    }

    /// Puts children in the order of the version that says it, with what only another has
    /// after what it follows there. What both added in one spot is in the order of what it
    /// is, so that it does not matter who is who.
    fn in_order(&self, node: usize, children: Vec<usize>, unanswered: Side) -> Vec<usize> {
        let base = match self.whole(node, unanswered) {
            Some(side) => side,
            None => self.answer_to(&self.nodes[node].order, unanswered),
        };
        let kept: HashSet<usize> = children.iter().copied().collect();
        let lists = SIDES.map(|side| {
            let mut list = self.children_in(node, side);
            list.retain(|child| kept.contains(child));
            list
        });
        let mut sides = [base, Side::Ours, Side::Theirs, Side::Common].into_iter();
        let base = sides.find(|side| !lists[*side as usize].is_empty());
        let base = base.unwrap_or(Side::Ours);
        let (common, sides) = lists.split_first().expect("three lists");
        let mut settled = lists[base as usize].clone();
        for list in sides.iter().filter(|list| !list.is_empty()) {
            let has: HashSet<usize> = list.iter().copied().collect();
            settled.retain(|child| has.contains(child));
        }
        // What both have and the common version has not, where its order is taken.
        let both = match self.first_of(&sides[0], &sides[1]) {
            Side::Theirs => [&sides[1], &sides[0]],
            _ => [&sides[0], &sides[1]],
        };
        let in_other: HashSet<usize> = both[1].iter().copied().collect();
        let both = both[0].iter().filter(|child| in_other.contains(child));
        let settled = self.put_in(settled, &[&both.copied().collect::<Vec<_>>()]);
        let mut ordered = self.put_in(settled, &[&sides[0], &sides[1], common]);
        // What is here only because all it was in is gone.
        let placed: HashSet<usize> = ordered.iter().copied().collect();
        ordered.extend(children.into_iter().filter(|child| !placed.contains(child)));
        ordered
    }

    /// Puts what is in other lists and not in one into that one, each after what it follows
    /// in its own.
    fn put_in(&self, settled: Vec<usize>, lists: &[&Vec<usize>]) -> Vec<usize> {
        let is_settled: HashSet<usize> = settled.iter().copied().collect();
        let mut placed = is_settled.clone();
        let mut after: BTreeMap<Option<usize>, Vec<Vec<usize>>> = BTreeMap::new();
        for list in lists {
            let mut last = None;
            let mut runs: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
            for child in *list {
                if is_settled.contains(child) {
                    last = Some(*child);
                } else if placed.insert(*child) {
                    runs.entry(last).or_default().push(*child);
                }
            }
            for (last, run) in runs {
                after.entry(last).or_default().push(run);
            }
        }
        let mut ordered = Vec::with_capacity(placed.len());
        let mut put = |last: Option<usize>, ordered: &mut Vec<usize>| {
            let mut runs = after.remove(&last).unwrap_or_default();
            runs.sort_by_cached_key(|run| self.looks(run[0]));
            ordered.extend(runs.into_iter().flatten());
        };
        put(None, &mut ordered);
        for child in settled {
            ordered.push(child);
            put(Some(child), &mut ordered);
        }
        ordered
    }

    /// Which of the orders of ours and theirs counts for what both have, where nothing else
    /// says it: ours where they are the same, and else the one that what is in it says, so
    /// that it does not matter who is who.
    pub(super) fn first_of(&self, ours: &[usize], theirs: &[usize]) -> Side {
        let has = |list: &[usize]| list.iter().copied().collect::<HashSet<_>>();
        let (in_ours, in_theirs) = (has(ours), has(theirs));
        let ours = ours.iter().filter(|node| in_theirs.contains(node));
        let theirs = theirs.iter().filter(|node| in_ours.contains(node));
        let first = ours.zip(theirs).find(|(ours, theirs)| ours != theirs);
        match first {
            Some((ours, theirs)) if self.looks(*theirs) < self.looks(*ours) => Side::Theirs,
            _ => Side::Ours,
        }
    }

    fn looks(&self, node: usize) -> Vec<(String, String, u64)> {
        let of = &self.nodes[node].of;
        let looks = SIDES.iter().filter_map(|side| {
            let item = &self.versions[*side as usize].items[of[*side as usize]?];
            Some((item.name.clone(), item.class.clone(), item.full))
        });
        let mut looks: Vec<_> = looks.collect();
        looks.sort_unstable();
        looks
    }

    /// The links of an instance that are in the joined file: by what each is stated, the
    /// version it is from, and the instance of that version and of the joined file it is to.
    pub(super) fn links(&self, node: usize, unanswered: Side) -> Vec<(Key, Side, usize, usize)> {
        let mut keys = BTreeSet::new();
        for side in SIDES {
            if let Some(item) = self.nodes[node].of[side as usize] {
                keys.extend(&self.versions[side as usize].items[item].links);
            }
        }
        let links = keys.into_iter().filter_map(|key| {
            let Got::Of(side, Val::Link(to, _)) = self.get(node, key, unanswered)? else {
                return None;
            };
            Some((key.clone(), side, *to, self.of[side as usize][*to]))
        });
        links.collect()
    }

    fn ids_to_give(&self, shape: &Shape) -> HashMap<usize, String> {
        let mut given = HashMap::new();
        for node in (0..self.nodes.len()).filter(|node| shape.is_there[*node]) {
            for (key, side, item, to) in self.links(node, shape.unanswered) {
                let by_id = matches!(key, Key::Attribute(_));
                if by_id && shape.is_there[to] && self.stated_id(to, shape.unanswered).is_none() {
                    let id = &self.versions[side as usize].items[item].ids[0];
                    given.extend(id.clone().map(|id| (to, id)));
                }
            }
        }
        given
    }
}
