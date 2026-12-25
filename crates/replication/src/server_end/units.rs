//! What streams as one: the server's list of the pieces of `Workspace` a client is given
//! or not by where it is, kept up as the tree changes.
//!
//! A **unit** is a part, with whatever is under it that is no part, or a whole model whose
//! `ModelStreamingMode` keeps it together. A part under a part is a unit of its own, and
//! brings the parts it is under. Everything else in `Workspace` is told to every client,
//! but for a model of loose parts under `ModelStreamingBehavior.Improved`, which is told
//! while any unit in it is.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::mechanism::mechanisms;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use crate::server_end::foci::Focus;

/// What decides whether a client has a unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hold {
    /// Where it is.
    Near,
    /// Nothing: every client has it, once it has joined.
    Always,
    /// Where it is, but for the players it was made persistent for.
    PerPlayer,
    /// Where it is, but for the player whose character it is.
    Character(InstanceId),
}

/// A part's box.
#[derive(Clone, Copy, Debug)]
struct Extent {
    part: InstanceId,
    frame: CFrame,
    half: [f32; 3],
}

impl Extent {
    fn of(model: &DataModel, part: InstanceId) -> Option<Extent> {
        let read = model.read(part);
        Some(Extent {
            part,
            frame: read.cframe("CFrame")?,
            half: read
                .vector("Size")
                .unwrap_or_default()
                .map(|side| side / 2.0),
        })
    }

    /// How far it reaches from its middle along each axis of the world.
    fn reach(&self) -> [f32; 3] {
        self.frame.rotation.map(|row| {
            (0..3)
                .map(|axis| row[axis].abs() * self.half[axis])
                .sum::<f32>()
        })
    }

    /// The square of the distance from a point to the nearest point of the box.
    fn distance2(&self, point: [f32; 3]) -> f32 {
        let local = self.frame.point_to_object(point);
        let beyond = [0, 1, 2].map(|axis| (local[axis].abs() - self.half[axis]).max(0.0));
        beyond.iter().map(|by| by * by).sum()
    }
}

/// One unit.
#[derive(Debug)]
pub(crate) struct Unit {
    pub(crate) hold: Hold,
    /// The boxes of its parts, and the box of the world round them all.
    extents: Vec<Extent>,
    low: [f32; 3],
    high: [f32; 3],
    /// The parts it is under, and the models that come with their parts.
    pub(crate) above: Rc<[InstanceId]>,
    /// How many instances it is.
    pub(crate) weight: usize,
    /// Which set of units that move together it is of, if of any.
    pub(crate) group: Option<usize>,
}

impl Unit {
    fn new(hold: Hold, above: Rc<[InstanceId]>) -> Unit {
        Unit {
            hold,
            extents: Vec::new(),
            low: [0.0; 3],
            high: [0.0; 3],
            above,
            weight: 1,
            group: None,
        }
    }

    /// Works out where its parts are.
    fn measure(&mut self, model: &DataModel, parts: Vec<InstanceId>) {
        self.extents = parts
            .into_iter()
            .filter_map(|part| Extent::of(model, part))
            .collect();
        self.low = [f32::INFINITY; 3];
        self.high = [f32::NEG_INFINITY; 3];
        for extent in &self.extents {
            let reach = extent.reach();
            for (axis, reach) in reach.into_iter().enumerate() {
                let middle = extent.frame.position[axis];
                self.low[axis] = self.low[axis].min(middle - reach);
                self.high[axis] = self.high[axis].max(middle + reach);
            }
        }
    }

    /// The square of the distance from the nearest focus to the nearest point of
    /// its parts. Past the square `most` it may give too little, but no less than `most`.
    pub(crate) fn distance2(&self, foci: &[Focus], most: f32) -> f32 {
        let to = |focus: &Focus| {
            let (point, scale) = (focus.at, focus.scale * focus.scale);
            let round: f32 = (0..3)
                .map(|axis| {
                    let near = point[axis].clamp(self.low[axis], self.high[axis]);
                    (near - point[axis]).powi(2)
                })
                .sum();
            if round * scale > most {
                return round * scale;
            }
            let each = self.extents.iter().map(|extent| extent.distance2(point));
            each.fold(f32::INFINITY, f32::min) * scale
        };
        if self.extents.is_empty() {
            return f32::INFINITY;
        }
        foci.iter().map(to).fold(f32::INFINITY, f32::min)
    }

    /// Its parts.
    pub(crate) fn parts(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.extents.iter().map(|extent| extent.part)
    }
}

/// Every unit of a tree.
#[derive(Debug, Default)]
pub(crate) struct Units {
    /// Whether models of loose parts come and go with their parts.
    improved: bool,
    pub(crate) units: HashMap<InstanceId, Unit>,
    /// The unit each part of `Workspace` is of.
    of: HashMap<InstanceId, InstanceId>,
    /// The models that come with their parts, each with how many units are in it.
    models: HashMap<InstanceId, usize>,
    /// The characters of players, each with its player.
    characters: HashMap<InstanceId, InstanceId>,
    /// The units that move together.
    pub(crate) groups: Vec<Vec<InstanceId>>,
    /// Whether a joint or a constraint changed since the groups were found.
    joints_changed: bool,
    /// What became a unit, or no unit, or came to be under others since the last turn, and
    /// what became a model that comes with its parts, or none.
    pub(crate) touched: Vec<InstanceId>,
    /// This turn's work: the instances whose place in the tree changed, and the units
    /// whose parts moved.
    moved: HashSet<InstanceId>,
    shaken: HashSet<InstanceId>,
    people: bool,
}

/// The properties that say what a joint or a constraint holds.
const TIES: [&str; 7] = [
    "Part0",
    "Part1",
    "Attachment0",
    "Attachment1",
    "Enabled",
    "Anchored",
    "IsKinematic",
];

fn is_joint(model: &DataModel, id: InstanceId) -> bool {
    ["JointInstance", "WeldConstraint", "Constraint"]
        .iter()
        .any(|class| model.is_a(id, class) == Ok(true))
}

fn is_part(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, "BasePart") == Ok(true) && model.is_a(id, "Terrain") != Ok(true)
}

/// Whether the place's models come and go with their parts.
fn is_improved(model: &DataModel) -> bool {
    model
        .service("Workspace")
        .and_then(|workspace| model.read(workspace).item_name("ModelStreamingBehavior"))
        .as_deref()
        == Some("Improved")
}

impl Units {
    /// Every unit of a tree as it is.
    pub(crate) fn of(model: &DataModel) -> Units {
        let mut units = Units {
            improved: is_improved(model),
            joints_changed: true,
            ..Units::default()
        };
        units.find_characters(model);
        if let Some(workspace) = model.service("Workspace") {
            units.moved.insert(workspace);
        }
        units.settle(model);
        units
    }

    /// Whether an instance is one a client may be kept from by where it is.
    pub(crate) fn is_gate(&self, id: InstanceId) -> bool {
        self.units.contains_key(&id) || self.models.contains_key(&id)
    }

    /// Starts a turn.
    pub(crate) fn begin(&mut self) {
        self.touched.clear();
    }

    /// An instance went elsewhere in the tree, or was made or destroyed.
    pub(crate) fn parented(&mut self, model: &DataModel, id: InstanceId, from: Option<InstanceId>) {
        self.moved.insert(id);
        // A whole model it was in, or is in, may have other parts now.
        if let Some(from) = from {
            self.enclosing(model, from);
        }
        if let Ok(Some(parent)) = model.parent(id) {
            self.enclosing(model, parent);
        }
        if self.characters.contains_key(&id) {
            self.people = true;
        }
    }

    fn enclosing(&mut self, model: &DataModel, id: InstanceId) {
        let mut at = Some(id);
        while let Some(id) = at {
            let whole = |unit: &Unit| !(unit.hold == Hold::Near && is_part(model, id));
            if self.units.get(&id).is_some_and(whole) {
                self.moved.insert(id);
            }
            at = model.parent(id).ok().flatten();
        }
    }

    /// A property of an instance took another value.
    pub(crate) fn set(&mut self, model: &DataModel, id: InstanceId, property: &str) {
        match property {
            "CFrame" | "Size" => {
                if let Some(unit) = self.of.get(&id) {
                    self.shaken.insert(*unit);
                }
            }
            "ModelStreamingMode" => {
                self.moved.insert(id);
                self.enclosing(model, id);
            }
            "Character" => self.people = true,
            "ModelStreamingBehavior" if is_improved(model) != self.improved => {
                self.improved = !self.improved;
                self.moved.extend(model.service("Workspace"));
            }
            _ if TIES.contains(&property) => {
                self.joints_changed |= property == "Anchored" || is_joint(model, id);
            }
            _ => {}
        }
    }

    /// Finds which models are players' characters, and gives those that came to be one or
    /// no longer are.
    fn find_characters(&mut self, model: &DataModel) {
        let players = model
            .service("Players")
            .and_then(|players| model.children(players).ok())
            .unwrap_or_default();
        let now: HashMap<InstanceId, InstanceId> = players
            .into_iter()
            .filter_map(|player| Some((model.read(player).instance("Character")?, player)))
            .collect();
        for (character, player) in &now {
            if self.characters.get(character) != Some(player) {
                self.moved.insert(*character);
            }
        }
        let gone = self.characters.keys().filter(|old| !now.contains_key(old));
        self.moved.extend(gone.copied().collect::<Vec<_>>());
        self.characters = now;
    }

    /// Ends a turn's reading of the journal: brings the units up to date.
    pub(crate) fn settle(&mut self, model: &DataModel) {
        if std::mem::take(&mut self.people) {
            self.find_characters(model);
        }
        let moved = std::mem::take(&mut self.moved);
        let workspace = model.service("Workspace");
        for id in &moved {
            if model.is_destroyed(*id) != Ok(false) {
                self.drop_unit(*id);
                self.of.remove(id);
                continue;
            }
            // What is above it, from the bottom up. Under something that is looked at anew,
            // it is looked at with that.
            let mut path = Vec::new();
            let mut at = *id;
            while let Ok(Some(parent)) = model.parent(at) {
                path.push(parent);
                at = parent;
            }
            if path.iter().any(|above| moved.contains(above)) {
                continue;
            }
            let within = Some(*id) == workspace || path.iter().any(|at| Some(*at) == workspace);
            let subtree = || {
                let under = model.descendants(*id).unwrap_or_default();
                std::iter::once(*id).chain(under)
            };
            for id in subtree() {
                self.drop_unit(id);
                self.of.remove(&id);
            }
            if !within {
                continue;
            }
            // Not for what is inside a whole model: that is looked at anew itself.
            let mut above = Vec::new();
            let mut inside = false;
            for id in path.iter().rev() {
                inside |= self.is_whole(model, *id);
                if is_part(model, *id) || self.comes_with_parts(model, *id) {
                    above.push(*id);
                }
            }
            if !inside {
                self.walk(model, *id, above.into());
            }
        }
        for id in std::mem::take(&mut self.shaken) {
            if let Some(unit) = self.units.get_mut(&id) {
                let parts = unit.parts().collect();
                unit.measure(model, parts);
            }
        }
    }

    /// How a model streams that is one unit; `None` for any other instance.
    fn hold_of(&self, model: &DataModel, id: InstanceId) -> Option<Hold> {
        if model.is_a(id, "Model") != Ok(true) || model.is_a(id, "WorldRoot") == Ok(true) {
            return None;
        }
        match model.read(id).item_name("ModelStreamingMode").as_deref() {
            Some("Persistent") => return Some(Hold::Always),
            Some("PersistentPerPlayer") => return Some(Hold::PerPlayer),
            _ => {}
        }
        if let Some(player) = self.characters.get(&id) {
            return Some(Hold::Character(*player));
        }
        let mode = model.read(id).item_name("ModelStreamingMode");
        (mode.as_deref() == Some("Atomic")).then_some(Hold::Near)
    }

    fn is_whole(&self, model: &DataModel, id: InstanceId) -> bool {
        self.hold_of(model, id).is_some()
    }

    fn comes_with_parts(&self, model: &DataModel, id: InstanceId) -> bool {
        self.improved
            && model.is_a(id, "Model") == Ok(true)
            && model.is_a(id, "WorldRoot") != Ok(true)
    }

    /// Finds the units at an instance and under it.
    fn walk(&mut self, model: &DataModel, top: InstanceId, above: Rc<[InstanceId]>) {
        // Each with what it is under, and the unit it is a piece of.
        let mut stack = vec![(top, above, None::<InstanceId>)];
        while let Some((id, above, mut piece_of)) = stack.pop() {
            if let Some(hold) = self.hold_of(model, id) {
                self.add_whole(model, id, hold, above);
                continue;
            }
            let mut below = Rc::clone(&above);
            if is_part(model, id) {
                let mut unit = Unit::new(Hold::Near, Rc::clone(&above));
                unit.measure(model, vec![id]);
                self.of.insert(id, id);
                self.add_unit(id, unit);
                piece_of = Some(id);
                below = above.iter().copied().chain([id]).collect();
            } else {
                self.joints_changed |= is_joint(model, id);
                if let Some(unit) = piece_of.and_then(|unit| self.units.get_mut(&unit)) {
                    unit.weight += 1;
                }
                if self.comes_with_parts(model, id) {
                    below = above.iter().copied().chain([id]).collect();
                }
            }
            for child in model.children(id).unwrap_or_default() {
                stack.push((child, Rc::clone(&below), piece_of));
            }
        }
    }

    fn add_whole(
        &mut self,
        model: &DataModel,
        id: InstanceId,
        hold: Hold,
        above: Rc<[InstanceId]>,
    ) {
        let under = model.descendants(id).unwrap_or_default();
        let mut unit = Unit::new(hold, above);
        unit.weight += under.len();
        let mut parts = Vec::new();
        for inner in under {
            if is_part(model, inner) {
                parts.push(inner);
                self.of.insert(inner, id);
            } else {
                self.joints_changed |= is_joint(model, inner);
                // One that is always there is there only with what it is in.
                if self.hold_of(model, inner) == Some(Hold::Always) {
                    unit.hold = Hold::Always;
                }
            }
        }
        if parts.is_empty() && !matches!(hold, Hold::Character(_)) {
            // Nowhere, so every client has it.
            unit.hold = Hold::Always;
        }
        unit.measure(model, parts);
        self.add_unit(id, unit);
    }

    fn add_unit(&mut self, id: InstanceId, unit: Unit) {
        for model in unit.above.iter() {
            if self.units.contains_key(model) {
                continue;
            }
            let count = self.models.entry(*model).or_insert(0);
            *count += 1;
            if *count == 1 {
                self.touched.push(*model);
            }
        }
        self.units.insert(id, unit);
        self.touched.push(id);
    }

    fn drop_unit(&mut self, id: InstanceId) {
        let Some(unit) = self.units.remove(&id) else {
            return;
        };
        self.touched.push(id);
        for model in unit.above.iter() {
            if let Some(count) = self.models.get_mut(model) {
                *count -= 1;
                if *count == 0 {
                    self.models.remove(model);
                    self.touched.push(*model);
                }
            }
        }
    }

    /// Finds the units that move together, if a joint or a constraint changed: the parts of
    /// one mechanism that is free to move, which a client has all of or none.
    pub(crate) fn join(&mut self, model: &DataModel) {
        if !std::mem::take(&mut self.joints_changed) {
            return;
        }
        for unit in self.units.values_mut() {
            unit.group = None;
        }
        self.groups.clear();
        for mechanism in mechanisms(model) {
            if mechanism.anchored {
                continue;
            }
            let mut units: Vec<InstanceId> = Vec::new();
            for part in mechanism.assemblies.iter().flatten() {
                if let Some(unit) = self.of.get(part).filter(|unit| !units.contains(unit)) {
                    units.push(*unit);
                }
            }
            if units.len() < 2 {
                continue;
            }
            for unit in &units {
                if let Some(unit) = self.units.get_mut(unit) {
                    unit.group = Some(self.groups.len());
                }
            }
            self.groups.push(units);
        }
    }
}
