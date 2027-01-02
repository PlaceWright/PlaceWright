//! What is done to several things at once: made, copied, put down on what is under the
//! pointer, put in a model and taken out of one, and turned. The menus and the view's tools
//! are made of these, and so may a plugin's be.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use egui::Pos2;
use placewright_core::model::{bounding_box, pivot};
use placewright_core::value::vector::{add, dot, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::commands::{may_leave, Edit};
use crate::document::Document;
use crate::handles::{across, snap, turn, turned_about};
use crate::pick::{self, Ray};
use crate::state::State;

/// How far ahead of the camera a thing is put where there is nothing to put it on, in studs.
const AHEAD: f32 = 24.0;

/// What was copied, in a tree of its own, so that it is as it was whatever is done to the
/// place since, and can go into another.
pub struct Clipboard {
    model: DataModel,
    /// Each copy, and what it was copied from was in.
    all: Vec<(InstanceId, Option<InstanceId>)>,
    /// The place it was copied from.
    place: u64,
}

/// What of some instances can be moved about in the world: the parts and models, and of what
/// has no place of its own, such as a folder, those in it.
pub fn movable(model: &DataModel, ids: &[InstanceId]) -> Vec<InstanceId> {
    let mut found = Vec::new();
    let mut waiting: Vec<InstanceId> = ids.iter().rev().copied().collect();
    while let Some(id) = waiting.pop() {
        if !may_leave(model, id) {
            continue;
        }
        match model.is_a(id, "PVInstance") == Ok(true) && model.is_a(id, "Camera") != Ok(true) {
            true => found.push(id),
            false => waiting.extend(model.children(id).unwrap_or_default().into_iter().rev()),
        }
    }
    found
}

/// The corners of the boxes of every part that some instances are and hold.
fn corners(model: &DataModel, ids: &[InstanceId]) -> Vec<[f32; 3]> {
    let parts = ids
        .iter()
        .flat_map(|id| crate::selection::parts_of(model, *id));
    let boxes = parts.filter_map(|part| pick::part_bounds(model, part));
    // Every corner is an end of one of these four edges.
    boxes
        .flat_map(|round| {
            let edges = round.edges();
            [edges[0], edges[1], edges[2], edges[3]]
        })
        .flatten()
        .collect()
}

/// Things that are moved as one: where they were, and how far they reach.
pub struct Group {
    /// Each with its pivot before anything was done.
    pub all: Vec<(InstanceId, CFrame)>,
    /// Every part that is moved, which is not in its own way.
    pub parts: HashSet<InstanceId>,
    /// The middle of the box round them.
    pub middle: [f32; 3],
    /// How far that reaches from its middle.
    pub half: [f32; 3],
    corners: Vec<[f32; 3]>,
}

impl Group {
    pub fn of(model: &DataModel, ids: &[InstanceId]) -> Option<Group> {
        let all = movable(model, ids);
        if all.is_empty() {
            return None;
        }
        let corners = corners(model, &all);
        let ends = [0, 1, 2].map(|axis| {
            let along = corners.iter().map(|corner| corner[axis]);
            let least = along.clone().fold(f32::MAX, f32::min);
            [least, along.fold(f32::MIN, f32::max)]
        });
        let (middle, half) = match corners.is_empty() {
            true => (pivot(model, all[0]).position, [0.0; 3]),
            false => (
                ends.map(|[least, most]| (least + most) / 2.0),
                ends.map(|[least, most]| (most - least) / 2.0),
            ),
        };
        let parts = all
            .iter()
            .flat_map(|id| crate::selection::parts_of(model, *id));
        Some(Group {
            parts: parts.collect(),
            all: all.iter().map(|id| (*id, pivot(model, *id))).collect(),
            middle,
            half,
            corners,
        })
    }

    /// How far they reach from their middle against a way, which is how far from a surface
    /// that faces it the middle is when they rest there.
    pub fn reach(&self, way: [f32; 3]) -> f32 {
        let along = self
            .corners
            .iter()
            .map(|corner| dot(sub(self.middle, *corner), way));
        along.fold(0.0, f32::max)
    }

    /// Moves all of them by as much from where they were.
    pub fn move_by(&self, edit: &mut Edit<'_>, by: [f32; 3]) -> Result<(), String> {
        for (id, was) in &self.all {
            let to = CFrame {
                position: add(was.position, by),
                ..*was
            };
            edit.pivot_to(*id, to)?;
        }
        Ok(())
    }

    /// Turns all of them about a point from how they were.
    pub fn turn_by(&self, edit: &mut Edit<'_>, about: [f32; 3], by: &CFrame) -> Result<(), String> {
        for (id, was) in &self.all {
            edit.pivot_to(*id, turned_about(*was, about, by))?;
        }
        Ok(())
    }

    /// Where the middle goes for them to rest on a surface. Across it they go in whole steps
    /// from `from`.
    pub fn resting(&self, on: [f32; 3], faces: [f32; 3], from: [f32; 3], step: f32) -> [f32; 3] {
        let up = add(
            from,
            scale(faces, dot(sub(on, from), faces) + self.reach(faces)),
        );
        let away = sub(on, from);
        across(faces).iter().fold(up, |at, way| {
            add(at, scale(*way, snap(dot(away, *way), step)))
        })
    }
}

/// For each property of a copy that names an instance that was copied with it, by another's
/// copy: whose it is, which one, and the copy it is to name.
fn joined(
    model: &DataModel,
    copies: &HashMap<InstanceId, InstanceId>,
) -> Vec<(InstanceId, Rc<str>, InstanceId)> {
    let mut found = Vec::new();
    for (original, copy) in copies {
        for (name, value) in model.properties(*original).into_iter().flatten() {
            if let Value::Instance(Some(to)) = value {
                if let Some(to) = copies.get(to) {
                    found.push((*copy, name.into(), *to));
                }
            }
        }
    }
    found
}

/// Writes down which copy is of which, of two trees. With `some`, what may not be copied was
/// left out of the second.
fn pair(
    (from, original): (&DataModel, InstanceId),
    (to, copy): (&DataModel, InstanceId),
    some: bool,
    copies: &mut HashMap<InstanceId, InstanceId>,
) {
    copies.insert(original, copy);
    let originals = from.children(original).unwrap_or_default();
    let kept = originals
        .into_iter()
        .filter(|id| !some || may_copy(from, *id));
    for (original, copy) in kept.zip(to.children(copy).unwrap_or_default()) {
        pair((from, original), (to, copy), some, copies);
    }
}

fn may_copy(model: &DataModel, id: InstanceId) -> bool {
    model.get(id, "Archivable") != Ok(Value::Bool(false))
}

impl State {
    /// The steps things are moved in, in studs, and turned in, in degrees. None while that is
    /// switched off, or `other` than it is set.
    pub fn steps(&self, other: bool) -> [f32; 2] {
        match self.preferences.snap != other {
            true => [self.preferences.move_step, self.preferences.turn_step],
            false => [0.0; 2],
        }
    }

    /// Where a thing is put down: what the pointer is at in the view, or else the middle of
    /// the view.
    fn aim(&self) -> Option<Ray> {
        let shown = self.shown.as_ref()?;
        let at: Pos2 = self.aimed.unwrap_or_else(|| shown.rect.center());
        shown.ray(at)
    }

    fn selected_new(&mut self, made: Option<Vec<InstanceId>>) {
        if let Some(made) = made {
            self.selection.set(made);
            self.reveal_selected();
        }
    }

    /// Makes one of a class: what has a place in the world on what is aimed at, and anything
    /// else in what is selected.
    pub fn insert(&mut self, class: &str, shape: Option<&str>) {
        self.insert_into(None, class, shape);
    }

    /// The same, in this one if it is said.
    pub fn insert_into(&mut self, into: Option<InstanceId>, class: &str, shape: Option<&str>) {
        let Some(document) = &self.document else {
            return;
        };
        let model = document.model();
        let in_world = model.class_db().is_a(class, "PVInstance");
        let world = model.service("Workspace");
        let selected = self.selection.last().filter(|_| !in_world);
        let Some(parent) = into.or(selected).or(world) else {
            return;
        };
        if !self.begin(&format!("Insert {class}")) {
            return;
        }
        let made = self.edit("Insert", |edit| {
            let id = edit.create(class)?;
            if class == "Part" {
                // As Studio makes one, which is not as a script does.
                edit.set(id, "Size", Value::Vector3([4.0, 1.0, 2.0]))?;
            }
            if edit.model().is_a(id, "BasePart") == Ok(true) {
                for side in ["TopSurface", "BottomSurface"] {
                    edit.set(id, side, Value::enum_item("SurfaceType", 0))?;
                }
            }
            if let Some(shape) = shape {
                let item = edit.model().class_db().enum_item("PartType", shape);
                let value = item.ok_or("no such shape")?.value;
                edit.set(id, "Shape", Value::enum_item("PartType", value))?;
                if shape != "Block" {
                    edit.set(id, "Size", Value::Vector3([4.0; 3]))?;
                }
            }
            edit.set_parent(id, parent)?;
            Ok(vec![id])
        });
        self.land(made.as_deref());
        self.finish();
        self.selected_new(made);
    }

    /// Rests what was put in the place on what is aimed at.
    fn land(&mut self, ids: Option<&[InstanceId]>) {
        let Some(ids) = ids.filter(|ids| !ids.is_empty()) else {
            return;
        };
        let Some(document) = &self.document else {
            return;
        };
        let Some((group, ray)) = Group::of(document.model(), ids).zip(self.aim()) else {
            return;
        };
        let passes = |id: InstanceId| group.parts.contains(&id);
        let [step, _] = self.steps(false);
        let to = match pick::first_at(document.model(), &self.surfaces, ray, &passes) {
            // In steps from the middle of the world, so that what is put down twice is in line.
            Some(hit) => group.resting(hit.at, hit.faces, [0.0; 3], step),
            None => pick::ahead(ray, AHEAD).map(|side| snap(side, step)),
        };
        self.edit("Insert", |edit| group.move_by(edit, sub(to, group.middle)));
    }

    /// Copies what is selected, to be pasted here or in another place. Returns the names of
    /// what was copied.
    pub fn copy_selected(&mut self) -> Option<String> {
        let ids = self.outermost_selected();
        let document = self.document.as_ref()?;
        let model = document.model();
        let mut held = DataModel::new(Rc::clone(model.class_db()));
        let (mut all, mut copies, mut names) = (Vec::new(), HashMap::new(), Vec::new());
        for id in ids.into_iter().filter(|id| may_leave(model, *id)) {
            if !may_copy(model, id) {
                continue;
            }
            let Ok(copy) = held.copy_from(model, id) else {
                continue;
            };
            pair((model, id), (&held, copy), false, &mut copies);
            all.push((copy, model.parent(id).ok().flatten()));
            names.extend(model.name(id).ok().map(|name| name.to_string()));
        }
        if all.is_empty() {
            return None;
        }
        for (id, property, to) in joined(model, &copies) {
            let _ = held.put_back(id, &property, Some(to.into()));
        }
        // What may not be copied went along with what it is in.
        for (original, copy) in &copies {
            if !may_copy(model, *original) {
                let _ = held.destroy(*copy);
            }
        }
        self.clipboard = Some(Clipboard {
            model: held,
            all,
            place: document.serial(),
        });
        Some(names.join("\n"))
    }

    /// Puts what was copied in the place: on what is aimed at, or with `into` where it was in
    /// the world and in what is selected.
    pub fn paste(&mut self, into: bool) {
        let (Some(clipboard), Some(document)) = (self.clipboard.take(), &self.document) else {
            return;
        };
        let model = document.model();
        let Some(world) = model.service("Workspace") else {
            return;
        };
        let selected = self.selection.last().filter(|_| into);
        let same = clipboard.place == document.serial();
        let there = |id: &InstanceId| model.is_descendant_of(*id, model.root()) == Ok(true);
        let parent = |copy: InstanceId, was: Option<InstanceId>| {
            let in_world = clipboard.model.is_a(copy, "PVInstance") == Ok(true);
            let was = was.filter(|id| same && !in_world && there(id));
            selected.or(was).unwrap_or(world)
        };
        let parents: Vec<_> = clipboard
            .all
            .iter()
            .map(|(copy, was)| (*copy, parent(*copy, *was)))
            .collect();
        if !self.begin("Paste") {
            self.clipboard = Some(clipboard);
            return;
        }
        let held = &clipboard.model;
        let made = self.edit("Paste", |edit| {
            let (mut made, mut copies) = (Vec::new(), HashMap::new());
            for (id, parent) in &parents {
                let copy = edit.copy_from(held, *id)?;
                pair((held, *id), (edit.model(), copy), false, &mut copies);
                edit.set_parent(copy, *parent)?;
                made.push(copy);
            }
            edit.join(joined(held, &copies))?;
            Ok(made)
        });
        self.clipboard = Some(clipboard);
        if !into {
            self.land(made.as_deref());
        }
        self.finish();
        self.selected_new(made);
    }

    /// Copies what is selected beside itself, where it is.
    pub fn duplicate_selected(&mut self) {
        let ids = self.outermost_selected();
        let made = self.edit("Duplicate", |edit| {
            let (mut made, mut copies) = (Vec::new(), HashMap::new());
            for id in ids {
                let parent = edit.model().parent(id).ok().flatten();
                let (Some(copy), Some(parent)) = (edit.copy(id)?, parent) else {
                    continue;
                };
                pair((edit.model(), id), (edit.model(), copy), true, &mut copies);
                edit.set_parent(copy, parent)?;
                made.push(copy);
            }
            let joined = joined(edit.model(), &copies);
            edit.join(joined)?;
            Ok(made)
        });
        self.selected_new(made);
    }

    /// Puts what is selected in a new model or folder, where the last of it was.
    pub fn group_selected(&mut self, class: &str) {
        let ids = self.outermost_selected();
        let Some(last) = ids.last().copied() else {
            return;
        };
        let made = self.edit("Group", |edit| {
            let parent = edit.model().parent(last).ok().flatten();
            let parent = parent.ok_or("it is in nothing")?;
            let group = edit.create(class)?;
            edit.set_parent(group, parent)?;
            for id in &ids {
                edit.set_parent(*id, group)?;
            }
            Ok(vec![group])
        });
        self.selected_new(made);
    }

    /// Takes what is in each selected model and folder out of it, and that away.
    pub fn ungroup_selected(&mut self) {
        let ids = self.selection.ids().to_vec();
        let freed = self.edit("Ungroup", |edit| {
            let mut freed = Vec::new();
            for id in ids {
                if !is_group(edit.model(), id) {
                    continue;
                }
                let model = edit.model();
                let parent = model.parent(id).ok().flatten().ok_or("it is in nothing")?;
                let at = model.place_among(id).ok().flatten().unwrap_or(0);
                let children = model.children(id).unwrap_or_default();
                for (n, child) in children.iter().enumerate() {
                    edit.set_parent(*child, parent)?;
                    edit.put_among(*child, at + n)?;
                }
                freed.extend(children);
                edit.remove(id)?;
            }
            Ok(freed)
        });
        self.selected_new(freed);
    }

    /// Switches a property of every part that is selected on, or off if it is on for all.
    pub fn switch_selected(&mut self, property: &str) {
        let Some(document) = &self.document else {
            return;
        };
        let model = document.model();
        let ids = self.selection.ids().iter();
        let parts: Vec<_> = ids
            .flat_map(|id| crate::selection::parts_of(model, *id))
            .filter(|id| model.is_a(*id, "Terrain") != Ok(true))
            .collect();
        let on = Value::Bool(true);
        let all = parts
            .iter()
            .all(|id| model.get(*id, property) == Ok(on.clone()));
        self.edit(&format!("Change {property}"), |edit| {
            for id in &parts {
                edit.set(*id, property, Value::Bool(!all))?;
            }
            Ok(())
        });
    }

    /// Turns what is selected a quarter of a turn about a way through its middle.
    pub fn turn_selected(&mut self, axis: [f32; 3]) {
        let model = self.document.as_ref().map(Document::model);
        let Some(group) = model.and_then(|model| Group::of(model, self.selection.ids())) else {
            return;
        };
        let by = turn(axis, 90.0);
        self.edit("Turn", |edit| group.turn_by(edit, group.middle, &by));
    }

    /// Selects all that is in the world, but for the terrain and the camera.
    pub fn select_all(&mut self) {
        let Some(model) = self.document.as_ref().map(Document::model) else {
            return;
        };
        let world = model.service("Workspace");
        let all = world.and_then(|world| model.children(world).ok());
        let all = all
            .into_iter()
            .flatten()
            .filter(|id| may_leave(model, *id) && model.is_a(*id, "Camera") != Ok(true));
        let all: Vec<_> = all.collect();
        self.selection.set(all);
    }
}

/// Whether an instance is there to hold others, and can be taken from round them.
pub fn is_group(model: &DataModel, id: InstanceId) -> bool {
    let is = |class: &str| model.class_name(id).is_ok_and(|own| &*own == class);
    (is("Model") || is("Folder")) && may_leave(model, id)
}

/// The box round a model or a part, turned as its pivot is.
pub fn own_box(model: &DataModel, id: InstanceId) -> (CFrame, [f32; 3]) {
    match pick::part_bounds(model, id) {
        Some(round) => (round.at, round.size),
        None => bounding_box(model, id),
    }
}
