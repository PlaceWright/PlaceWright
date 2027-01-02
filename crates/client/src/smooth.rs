//! The loose parts another side moves, shown as other players' characters are: a moment
//! ago by the server's clock, between one word of where they were and the next.
//!
//! The server tells where they are in its lists of changes, which come reliably and in
//! order but not evenly. One this client simulates and one only just made take their
//! places at once. So does an anchored part, and one joined to it, but for
//! [`Turns`](crate::turns): it is seen to go there by the next step
//! ([`between`](crate::between)).

use std::collections::{HashMap, HashSet};

use placewright_core::humanoid::ROOT_VELOCITY;
use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_replication::interpolate::{DEFAULT_SPACING, INTERPOLATION_DELAY};
use placewright_replication::{Change, Interpolator, Mirror, NetId, RemoteMovement, WireValue};

use crate::between::FURTHEST_STEP;
use crate::turns::Turns;

/// How long after the last word of a part, in seconds, it is taken to have come to rest
/// if no other list has said so. **Proposed.**
const REST_AFTER: f64 = 0.15;

/// A part on its way.
struct Moving {
    way: Interpolator,
    /// The last word, and when it came by this client's clock.
    last: RemoteMovement,
    came: f64,
}

/// What one list says of a part.
#[derive(Default)]
struct Word {
    cframe: Option<CFrame>,
    velocity: Option<[f32; 3]>,
}

#[derive(Default)]
pub(crate) struct Smooth {
    parts: HashMap<NetId, Moving>,
    /// When the server had things as the coming list says.
    time: Option<f64>,
    words: HashMap<NetId, Word>,
    sequence: u32,
    /// The places to come of the parts that are not loose.
    pub(crate) turns: Turns,
}

/// What a client knows of itself as a change comes.
pub(crate) struct Hearing<'a> {
    /// The instances this list of changes made.
    pub(crate) made: &'a HashSet<InstanceId>,
    /// Whether the client simulates a part.
    pub(crate) owned: &'a dyn Fn(NetId) -> bool,
    /// Whether a part is joined to an anchored one.
    pub(crate) held: &'a dyn Fn(&DataModel, InstanceId) -> bool,
    /// The number of the step to come.
    pub(crate) step: u64,
}

/// Says whether a part is in a body that goes by a part of the client's own scripts: the
/// server's word of it is kept, and moves it once it no longer is.
pub(crate) type Taken<'a> = &'a dyn Fn(InstanceId) -> bool;

/// Gives the root part of the body a part is welded into, and the parts of it.
pub(crate) type BodyOf<'a> =
    &'a dyn Fn(&DataModel, InstanceId) -> Option<(InstanceId, Vec<InstanceId>)>;

/// Puts a part somewhere as the simulation does: no event.
fn put(model: &mut DataModel, part: InstanceId, cframe: CFrame, velocity: [f32; 3]) {
    let _ = model.set_quietly(part, "CFrame", Value::CFrame(cframe));
    let _ = model.set_quietly(part, ROOT_VELOCITY, Value::Vector3(velocity));
}

fn is_loose(model: &DataModel, part: InstanceId) -> bool {
    let read = model.read(part);
    read.is("BasePart") && !read.flag("Anchored", false)
}

impl Smooth {
    /// The server says when it had things as its next list of changes says.
    pub(crate) fn set_time(&mut self, time: f64) {
        self.time = Some(time).filter(|time| time.is_finite());
    }

    /// Keeps a change that says where a loose part is, for [`finish`](Self::finish), or
    /// where another is that has already gone somewhere since the last step, and gives
    /// back any other.
    pub(crate) fn keep(
        &mut self,
        model: &mut DataModel,
        mirror: &Mirror,
        hearing: &Hearing,
        change: Change,
    ) -> Option<Change> {
        // What waits comes before what else is said of the part.
        match &change {
            Change::Set { id, property, .. } if matches!(&**property, "Anchored" | "Size") => {
                self.turns.arrive(model, mirror, *id);
            }
            Change::Parent { id, .. } => self.turns.arrive(model, mirror, *id),
            _ => {}
        }
        let Change::Set {
            id,
            property,
            value: WireValue::Plain(value),
        } = &change
        else {
            return Some(change);
        };
        let place = match (&**property, value) {
            ("CFrame", Value::CFrame(cframe)) => Ok(*cframe),
            (ROOT_VELOCITY, Value::Vector3(velocity)) => Err(*velocity),
            _ => return Some(change),
        };
        let part = mirror.instance(*id).filter(|part| {
            self.time.is_some() && !hearing.made.contains(part) && !(hearing.owned)(*id)
        });
        let Some(part) = part else {
            // It is there at once, from wherever it was on its way to.
            self.arrive(model, mirror, *id);
            return Some(change);
        };
        if !is_loose(model, part) || (hearing.held)(model, part) {
            self.stop(model, mirror, *id);
            let Ok(cframe) = place else {
                return Some(change);
            };
            let from = (self.turns.last(*id)).or_else(|| model.read(part).cframe("CFrame"));
            let far = from.map(|from| length(sub(cframe.position, from.position)));
            if far.is_none_or(|far| far.is_nan() || far > FURTHEST_STEP) {
                self.turns.arrive(model, mirror, *id);
            }
            let time = self.time.unwrap_or_default();
            let now = self.turns.take(*id, cframe, time, hearing.step)?;
            return Some(Change::Set {
                id: *id,
                property: "CFrame".to_owned(),
                value: WireValue::Plain(Value::CFrame(now)),
            });
        }
        self.turns.arrive(model, mirror, *id);
        let word = self.words.entry(*id).or_default();
        match place {
            Ok(cframe) => word.cframe = Some(cframe),
            Err(velocity) => word.velocity = Some(velocity),
        }
        None
    }

    /// Takes what a whole list said, which came when the client's clock read `now`. A
    /// part that went further than it could have travelled is there at once. `body` gives
    /// the root part of the body a part is welded into, and its parts: the others go where
    /// that is shown, and what is said of one is where it is from the root part.
    pub(crate) fn finish(
        &mut self,
        model: &mut DataModel,
        mirror: &Mirror,
        now: f64,
        body: BodyOf,
        taken: Taken,
    ) {
        let Some(time) = self.time.take() else {
            return;
        };
        // What it says nothing of and that was still did not move. One that was on its way is
        // told of less often the farther it is, or the slower, and goes on.
        for (name, moving) in &mut self.parts {
            let was_still = moving.last.velocity == [0.0; 3];
            if was_still && !self.words.contains_key(name) {
                moving.rest();
            }
        }
        let mut words = std::mem::take(&mut self.words);
        // Where each part that goes with a root part is from it.
        let mut along = Vec::new();
        for (name, word) in &words {
            let Some(part) = mirror.instance(*name) else {
                continue;
            };
            let root = body(model, part).map(|(root, _)| root);
            let Some(root) = root.filter(|root| *root != part) else {
                continue;
            };
            let Some(root_name) = mirror.name(root) else {
                continue;
            };
            let said = words.get(&root_name).and_then(|word| word.cframe);
            let last = || self.parts.get(&root_name).map(|moving| moving.last.cframe);
            let at = (said.or_else(last)).or_else(|| model.read(root).cframe("CFrame"));
            let from_it = at.and_then(|at| Some(at.inverse().times(&word.cframe?)));
            along.push((*name, part, root, from_it));
        }
        for (name, ..) in &along {
            words.remove(name);
            self.parts.remove(name);
        }
        for (name, word) in words {
            let Some(part) = mirror.instance(name) else {
                continue;
            };
            let kept = self.parts.get(&name).map(|moving| moving.last);
            let (cframe, velocity) = match kept {
                Some(last) => (last.cframe, last.velocity),
                None => {
                    let read = model.read(part);
                    let Some(cframe) = read.cframe("CFrame") else {
                        continue;
                    };
                    (cframe, read.vector(ROOT_VELOCITY).unwrap_or_default())
                }
            };
            let before = cframe;
            let cframe = word.cframe.unwrap_or(before);
            let velocity = word.velocity.unwrap_or(velocity);
            let far = length(sub(cframe.position, before.position));
            if (far.is_nan() || far > FURTHEST_STEP) && !taken(part) {
                self.parts.remove(&name);
                // What is welded to it goes too.
                let shown = model.read(part).cframe("CFrame").unwrap_or(before);
                let parts = body(model, part).map(|(_, parts)| parts);
                for other in parts.into_iter().flatten().filter(|other| *other != part) {
                    if let Some(at) = model.read(other).cframe("CFrame") {
                        let at = cframe.times(&shown.inverse().times(&at));
                        let _ = model.set_unchecked(other, "CFrame", Value::CFrame(at));
                    }
                }
                let _ = model.set_unchecked(part, "CFrame", Value::CFrame(cframe));
                let _ = model.set_unchecked(part, ROOT_VELOCITY, Value::Vector3(velocity));
                continue;
            }
            self.sequence = self.sequence.wrapping_add(2);
            let word = RemoteMovement {
                sequence: self.sequence,
                time,
                root: name,
                cframe,
                velocity,
                rest: false,
            };
            let moving = self.parts.entry(name).or_insert_with(|| {
                // It stood where it is shown until the turn before.
                let mut way = Interpolator::new();
                let start = RemoteMovement {
                    sequence: word.sequence.wrapping_sub(1),
                    time: time - DEFAULT_SPACING,
                    cframe: before,
                    velocity: [0.0; 3],
                    ..word
                };
                way.push(&start, now);
                Moving {
                    way,
                    last: word,
                    came: now,
                }
            });
            moving.way.push(&word, now);
            moving.last = word;
            moving.came = now;
        }
        for (_, part, root, from_it) in along {
            let root = model.read(root).cframe("CFrame");
            if let (Some(root), Some(from_it)) = (root, from_it) {
                // As the simulation does: no event.
                let _ = model.set_quietly(part, "CFrame", Value::CFrame(root.times(&from_it)));
            }
        }
    }

    /// Puts each part on its way where it is at the client's clock `now`, and is done
    /// with those that have arrived. Returns whether any was put.
    /// A `taken` one stays where it is, and goes there later.
    pub(crate) fn pose(
        &mut self,
        model: &mut DataModel,
        mirror: &Mirror,
        now: f64,
        taken: Taken,
    ) -> bool {
        let any = !self.parts.is_empty();
        self.parts.retain(|name, moving| {
            let Some(part) = mirror.instance(*name) else {
                return false;
            };
            if now - moving.came >= REST_AFTER {
                moving.rest();
            }
            if taken(part) {
                return true;
            }
            // Its last word has been shown, or it was anchored where that word says.
            let shown = moving.last.rest && now - moving.came > INTERPOLATION_DELAY * 2.0;
            if shown || !is_loose(model, part) {
                put(model, part, moving.last.cframe, moving.last.velocity);
                return false;
            }
            if let Some((cframe, velocity)) = moving.way.at(now) {
                put(model, part, cframe, velocity);
            }
            true
        });
        any
    }

    /// Puts a part where the server last said it is, and leaves it: the client simulates
    /// it from there.
    pub(crate) fn arrive(&mut self, model: &mut DataModel, mirror: &Mirror, name: NetId) {
        self.turns.arrive(model, mirror, name);
        self.stop(model, mirror, name);
    }

    /// Puts a loose part where the server last said it is.
    fn stop(&mut self, model: &mut DataModel, mirror: &Mirror, name: NetId) {
        let word = self.words.remove(&name).unwrap_or_default();
        let last = self.parts.remove(&name).map(|moving| moving.last);
        let Some(part) = mirror.instance(name) else {
            return;
        };
        if let Some(cframe) = word.cframe.or(last.map(|last| last.cframe)) {
            let velocity = word.velocity.or(last.map(|last| last.velocity));
            put(model, part, cframe, velocity.unwrap_or_default());
        }
    }
}

impl Moving {
    /// The last word is where it stays.
    fn rest(&mut self) {
        if !self.last.rest {
            self.last.rest = true;
            self.way.push(&self.last, self.came);
        }
    }
}
