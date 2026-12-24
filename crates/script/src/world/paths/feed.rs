//! What the search for ways is told of the tree: the parts that are solid, what modifiers
//! say of them, and where something changed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use placewright_core::constraint::world_frame;
use placewright_core::value::CFrame;
use placewright_core::world::{Faces, PartWorld};
use placewright_core::{DataModel, Follower, InstanceId, TreeChange};
use placewright_path::{Builder, Climb, Frame, Link, Region, Source, World, TILE};

use super::ground::Ground;

/// Further than anything is, in studs.
const FAR: f32 = 1.0e7;

/// How far a part may stir and be taken to be where it was, in studs.
const STIR: f32 = 0.05;

/// The properties of a part that say nothing of where one can walk.
const IDLE: [&str; 14] = [
    "AssemblyLinearVelocity",
    "AssemblyAngularVelocity",
    "Velocity",
    "RotVelocity",
    "Transparency",
    "LocalTransparencyModifier",
    "Color",
    "Color3uint8",
    "CanTouch",
    "CanQuery",
    "CastShadow",
    "Reflectance",
    "Name",
    "Attributes",
];

/// Two corners along the ground of a place where something changed.
pub(super) type Place = ([f32; 2], [f32; 2]);

/// A part as it was last handed over.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    cframe: CFrame,
    size: [f32; 3],
}

impl Part {
    fn read(model: &DataModel, id: InstanceId) -> Option<Part> {
        let of = model.read(id);
        Some(Part {
            cframe: of.cframe("CFrame")?,
            size: of.vector("Size")?,
        })
    }

    fn frame(&self) -> Frame {
        let turn = &self.cframe.rotation;
        Frame {
            position: self.cframe.position,
            axes: [0, 1, 2].map(|axis| [0, 1, 2].map(|n| turn[n][axis])),
        }
    }

    fn place(&self) -> Place {
        let half = |n: usize| {
            let turn = &self.cframe.rotation[n];
            (0..3)
                .map(|axis| turn[axis].abs() * self.size[axis])
                .sum::<f32>()
                / 2.0
        };
        let at = self.cframe.position;
        let ends = |way: f32| [0, 2].map(|n| at[n] + half(n) * way);
        (ends(-1.0), ends(1.0))
    }

    /// Whether it is where another was, or nearly.
    fn is_like(&self, other: &Part) -> bool {
        let long = self.size.iter().copied().fold(0.0, f32::max);
        let moved =
            (0..3).all(|n| (self.cframe.position[n] - other.cframe.position[n]).abs() <= STIR);
        let turned = self.cframe.rotation.iter().flatten();
        let mut turned = turned.zip(other.cframe.rotation.iter().flatten());
        self.size == other.size && moved && turned.all(|(a, b)| (a - b).abs() * long <= STIR)
    }
}

/// What a `PathfindingModifier` says of the part it is in.
#[derive(Clone, Debug, PartialEq)]
struct Mark {
    label: Option<Rc<str>>,
    passes: bool,
    part: Part,
    collides: bool,
}

/// The tree as searches are told of it.
#[derive(Default)]
pub(super) struct Feed {
    follower: Option<Follower>,
    /// The parts handed over, and where they were then.
    parts: HashMap<InstanceId, Part>,
    marks: BTreeMap<InstanceId, Mark>,
    /// The models that are characters: what has a `Humanoid`.
    characters: HashSet<InstanceId>,
    ground: Ground,
    given: u64,
}

fn is_in_workspace(model: &DataModel, id: InstanceId) -> bool {
    let workspace = model.service("Workspace");
    workspace.is_some_and(|workspace| model.is_descendant_of(id, workspace) == Ok(true))
}

impl Feed {
    /// Whether it keeps up with the tree.
    pub(super) fn is_following(&self) -> bool {
        self.follower.is_some()
    }

    /// Lets go of the tree.
    pub(super) fn stop(&mut self, model: &DataModel) {
        if let Some(follower) = self.follower {
            model.unfollow(follower);
        }
        *self = Feed::default();
    }

    /// Tells the world what changed in the tree since the last time, and returns where.
    /// `None` if it may be anywhere.
    pub(super) fn refresh(
        &mut self,
        model: &DataModel,
        host: &dyn PartWorld,
        world: &mut World,
    ) -> Option<Vec<Place>> {
        let changes = match self.follower {
            Some(follower) => model.changes_for(follower),
            None => {
                self.follower = Some(model.follow());
                None
            }
        };
        let given = std::mem::replace(&mut self.given, host.shapes_given());
        let mut places: Vec<Place> = Vec::new();
        self.ground
            .refresh(model, |low, high| places.push((low, high)));
        let characters = self.follow_characters(model);
        self.follow_marks(model, &mut places);
        let changes = changes.filter(|_| given == self.given);
        let Some(changes) = changes else {
            self.parts.clear();
            world.clear();
            return None;
        };
        // Whether more than its place changed.
        let mut changed: BTreeMap<InstanceId, bool> = BTreeMap::new();
        for change in changes {
            match change {
                TreeChange::Property { id, property } => {
                    if !IDLE.contains(&&*property) {
                        *changed.entry(id).or_default() |= &*property != "CFrame";
                    }
                }
                TreeChange::Parent { id, .. } => {
                    changed.insert(id, true);
                    for below in model.descendants(id).unwrap_or_default() {
                        changed.insert(below, true);
                    }
                }
            }
        }
        for model_of in characters {
            for below in model.descendants(model_of).unwrap_or_default() {
                changed.insert(below, true);
            }
        }
        for (id, wholly) in changed {
            let old = self.parts.get(&id).copied();
            let new = self.solid(model, id);
            let alike = match (&old, &new) {
                (None, None) => true,
                (Some(old), Some(new)) => !wholly && new.is_like(old),
                _ => false,
            };
            if !alike {
                self.parts.remove(&id);
                places.extend(old.iter().chain(&new).map(Part::place));
            }
        }
        for (low, high) in &places {
            world.changed(*low, *high);
        }
        Some(places)
    }

    /// A part as it is now, if it is in the way of anyone.
    fn solid(&self, model: &DataModel, id: InstanceId) -> Option<Part> {
        let of = model.read(id);
        let solid = of.is("BasePart")
            && !of.is("Terrain")
            && of.flag("CanCollide", true)
            && is_in_workspace(model, id)
            && !self.is_of_character(model, id);
        solid.then(|| Part::read(model, id)).flatten()
    }

    fn is_of_character(&self, model: &DataModel, id: InstanceId) -> bool {
        let mut above = model.parent(id).ok().flatten();
        while let Some(one) = above {
            if self.characters.contains(&one) {
                return true;
            }
            above = model.parent(one).ok().flatten();
        }
        false
    }

    /// Finds the characters, and returns the models that became one or are one no more.
    fn follow_characters(&mut self, model: &DataModel) -> Vec<InstanceId> {
        let workspace = model.service("Workspace");
        let humanoids = model.instances_of("Humanoid");
        let now: HashSet<InstanceId> = humanoids
            .filter_map(|humanoid| model.parent(humanoid).ok().flatten())
            .filter(|parent| Some(*parent) != workspace)
            .collect();
        if now == self.characters {
            return Vec::new();
        }
        let before = std::mem::replace(&mut self.characters, now);
        before
            .symmetric_difference(&self.characters)
            .copied()
            .filter(|id| model.contains(*id))
            .collect()
    }

    fn follow_marks(&mut self, model: &DataModel, places: &mut Vec<Place>) {
        let mut now = BTreeMap::new();
        for modifier in model.instances_of("PathfindingModifier") {
            let Some(part) = model.parent(modifier).ok().flatten() else {
                continue;
            };
            let on = model.read(part);
            if !on.is("BasePart") || !is_in_workspace(model, part) {
                continue;
            }
            let Some(at) = Part::read(model, part) else {
                continue;
            };
            let of = model.read(modifier);
            let mark = now.entry(part).or_insert(Mark {
                label: None,
                passes: false,
                part: at,
                collides: on.flag("CanCollide", true),
            });
            let label = of.text("Label").filter(|label| !label.is_empty());
            mark.label = mark.label.take().or(label);
            mark.passes |= of.flag("PassThrough", false);
        }
        if now == self.marks {
            return;
        }
        for (id, mark) in &now {
            if self.marks.get(id) != Some(mark) {
                places.push(mark.part.place());
            }
        }
        for (id, mark) in &self.marks {
            if now.get(id) != Some(mark) {
                places.push(mark.part.place());
            }
        }
        self.marks = now;
    }

    /// What a search asks of while it goes.
    pub(super) fn source<'a>(
        &'a mut self,
        model: &'a DataModel,
        host: &'a dyn PartWorld,
    ) -> impl Source + 'a {
        Asked {
            feed: self,
            model,
            host,
        }
    }
}

/// The game's own links, those that lead somewhere.
pub(super) fn links(model: &DataModel) -> Rc<[Link]> {
    let links = model.instances_of("PathfindingLink");
    links
        .filter(|link| is_in_workspace(model, *link))
        .filter_map(|link| {
            let of = model.read(link);
            let end = |name: &str| {
                let attachment = of.instance_of(name, "Attachment")?;
                let placed = is_in_workspace(model, attachment);
                placed.then(|| world_frame(model, attachment).position)
            };
            Some(Link {
                from: end("Attachment0")?,
                to: end("Attachment1")?,
                label: of.text("Label").unwrap_or_default(),
                both_ways: of.flag("IsBidirectional", true),
            })
        })
        .collect()
}

/// Every truss that can be climbed.
pub(super) fn climbs(model: &DataModel) -> Rc<[Climb]> {
    let trusses = model.instances_of("TrussPart");
    let trusses = trusses.filter(|truss| {
        model.read(*truss).flag("CanCollide", true) && is_in_workspace(model, *truss)
    });
    let climbs = trusses.filter_map(|truss| {
        let part = Part::read(model, truss)?;
        Some(Climb::new(&part.frame(), part.size))
    });
    Climb::stack(climbs.collect()).into()
}

struct Asked<'a> {
    feed: &'a mut Feed,
    model: &'a DataModel,
    host: &'a dyn PartWorld,
}

impl Source for Asked<'_> {
    fn gather(&mut self, into: &mut Builder<'_>) -> u32 {
        let (low, high) = into.bounds();
        let mut last: Option<(InstanceId, Option<u16>)> = None;
        let mut work = 0;
        let mut each = |id: InstanceId, faces: Faces<'_>| {
            work += 1;
            let area = match last {
                Some((part, area)) if part == id => area,
                _ => {
                    let mark = self.feed.marks.get(&id);
                    let passes = mark.is_some_and(|mark| mark.passes);
                    let solid = Part::read(self.model, id)
                        .filter(|_| !self.feed.is_of_character(self.model, id));
                    if let Some(part) = solid {
                        self.feed.parts.insert(id, part);
                    }
                    (solid.is_some() && !passes).then(|| {
                        let material = self.model.read(id).item_name("Material");
                        let label = mark.and_then(|mark| mark.label.clone());
                        let label = label.as_slice();
                        into.areas
                            .number(material.as_deref().unwrap_or("Plastic"), label)
                    })
                }
            };
            last = Some((id, area));
            let Some(area) = area else {
                return;
            };
            match faces {
                Faces::Box(cframe, size) => {
                    let part = Part {
                        cframe: *cframe,
                        size,
                    };
                    into.block(&part.frame(), size, area);
                }
                Faces::Hull(triangles) => into.hull(triangles.iter().copied(), area),
            }
        };
        let (from, to) = ([low[0], -FAR, low[1]], [high[0], FAR, high[1]]);
        self.host.solids_between(self.model, from, to, &mut each);
        for mark in self.feed.marks.values() {
            let (least, most) = mark.part.place();
            // What is passed through is passed half a stud round it too.
            let near = (0..2).all(|n| least[n] - 1.0 < high[n] && most[n] + 1.0 > low[n]);
            if !mark.collides && near && (mark.passes || mark.label.is_some()) {
                into.region(Region {
                    frame: mark.part.frame(),
                    size: mark.part.size,
                    label: mark.label.clone(),
                    passes: mark.passes,
                });
            }
        }
        let tile = low.map(|n| (n / TILE as f32).round() as i32);
        work + self.feed.ground.gather(tile, into)
    }
}
