//! What is settled between the three versions, and what is to be asked.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use placewright_classdata::names::replaced_by;
use placewright_core::{ClassDb, PropertySpread};
use rbx_types::{Tags, Variant};

use super::pair::{pair, Pairs};
use super::version::{is_same, variant, Key, Kind, Val, Version, ROOT};
use super::{terrain, words, Ask, Merge, Node, Pick, Question, Side, Stated, What, SIDES};
use crate::reader::ID;

/// What makes the shape of a union or a mesh: nothing tells the parts of it, so it is one
/// version's whole.
const SHAPE: [&str; 13] = [
    "AssetId",
    "MeshId",
    "MeshContent",
    "ChildData",
    "ChildData2",
    "MeshData",
    "MeshData2",
    "PhysicsData",
    "PhysicalConfigData",
    "InitialSize",
    "AeroMeshData",
    "SlimHash",
    "VertexCount",
];

/// How what each side made of something compares with what it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    None,
    Ours,
    Theirs,
    Alike,
    Asked,
}

impl Change {
    /// From whether ours and theirs are as the common version, and as each other.
    fn of(ours: bool, theirs: bool, each_other: impl FnOnce() -> bool) -> Change {
        match (ours, theirs) {
            (true, true) => Change::None,
            (false, true) => Change::Ours,
            (true, false) => Change::Theirs,
            (false, false) if each_other() => Change::Alike,
            (false, false) => Change::Asked,
        }
    }

    fn of_each<T: PartialEq>([common, ours, theirs]: [T; 3]) -> Change {
        Change::of(ours == common, theirs == common, || ours == theirs)
    }

    fn side(self) -> Side {
        match self {
            Change::Theirs => Side::Theirs,
            _ => Side::Ours,
        }
    }
}

pub(super) fn decide(
    path: PathBuf,
    versions: [Version; 3],
    settled: Option<Side>,
    classes: &ClassDb,
) -> Merge {
    let (nodes, of) = nodes(&versions);
    let mut merge = Merge {
        path,
        versions,
        nodes,
        of,
        questions: Vec::new(),
        asks: Vec::new(),
        base: Pick::default(),
        terrains: Vec::new(),
        settled,
    };
    if settled.is_some() {
        // Its instances are those of that one version.
        merge.take_whole(settled.unwrap_or(Side::Ours));
        return merge;
    }
    merge.comments();
    merge.deletions();
    for node in 0..merge.nodes.len() {
        merge.values(node, classes);
        merge.parents(node);
        merge.orders(node);
    }
    merge.find_circles();
    merge
}

/// The instances of all three, each once.
fn nodes(versions: &[Version; 3]) -> (Vec<Node>, [Vec<usize>; 3]) {
    let [common, ours, theirs] = versions;
    let to_ours = pair(common, ours);
    let to_theirs = pair(common, theirs);
    let mut nodes: Vec<Node> = Vec::new();
    let mut pairs = Pairs::new(ours, theirs);
    for (at, (ours, theirs)) in to_ours.iter().zip(&to_theirs).enumerate() {
        pairs.known(*ours, *theirs);
        nodes.push(Node {
            of: [Some(at), *ours, *theirs],
            ..Node::default()
        });
    }
    let seeds = nodes.iter().enumerate().filter_map(|(at, node)| {
        // The top of a file that was not there is not known.
        let is_known = at != ROOT || !common.items[ROOT].children.is_empty();
        Some((node.of[1]?, node.of[2]?, is_known))
    });
    let added: HashMap<usize, usize> = pairs
        .added(&seeds.collect::<Vec<_>>())
        .into_iter()
        .collect();
    let of_ours: HashSet<usize> = nodes.iter().filter_map(|node| node.of[1]).collect();
    let mut of_theirs: HashSet<usize> = nodes.iter().filter_map(|node| node.of[2]).collect();
    for at in (0..ours.items.len()).filter(|at| !of_ours.contains(at)) {
        let other = added.get(&at).copied();
        of_theirs.extend(other);
        nodes.push(Node {
            of: [None, Some(at), other],
            ..Node::default()
        });
    }
    for at in (0..theirs.items.len()).filter(|at| !of_theirs.contains(at)) {
        nodes.push(Node {
            of: [None, None, Some(at)],
            ..Node::default()
        });
    }
    let mut of = [common, ours, theirs].map(|version| vec![ROOT; version.items.len()]);
    for (node, of_each) in nodes.iter().enumerate() {
        for (of, item) in of.iter_mut().zip(of_each.of) {
            if let Some(item) = item {
                of[item] = node;
            }
        }
    }
    (nodes, of)
}

impl Merge {
    fn take_whole(&mut self, side: Side) {
        for node in &mut self.nodes {
            node.is_gone = node.of[side as usize].is_none();
            node.parent = Pick::From(side);
            node.order = Pick::From(side);
        }
        self.base = Pick::From(side);
        for node in 0..self.nodes.len() {
            let keys = self.keys(node, &[Key::Name, Key::Class]);
            let picks = keys.into_iter().map(|key| (key, Pick::From(side)));
            self.nodes[node].picks = picks.collect();
        }
    }

    /// Which of some keys any version states of an instance.
    fn keys(&self, node: usize, of: &[Key]) -> Vec<Key> {
        let of = of.iter();
        of.filter(|key| {
            SIDES
                .iter()
                .any(|side| self.val(node, *side, key).is_some())
        })
        .cloned()
        .collect()
    }

    pub(super) fn val(&self, node: usize, side: Side, key: &Key) -> Option<&Val> {
        let item = self.nodes[node].of[side as usize]?;
        self.versions[side as usize].items[item].values.get(key)
    }

    pub(super) fn class_in(&self, node: usize, side: Side) -> Option<&str> {
        let item = self.nodes[node].of[side as usize]?;
        Some(&self.versions[side as usize].items[item].class)
    }

    /// Whether two versions state the same of an instance.
    fn same(&self, node: usize, key: &Key, a: Side, b: Side) -> bool {
        match (self.val(node, a, key), self.val(node, b, key)) {
            (None, None) => true,
            (Some(Val::Link(to_a, _)), Some(Val::Link(to_b, _))) => {
                self.of[a as usize][*to_a] == self.of[b as usize][*to_b]
            }
            (Some(Val::Link(..)), _) | (_, Some(Val::Link(..))) => false,
            (Some(of_a), Some(of_b)) => {
                let class = |side| self.class_in(node, side).unwrap_or_default();
                is_same(key, (class(a), of_a), (class(b), of_b))
            }
            _ => false,
        }
    }

    fn change(&self, node: usize, key: &Key) -> Change {
        Change::of(
            self.same(node, key, Side::Common, Side::Ours),
            self.same(node, key, Side::Common, Side::Theirs),
            || self.same(node, key, Side::Ours, Side::Theirs),
        )
    }

    /// Every key that two versions, or all, state of an instance.
    pub(super) fn all_keys(&self, node: usize) -> BTreeSet<Key> {
        let items = SIDES.iter().filter_map(|side| {
            let item = self.nodes[node].of[*side as usize]?;
            Some(&self.versions[*side as usize].items[item])
        });
        items.flat_map(|item| item.values.keys().cloned()).collect()
    }

    fn ask(&mut self, node: usize, what: What, values: [Stated; 3], ask: Ask) -> usize {
        let class = [Side::Ours, Side::Theirs, Side::Common]
            .into_iter()
            .find_map(|side| self.class_in(node, side));
        self.questions.push(Question {
            path: self.path_of(node),
            class: class.unwrap_or_default().to_owned(),
            what,
            values,
            at: self.places(node),
            answer: None,
        });
        self.asks.push(ask);
        self.questions.len() - 1
    }

    fn comments(&mut self) {
        let all = self.versions.each_ref().map(|version| &version.comments);
        let change = Change::of_each(all);
        if change != Change::Asked {
            self.base = Pick::From(change.side());
            return;
        }
        let values = all.map(|comments| match comments.as_slice() {
            [] => Stated::Nothing,
            some => Stated::Words(some.join(" ")),
        });
        let asked = self.ask(ROOT, What::Comments, values, Ask::Picks);
        self.base = Pick::Ask(asked);
    }

    // What one side deleted.

    fn deletions(&mut self) {
        for (by, keeper) in [(Side::Ours, Side::Theirs), (Side::Theirs, Side::Ours)] {
            let is_deleted = |node: &Node| node.of[0].is_some() && node.of[by as usize].is_none();
            let referred = self.newly_referred(keeper);
            let mut regions = Vec::new();
            for at in 0..self.nodes.len() {
                let node = &self.nodes[at];
                if !is_deleted(node) || node.of[keeper as usize].is_none() {
                    continue;
                }
                let parent = self.parent_in(at, keeper);
                if parent.is_some_and(|parent| !is_deleted(&self.nodes[parent])) {
                    regions.push(self.region(at, by, keeper, &referred));
                }
            }
            for (region, is_asked) in regions {
                if !is_asked {
                    for node in region {
                        self.nodes[node].is_gone = true;
                    }
                    continue;
                }
                let there = |is| Stated::Words(if is { "there" } else { "deleted" }.to_owned());
                let values = SIDES.map(|side| there(side != by));
                let asked = self.ask(region[0], What::Deleted { by }, values, Ask::Picks);
                for node in region {
                    self.nodes[node].deleted = Some(asked);
                }
            }
        }
        for node in &mut self.nodes {
            node.is_gone |= node.of[1].is_none() && node.of[2].is_none();
        }
    }

    /// The instances that a side made a reference to which the common version has not.
    fn newly_referred(&self, by: Side) -> BTreeSet<usize> {
        let version = &self.versions[by as usize];
        let mut found = BTreeSet::new();
        for (at, item) in version.items.iter().enumerate() {
            let node = self.of[by as usize][at];
            for key in &item.links {
                if let Some(Val::Link(to, _)) = item.values.get(key) {
                    if !self.same(node, key, Side::Common, by) {
                        found.insert(self.of[by as usize][*to]);
                    }
                }
            }
        }
        found
    }

    /// What goes with an instance that one side deleted, as the other has it, and whether
    /// that other changed anything there.
    fn region(
        &self,
        top: usize,
        by: Side,
        keeper: Side,
        referred: &BTreeSet<usize>,
    ) -> (Vec<usize>, bool) {
        let (mut region, mut is_changed) = (Vec::new(), false);
        let mut left = vec![top];
        while let Some(at) = left.pop() {
            let node = &self.nodes[at];
            let was = self.parent_in(at, Side::Common);
            let is_moved = was != self.parent_in(at, keeper);
            is_changed |= is_moved;
            if node.of[by as usize].is_some() {
                // The side that deleted the rest put it somewhere else.
                continue;
            }
            region.push(at);
            let is_as_it_was = || {
                let mut keys = self.all_keys(at).into_iter();
                keys.all(|key| self.same(at, &key, Side::Common, keeper))
            };
            is_changed |= node.of[0].is_none() || referred.contains(&at) || !is_as_it_was();
            if let Some(item) = node.of[keeper as usize] {
                let children = &self.versions[keeper as usize].items[item].children;
                let to = |child: &usize| self.of[keeper as usize][*child];
                left.extend(children.iter().rev().map(to));
            }
        }
        (region, is_changed)
    }

    // What both have.

    fn values(&mut self, node: usize, classes: &ClassDb) {
        let Node {
            of: [_, Some(ours), Some(theirs)],
            ..
        } = self.nodes[node]
        else {
            return;
        };
        let mut groups: BTreeMap<String, Vec<(Key, Change)>> = BTreeMap::new();
        let class = self.versions[1].items[ours].class.clone();
        let is_other = class != self.versions[2].items[theirs].class;
        let changes = self.all_keys(node).into_iter();
        let changes = changes.map(|key| (self.change(node, &key), key));
        let changes: Vec<(Change, Key)> = changes.filter(|(of, _)| *of != Change::None).collect();
        let spreads = changes.iter().filter_map(|(_, key)| match key {
            Key::Property(name) => classes.spread(&class, name),
            _ => None,
        });
        let spreads: Vec<&PropertySpread> = spreads.collect();
        for (change, key) in changes {
            let group = match &key {
                // All but the name goes with the class.
                Key::Name => "the name".to_owned(),
                _ if is_other => "the class".to_owned(),
                key => group_of(key, &class, classes, &spreads),
            };
            groups.entry(group).or_default().push((key, change));
        }
        for (_, keys) in groups {
            self.group(node, &class, keys, classes);
        }
    }

    /// Settles what is to be from one version together.
    fn group(&mut self, node: usize, class: &str, keys: Vec<(Key, Change)>, classes: &ClassDb) {
        let has = |change| keys.iter().any(|(_, of)| *of == change);
        let is_asked = has(Change::Asked) || (has(Change::Ours) && has(Change::Theirs));
        if !is_asked {
            let picks = keys.into_iter();
            let picks = picks.map(|(key, change)| (key, Pick::From(change.side())));
            self.nodes[node].picks.extend(picks);
            return;
        }
        let is_land = class == "Terrain" && !self.versions[0].kind.is_json();
        if is_land && keys.iter().all(|(key, _)| terrain::keys().contains(key)) {
            let items = SIDES.map(|side| {
                let item = self.nodes[node].of[side as usize]?;
                Some(&self.versions[side as usize].items[item])
            });
            if let Some(ground) = terrain::ground(items) {
                self.ground(node, ground);
                return;
            }
        }
        if let [(key @ Key::Property(name), _)] = keys.as_slice() {
            if name == "Tags" {
                if let Some(tags) = self.tags(node, key) {
                    let made = Pick::Made(Val::Value(tags));
                    self.nodes[node].picks.insert(key.clone(), made);
                    return;
                }
            }
        }
        let keys: Vec<Key> = keys.into_iter().map(|(key, _)| key).collect();
        let what = if keys.contains(&Key::Class) {
            What::Class
        } else {
            let link = |key: &Key| match key {
                Key::Property(name) => classes.link(class, name).map(|link| link.stored.clone()),
                _ => None,
            };
            words::what(
                keys.first(),
                link(&keys[0]).as_deref().filter(|_| keys.len() > 1),
            )
        };
        let values = SIDES.map(|side| self.stated(node, side, &keys));
        let asked = self.ask(node, what, values, Ask::Picks);
        let picks = keys.into_iter().map(|key| (key, Pick::Ask(asked)));
        self.nodes[node].picks.extend(picks);
    }

    /// The tags with what each side added and without what each took away: there is nothing
    /// to ask of a list of names.
    fn tags(&self, node: usize, key: &Key) -> Option<Variant> {
        let read = |side| {
            let Some(val) = self.val(node, side, key) else {
                return Some(Vec::new());
            };
            match variant(key, self.class_in(node, side)?, val)? {
                Variant::Tags(tags) => Some(tags.iter().map(str::to_owned).collect()),
                _ => None,
            }
        };
        let [common, ours, theirs]: [Option<Vec<String>>; 3] = SIDES.map(read);
        let (common, ours, theirs) = (common?, ours?, theirs?);
        let all: BTreeSet<&String> = common.iter().chain(&ours).chain(&theirs).collect();
        let kept = all.into_iter().filter(|tag| {
            let [common, ours, theirs] = [&common, &ours, &theirs].map(|of| of.contains(tag));
            if ours == theirs {
                ours
            } else {
                !common
            }
        });
        Some(Tags::from(kept.cloned().collect::<Vec<_>>()).into())
    }

    fn ground(&mut self, node: usize, ground: terrain::Ground) {
        let at = self.terrains.len();
        let (areas, slots) = (
            ground.join.areas().to_vec(),
            ground.join.slot_questions().to_vec(),
        );
        self.terrains.push(ground);
        for key in terrain::keys() {
            self.nodes[node].picks.insert(key, Pick::Ground(at));
        }
        for (index, area) in areas.into_iter().enumerate() {
            let values = [Stated::Nothing, Stated::Nothing, Stated::Nothing];
            self.ask(node, What::Area(area), values, Ask::Area(at, index));
        }
        for (index, slot) in slots.into_iter().enumerate() {
            let values = SIDES.map(|side| Stated::Words(words::slot(slot.choice(side))));
            let what = What::Slot(slot.slot);
            self.ask(node, what, values, Ask::Slot(at, index));
        }
    }

    fn parents(&mut self, node: usize) {
        let was = SIDES.map(|side| self.parent_in(node, side));
        let pick = match self.nodes[node].of {
            [_, Some(_), Some(_)] => match Change::of_each(was) {
                Change::Asked => {
                    let values = self.parents_in(node);
                    let asked = self.ask(node, What::Parent, values, Ask::Parent(vec![node]));
                    Pick::Ask(asked)
                }
                change => Pick::From(change.side()),
            },
            [_, None, Some(_)] => Pick::From(Side::Theirs),
            _ => Pick::From(Side::Ours),
        };
        self.nodes[node].parent = pick;
    }

    fn parents_in(&self, node: usize) -> [Stated; 3] {
        SIDES.map(|side| match self.parent_in(node, side) {
            None => Stated::Nothing,
            Some(ROOT) => Stated::Words("the top".to_owned()),
            Some(parent) => Stated::Words(self.path_of(parent)),
        })
    }

    fn orders(&mut self, node: usize) {
        let pick = match self.nodes[node].of {
            [_, Some(_), Some(_)] if self.versions[0].kind != Kind::Project => {
                let lists = SIDES.map(|side| self.children_in(node, side));
                let [common, ours, theirs] = lists.each_ref();
                let has = |list: &Vec<usize>| list.iter().copied().collect::<BTreeSet<_>>();
                let in_all = &(&has(common) & &has(ours)) & &has(theirs);
                let order = |list: &Vec<usize>| {
                    let list = list.iter().copied();
                    list.filter(|at| in_all.contains(at)).collect::<Vec<_>>()
                };
                match Change::of_each([order(common), order(ours), order(theirs)]) {
                    Change::Asked => {
                        let values = lists.each_ref().map(|list| {
                            let names = order(list).into_iter().map(|at| self.short_name(at));
                            Stated::Words(names.collect::<Vec<_>>().join(", "))
                        });
                        Pick::Ask(self.ask(node, What::Order, values, Ask::Picks))
                    }
                    Change::Theirs => Pick::From(Side::Theirs),
                    Change::Ours => Pick::From(Side::Ours),
                    Change::None | Change::Alike => Pick::From(self.first_of(ours, theirs)),
                }
            }
            [_, None, Some(_)] => Pick::From(Side::Theirs),
            _ => Pick::From(Side::Ours),
        };
        self.nodes[node].order = pick;
    }

    pub(super) fn children_in(&self, node: usize, side: Side) -> Vec<usize> {
        let side = side as usize;
        let Some(item) = self.nodes[node].of[side] else {
            return Vec::new();
        };
        let children = self.versions[side].items[item].children.iter();
        children.map(|child| self.of[side][*child]).collect()
    }

    /// Asks what instances are in that are in each other by what is settled: each side moved
    /// one into what the other moved.
    pub(super) fn find_circles(&mut self) {
        while let Some(mut nodes) = self.circle() {
            // With those that an earlier question of this kind is about.
            let mut more: Vec<usize> = Vec::new();
            for node in &nodes {
                if let Pick::Ask(asked) = self.nodes[*node].parent {
                    if let Ask::Parent(with) = &self.asks[asked] {
                        more.extend(with);
                    }
                }
            }
            nodes.extend(more);
            nodes.sort_unstable();
            nodes.dedup();
            let first = nodes[0];
            let each = nodes.iter().map(|node| self.parents_in(*node));
            let each: Vec<[Stated; 3]> = each.collect();
            let values = [0, 1, 2].map(|side| {
                let all = nodes.iter().zip(&each);
                let all = all.filter_map(|(node, parents)| {
                    let Stated::Words(parent) = &parents[side] else {
                        return None;
                    };
                    Some(format!("{} in {parent}", self.short_name(*node)))
                });
                Stated::Words(all.collect::<Vec<_>>().join(", "))
            });
            let ask = Ask::Parent(nodes.clone());
            let asked = self.ask(first, What::Parent, values, ask);
            for node in nodes {
                self.nodes[node].parent = Pick::Ask(asked);
            }
        }
    }
}

/// What is settled together: properties that are views of one value, or that are in place of
/// each other, or that make one shape.
fn group_of(key: &Key, class: &str, classes: &ClassDb, spreads: &[&PropertySpread]) -> String {
    let name = match key {
        Key::Property(name) => name.as_str(),
        // An attribute says an id too, and wins.
        Key::Field(name) if matches!(name.as_str(), "id" | "$id") => return "the id".to_owned(),
        Key::Attribute(name) if name == ID => return "the id".to_owned(),
        other => return format!("{other:?}"),
    };
    if terrain::keys().contains(key) && class == "Terrain" {
        return "the ground".to_owned();
    }
    let has_shape = classes.is_a(class, "PartOperation") || classes.is_a(class, "MeshPart");
    if has_shape && SHAPE.contains(&name) {
        return "the shape".to_owned();
    }
    let newer = replaced_by(class, name);
    let name = newer.first().copied().unwrap_or(name);
    // One that stands for several goes with each of them.
    let spread = spreads.iter().find(|spread| {
        let mut all = spread.over.iter().chain([&spread.name]);
        all.any(|one| **one == *name)
    });
    let name = spread.map_or(name, |spread| &spread.name);
    let stored = classes.link(class, name).map(|link| &*link.stored);
    stored.unwrap_or(name).to_owned()
}
