//! What is seen between two steps. The world steps 60 times a second and a display draws
//! more often, so whatever moved in the client's last step is shown part of the way
//! through it, whoever moved it: physics, a script, a tween, an animation, a weld.
//!
//! What another side simulates has its place in every frame from that side's word, and
//! what is joined to it goes with it there and then. An anchored part that the server
//! moves is where its word puts it at once, for scripts and the simulation, and is seen
//! to go there over the next step, as if that had moved it: so what stands on it, which
//! that step moves, is seen to stand on it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use placewright_core::placed::Moved;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_simulation::World;

use crate::Client;

/// What moved further than this in one step, in studs, was put somewhere
/// and did not travel: it is shown where it is.
pub(crate) const FURTHEST_STEP: f32 = 20.0;

/// How near two places are that rounding alone sets apart, in studs and in the parts of
/// a rotation.
const ROUNDING: f32 = 1e-4;

/// How near, in studs, a thing went to where a jump of something else would have put it,
/// if it jumped with that.
const JUMPED_WITH: f32 = 0.05;

/// The most jumps of one step that others are compared with.
const MOST_JUMPS: usize = 32;

/// Something that the last step moved, or that is joined to what it moved.
struct Way {
    id: InstanceId,
    property: Rc<str>,
    /// Which one before it holds it: its places are then as that one sees them.
    by: Option<usize>,
    was: CFrame,
    put: CFrame,
}

/// Something shown elsewhere than it is.
struct Shown {
    id: InstanceId,
    property: Rc<str>,
    at: CFrame,
    shown: CFrame,
    /// Its way, unless it is only welded to something that has one.
    way: Option<usize>,
}

/// The last step, for showing.
#[derive(Default)]
pub(crate) struct Between {
    ways: Vec<Way>,
    /// Where each part that the server's word has moved since the last step was then.
    told: HashMap<InstanceId, CFrame>,
    shown: Vec<Shown>,
}

fn far(from: &CFrame, to: &CFrame) -> f32 {
    let apart = [0, 1, 2].map(|axis| from.position[axis] - to.position[axis]);
    apart.iter().map(|n| n * n).sum::<f32>().sqrt()
}

/// Whether two places are the same but for rounding.
fn alike(one: &CFrame, other: &CFrame) -> bool {
    let rows = one.rotation.iter().flatten();
    far(one, other) <= ROUNDING
        && rows
            .zip(other.rotation.iter().flatten())
            .all(|(a, b)| (a - b).abs() <= ROUNDING)
}

/// Whether it went too far to have travelled, or nowhere there is.
fn jumped(was: &CFrame, put: &CFrame) -> bool {
    let far = far(was, put);
    far.is_nan() || far > FURTHEST_STEP
}

fn place(model: &DataModel, id: InstanceId, property: &str) -> Option<CFrame> {
    model.read(id).cframe(property)
}

impl Between {
    /// Has what the server's word moved before a step that is not the last of its frame
    /// not shown on its way.
    pub(crate) fn forget_told(&mut self) {
        self.told.clear();
    }

    /// Takes what the last step moved, now that it has run.
    fn take(&mut self, model: &mut DataModel, world: &World) {
        self.ways.clear();
        let mut moved = model.take_places();
        if !self.told.is_empty() {
            for one in moved.iter_mut().filter(|one| &*one.property == "CFrame") {
                if let Some(was) = self.told.remove(&one.id) {
                    one.was = was;
                }
            }
            let cframe: Rc<str> = "CFrame".into();
            let told = self.told.drain().map(|(id, was)| Moved {
                id,
                property: Rc::clone(&cframe),
                was,
            });
            moved.extend(told.filter(|one| {
                place(model, one.id, &one.property).is_some_and(|put| put != one.was)
            }));
        }
        if moved.is_empty() {
            return;
        }
        let (placed, posed): (Vec<Moved>, Vec<Moved>) = moved
            .into_iter()
            .partition(|one| &*one.property == "CFrame");
        let from: HashMap<InstanceId, CFrame> =
            placed.iter().map(|one| (one.id, one.was)).collect();
        let cframe: Rc<str> = "CFrame".into();
        let held = (world.borrow_mut()).held(model, placed.iter().map(|one| one.id));
        // Where each was and is in the world.
        let mut places: Vec<[CFrame; 2]> = Vec::with_capacity(held.len());
        for one in held {
            let put = place(model, one.part, &cframe).unwrap_or(CFrame::IDENTITY);
            let was = from.get(&one.part).copied().unwrap_or(put);
            places.push([was, put]);
            let [was, put] = match one.by.map(|by| places[by]) {
                Some([held_was, held_put]) => {
                    let put = held_put.inverse().times(&put);
                    let was = held_was.inverse().times(&was);
                    let still = alike(&was, &put) || jumped(&was, &put);
                    [if still { put } else { was }, put]
                }
                None => [was, put],
            };
            self.ways.push(Way {
                id: one.part,
                property: Rc::clone(&cframe),
                by: one.by,
                was,
                put,
            });
        }
        self.ways.extend(posed.into_iter().filter_map(|one| {
            Some(Way {
                put: place(model, one.id, &one.property)?,
                id: one.id,
                property: one.property,
                by: None,
                was: one.was,
            })
        }));
        self.leave_jumps();
    }

    /// Has what jumped, and what went the same way with it, shown where it is.
    fn leave_jumps(&mut self) {
        let mut jumps: Vec<(CFrame, CFrame)> = Vec::new();
        let with = |jumps: &[(CFrame, CFrame)], way: &Way| {
            jumps
                .iter()
                .any(|(from, put)| far(&put.times(&from.times(&way.was)), &way.put) <= JUMPED_WITH)
        };
        for way in self.ways.iter_mut().filter(|way| way.by.is_none()) {
            if jumped(&way.was, &way.put) {
                if jumps.len() < MOST_JUMPS && !with(&jumps, way) {
                    jumps.push((way.was.inverse(), way.put));
                }
                way.was = way.put;
            }
        }
        if jumps.is_empty() {
            return;
        }
        for way in self.ways.iter_mut().filter(|way| way.by.is_none()) {
            if way.was != way.put && with(&jumps, way) {
                way.was = way.put;
            }
        }
    }

    /// Shows everything `into_next` of its way. What something else has moved since the
    /// step is shown where that put it, and what is joined to it goes with it. What the
    /// server's word has moved since is not yet seen to have gone.
    fn show(&mut self, model: &mut DataModel, world: &World, into_next: f64) {
        if into_next < 1.0 {
            // Where each is and is shown.
            let mut places: Vec<Option<[CFrame; 2]>> = Vec::with_capacity(self.ways.len());
            for (index, way) in self.ways.iter().enumerate() {
                let Some(at) = place(model, way.id, &way.property) else {
                    places.push(None);
                    continue;
                };
                let stepped = (self.told.get(&way.id)).filter(|_| &*way.property == "CFrame");
                let now = stepped.copied().unwrap_or(at);
                let turns = way.was != way.put;
                let shown = match way.by.and_then(|by| places[by]) {
                    Some([holder, held]) if turns || holder != held => {
                        let from_it = holder.inverse().times(&now);
                        let from_it = if turns && alike(&from_it, &way.put) {
                            way.was.lerp(&way.put, into_next)
                        } else {
                            from_it
                        };
                        held.times(&from_it)
                    }
                    None if way.by.is_none() && turns && now == way.put => {
                        way.was.lerp(&way.put, into_next)
                    }
                    _ => now,
                };
                places.push(Some([now, shown]));
                if shown != at {
                    self.shown.push(Shown {
                        id: way.id,
                        property: Rc::clone(&way.property),
                        at,
                        shown,
                        way: Some(index),
                    });
                }
            }
            if !self.told.is_empty() {
                let ways: HashSet<InstanceId> = self.ways.iter().map(|way| way.id).collect();
                for (id, was) in self.told.iter().filter(|(id, _)| !ways.contains(id)) {
                    let Some(at) = place(model, *id, "CFrame").filter(|at| at != was) else {
                        continue;
                    };
                    self.shown.push(Shown {
                        id: *id,
                        property: "CFrame".into(),
                        at,
                        shown: *was,
                        way: None,
                    });
                }
            }
        }
        self.show_hanging(model, world);
        for one in &self.shown {
            // Fails only for one already gone, which needs nothing more.
            let _ = model.set_quietly(one.id, &one.property, Value::CFrame(one.shown));
        }
    }

    /// Shows what is welded to a character where it is held, wherever it is parented: the
    /// server's word of it comes between steps, from where the server has them.
    fn show_hanging(&mut self, model: &DataModel, world: &World) {
        let world = world.borrow();
        if !world.hangs() {
            return;
        }
        let shown = self.shown.iter().enumerate();
        let mut at: HashMap<InstanceId, usize> = shown.map(|(at, one)| (one.id, at)).collect();
        for (from, part, offset) in world.hanging() {
            let now = |shown: &[Shown], id: &InstanceId| match at.get(id) {
                Some(at) => Some(shown[*at].shown),
                None => place(model, *id, "CFrame"),
            };
            let (Some(from), Some(there)) = (now(&self.shown, from), now(&self.shown, part)) else {
                continue;
            };
            let held = from.times(offset);
            if alike(&held, &there) {
                continue;
            }
            match at.get(part) {
                Some(at) => self.shown[*at].shown = held,
                None => {
                    at.insert(*part, self.shown.len());
                    self.shown.push(Shown {
                        id: *part,
                        property: "CFrame".into(),
                        at: there,
                        shown: held,
                        way: None,
                    });
                }
            }
        }
    }

    /// Puts what is shown elsewhere back where it is. What the render step moved keeps
    /// the move, and goes on being shown between the two places it then has.
    fn settle(&mut self, model: &mut DataModel) {
        if self.shown.is_empty() {
            return;
        }
        let shown = std::mem::take(&mut self.shown);
        let mut ways = shown.iter().peekable();
        // Of each: where it is put back, where it was, where it was shown and where it is.
        let mut places: Vec<Option<[CFrame; 4]>> = Vec::with_capacity(self.ways.len());
        for index in 0..self.ways.len() {
            let way = &mut self.ways[index];
            let one = ways.next_if(|one| one.way == Some(index));
            let Some(now) = place(model, way.id, &way.property) else {
                places.push(None);
                continue;
            };
            let Some(one) = one else {
                places.push(Some([now; 4]));
                continue;
            };
            let holder = way.by.and_then(|by| places[by]);
            let settled = if now == one.shown {
                one.at
            } else if model.read(way.id).is("Camera") {
                // It stays where it is to be seen from.
                (way.was, way.put) = (now, now);
                now
            } else if let Some([to, at, _, _]) = holder.filter(|[_, _, shown, is]| {
                // It went along with what holds it.
                let from_it = |holder: &CFrame, one: &CFrame| holder.inverse().times(one);
                alike(&from_it(shown, &one.shown), &from_it(is, &now))
            }) {
                to.times(&at.inverse().times(&one.at))
            } else {
                if way.by.is_none() {
                    way.was = moved_as(&way.was, &one.shown, &now);
                    way.put = moved_as(&one.at, &one.shown, &now);
                }
                moved_as(&one.at, &one.shown, &now)
            };
            places.push(Some([settled, one.at, one.shown, now]));
            let _ = model.set_quietly(one.id, &one.property, Value::CFrame(settled));
        }
        for one in shown.iter().filter(|one| one.way.is_none()) {
            if let Some(now) = place(model, one.id, &one.property) {
                let settled = if now == one.shown {
                    one.at
                } else {
                    moved_as(&one.at, &one.shown, &now)
                };
                let _ = model.set_quietly(one.id, &one.property, Value::CFrame(settled));
            }
        }
    }
}

/// Where the change from `from` to `to` takes what is at `at`.
fn moved_as(at: &CFrame, from: &CFrame, to: &CFrame) -> CFrame {
    let turned = if to.rotation == from.rotation { at } else { to };
    turned.with_position(
        [0, 1, 2].map(|axis| at.position[axis] + (to.position[axis] - from.position[axis])),
    )
}

impl Client {
    /// Says how far the coming frame is into the step that is not yet due, from 0,
    /// the last step has only just run, to 1, the next is due. The frame then shows
    /// whatever moved in the client's last step that far from where it was before to
    /// where the step put it, so that a display faster than the steps shows it moving
    /// evenly. Until it is said, a frame shows everything where it is.
    pub fn set_into_next(&mut self, into_next: f64) {
        self.into_next = into_next.clamp(0.0, 1.0);
    }

    /// Takes what the last step moved, for [`show_between`](Self::show_between).
    pub(crate) fn take_step(&mut self) {
        let mut model = self.runtime.model().borrow_mut();
        self.between.take(&mut model, &self.world);
    }

    /// Shows what the last step moved part of the way through it. The render step and
    /// the picture see it there; [`settle`](Self::settle) puts it back before anything
    /// else does.
    pub(crate) fn show_between(&mut self) {
        let mut model = self.runtime.model().borrow_mut();
        self.between.show(&mut model, &self.world, self.into_next);
    }

    /// Puts what [`show_between`](Self::show_between) moved back where the simulation has
    /// it.
    pub(crate) fn settle(&mut self) {
        self.between.settle(&mut self.runtime.model().borrow_mut());
    }

    /// Whether a part is joined to an anchored one.
    pub(crate) fn is_held(&self, model: &DataModel, part: InstanceId) -> bool {
        self.world.borrow_mut().is_joined_to_anchored(model, part)
    }

    /// Gives the anchored parts that the server moves the places that waited for the
    /// step to come. Returns whether any did.
    pub(crate) fn advance_turns(&mut self) -> bool {
        let step = self.runtime.step_count();
        if !self.smooth.turns.any_due(step) {
            return false;
        }
        {
            let mut model = self.runtime.model().borrow_mut();
            model.record_places();
            (self.smooth.turns).advance(&mut model, &self.mirror, step);
        }
        self.take_told();
        true
    }

    /// Ends a recording of what the server's word set, and keeps where the anchored parts
    /// among it, and what is joined to them, were, for the next step to show them going.
    pub(crate) fn take_told(&mut self) {
        let mut model = self.runtime.model().borrow_mut();
        for one in model.take_places() {
            let read = model.read(one.id);
            let anchored = read.is("BasePart")
                && (read.flag("Anchored", false) || self.is_held(&model, one.id));
            // Another player's character has its place from its movements.
            let remote = || {
                let name = self.mirror.name(one.id);
                name.is_some_and(|name| self.remotes.contains_key(&name))
            };
            if &*one.property == "CFrame" && anchored && !remote() {
                self.between.told.entry(one.id).or_insert(one.was);
            }
        }
    }

    /// Ends a recording of what the server's word moved, and takes what is joined to it
    /// along: a character's limbs with its root part, who sits with the seat. The step
    /// would do so, and a frame can have none. What this client simulates stays.
    pub(crate) fn carry_joined(&self) {
        let mut model = self.runtime.model().borrow_mut();
        let mut moved = model.take_places();
        moved.retain(|one| &*one.property == "CFrame");
        if moved.is_empty() {
            return;
        }
        let from: HashMap<InstanceId, CFrame> = moved.iter().map(|one| (one.id, one.was)).collect();
        let parts = moved.iter().map(|one| one.id);
        let held = self.world.borrow_mut().held(&model, parts);
        let own = self.own_loose_root(&model);
        // Where each was and is.
        let mut places: Vec<Option<[CFrame; 2]>> = Vec::with_capacity(held.len());
        for one in held {
            let Some(now) = place(&model, one.part, "CFrame") else {
                places.push(None);
                continue;
            };
            let holder = one.by.and_then(|by| places[by]);
            places.push(Some(match (from.get(&one.part), holder) {
                (Some(was), _) => [*was, now],
                (None, Some([was, is])) if was != is && !self.simulates(own, one.part) => {
                    let to = is.times(&was.inverse().times(&now));
                    // Fails only for one already gone, which needs nothing more.
                    let _ = model.set_quietly(one.part, "CFrame", Value::CFrame(to));
                    [now, to]
                }
                _ => [now, now],
            }));
        }
    }

    /// Whether the client's simulation says where a part is, `own` being the root part of
    /// its character.
    fn simulates(&self, own: Option<InstanceId>, part: InstanceId) -> bool {
        own == Some(part) || (self.mirror.name(part)).is_some_and(|part| self.parts.owns(part))
    }
}
