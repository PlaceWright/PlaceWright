//! Which units of `Workspace` each client has, in a place that streams: those near its
//! foci, sent nearest first, and those it is to give up again.
//!
//! The units are worked out once for every client, in
//! [`units`](crate::server_end::units). A client is looked at a few times a second, and at
//! once when a unit changes or its focus jumps. What it is to be given is put among what
//! [`changes`](Replicator::changes) tells it; a unit it is not to have is
//! [hidden](Replicator::hidden) from it as any instance it is not told of is.

use std::collections::HashMap;
use std::rc::Rc;

use placewright_core::streaming::PersistentPlayers;
use placewright_core::{DataModel, InstanceId};

use crate::messages::message::{Area, ToClient};
use crate::messages::terrain::Streaming;
use crate::server_end::foci::Focus;
use crate::server_end::server::{ClientView, Replicator};
use crate::server_end::units::{Hold, Unit, Units};

/// How often a client's units are looked through, in seconds. **Proposed.**
const EVERY: f64 = 0.2;

/// How far a focus goes, in studs, before they are looked through at once. **Proposed.**
const JUMP: f32 = 32.0;

/// The most instances a client is streamed in one turn, but for one unit at least and for
/// what every client has. **Proposed.** At 60 turns a second it is some 15,000 a second.
pub const INSTANCES_PER_TURN: usize = 256;

/// How far beyond the target radius a unit must be to be given up, in studs, so that one at
/// the edge does not come and go. **Proposed.**
pub const STREAM_OUT_SLACK: f32 = 32.0;

/// How far a focus or a radius changes, in studs, before the client is told. **Proposed.**
const TOLD_BY: f32 = 4.0;

/// How much of what it holds a client that runs short of memory keeps each time it says
/// so, as a share of how far out that is. **Proposed.**
const SHRINK: f32 = 0.75;

/// What one client has of a place that streams.
#[derive(Debug, Default)]
pub(crate) struct ViewUnits {
    /// Whether the place streams to it: it has units rather than everything.
    on: bool,
    /// The units it has for themselves, each with what it was under then.
    has: HashMap<InstanceId, Rc<[InstanceId]>>,
    /// The parts and models it has for what is under them, and how many units that is.
    above: HashMap<InstanceId, u32>,
    looked: Option<f64>,
    /// Where its foci were then.
    foci: Vec<Focus>,
    /// Whether some of what it is to have waits for the next turn.
    more: bool,
    /// How many times it was looked at, and whether it was told that it has the
    /// persistent models.
    looks: u32,
    persistent_said: bool,
    /// How far round each focus it has everything, and as last told.
    areas: Vec<Area>,
    told: Option<Vec<Area>>,
}

impl ViewUnits {
    /// Whether the place streams to the client.
    pub(crate) fn is_on(&self) -> bool {
        self.on
    }

    /// Whether the client is kept from an instance by where that is.
    pub(crate) fn hides(&self, units: Option<&Units>, id: InstanceId) -> bool {
        self.on
            && !self.has.contains_key(&id)
            && !self.above.contains_key(&id)
            && units.is_some_and(|units| units.is_gate(id))
    }

    fn give(&mut self, id: InstanceId, above: Rc<[InstanceId]>) {
        for over in above.iter() {
            *self.above.entry(*over).or_insert(0) += 1;
        }
        self.has.insert(id, above);
    }

    /// Takes a unit away. Gives what may have gone with it: itself and what it was under.
    fn take(&mut self, id: InstanceId) -> Vec<InstanceId> {
        let Some(above) = self.has.remove(&id) else {
            return Vec::new();
        };
        let mut left = vec![id];
        for over in above.iter() {
            if let Some(count) = self.above.get_mut(over) {
                *count -= 1;
                if *count == 0 {
                    self.above.remove(over);
                    left.push(*over);
                }
            }
        }
        left
    }
}

/// Whether a client has a unit wherever it is.
fn is_kept(model: &DataModel, id: InstanceId, unit: &Unit, player: Option<InstanceId>) -> bool {
    match unit.hold {
        Hold::Always => true,
        Hold::Near => false,
        Hold::Character(of) => Some(of) == player,
        Hold::PerPlayer => player.is_some_and(|player| {
            let kept = model.attached::<PersistentPlayers>(id);
            kept.is_ok_and(|kept| kept.has(player))
        }),
    }
}

impl Replicator {
    /// Whether an instance is kept from the client by where it is.
    pub(super) fn is_out(&self, view: &ClientView, id: InstanceId) -> bool {
        view.units.hides(self.units.as_ref(), id)
    }

    /// Works out what a client is to have of a place that streams, by the server's clock
    /// `now`. The host calls it each turn for each client, after
    /// [`gather`](Self::gather) and before [`changes`](Self::changes), which then tells
    /// the client of it. The first list a client is given holds what is within the least
    /// radius of its focus and its own character; what every client has comes with the
    /// next, and the rest after it, nearest first. Without this call, and in a place that
    /// does not stream, the client is told of everything.
    pub fn stream(&mut self, model: &DataModel, view: &mut ClientView, now: f64) {
        if view.units.on {
            self.look_at_distant(model, now);
        }
        let streaming = Streaming::of(model).filter(|_| view.player.is_some() && !view.whole);
        let (Some(streaming), Some(units)) = (streaming, self.units.as_mut()) else {
            if view.units.on {
                // It streams no more: all that was kept from it is told.
                view.units = ViewUnits::default();
                view.distant.clear();
                let workspace = model.service("Workspace");
                let all = workspace.and_then(|id| model.descendants(id).ok());
                for id in all.unwrap_or_default() {
                    if !view.told.contains_key(&id) {
                        view.note_moved(id);
                    }
                }
            }
            return;
        };
        units.join(model);
        let units = &*units;
        let streaming = streaming.within(view.limit);
        let first = !view.joined;
        if !std::mem::replace(&mut view.units.on, true) && !first {
            view.units.looked = None;
            let all: Vec<InstanceId> = units.units.keys().copied().collect();
            all.into_iter().for_each(|id| view.note_moved(id));
        }

        // What changed: a unit it has may be one no more, or be under others.
        let mut fresh = false;
        for id in &units.touched {
            view.note_moved(*id);
            let above = units.units.get(id).map(|unit| Rc::clone(&unit.above));
            match (view.units.has.contains_key(id), above) {
                (true, Some(above)) => {
                    if view.units.has.get(id) != Some(&above) {
                        let left = view.units.take(*id);
                        view.units.give(*id, above);
                        left.into_iter().for_each(|id| view.note_moved(id));
                    }
                }
                (true, None) => {
                    let left = view.units.take(*id);
                    left.into_iter().for_each(|id| view.note_moved(id));
                }
                (false, Some(_)) => fresh = true,
                (false, None) => {}
            }
        }

        view.foci.step(model, view.player, &streaming, now);
        let foci = view.foci.all(model, view.player);
        let jumped = foci.len() != view.units.foci.len()
            || (foci.iter().zip(&view.units.foci))
                .any(|(now, then)| apart(&now.at, &then.at) > JUMP);
        let due = view.units.looked.is_none_or(|looked| now - looked >= EVERY);
        if !(due || jumped || fresh || view.units.more) {
            return;
        }
        view.units.looked = Some(now);
        view.units.foci.clone_from(&foci);
        view.units.looks = view.units.looks.saturating_add(1);

        let reach = if first {
            streaming.min_radius
        } else {
            streaming.target_radius
        };
        let (reach2, leave) = (reach * reach, streaming.target_radius + STREAM_OUT_SLACK);
        // What moves together is as near as the nearest of it.
        let near = |id: InstanceId| {
            let unit = units.units.get(&id)?;
            Some(unit.distance2(&foci, leave * leave))
        };
        let groups: Vec<f32> = units
            .groups
            .iter()
            .map(|group| {
                let each = group.iter().filter_map(|id| near(*id));
                each.fold(f32::INFINITY, f32::min)
            })
            .collect();
        let mut wanted: Vec<(f32, InstanceId)> = Vec::new();
        let mut leaving: Vec<InstanceId> = Vec::new();
        for (id, unit) in &units.units {
            let has = view.units.has.contains_key(id);
            if is_kept(model, *id, unit, view.player) {
                // The character is with the first list, and what every client has is not.
                let now = !first || matches!(unit.hold, Hold::Character(_));
                if !has && now {
                    wanted.push((-1.0, *id));
                }
                continue;
            }
            let far2 = match unit.group {
                Some(group) => groups[group],
                None => unit.distance2(&foci, leave * leave),
            };
            if !has && far2 <= reach2 {
                wanted.push((far2, *id));
            } else if has && streaming.drop_beyond && far2 > leave * leave && !foci.is_empty() {
                // One the client simulates stays until another does.
                if !unit.parts().any(|part| view.simulates(part)) {
                    leaving.push(*id);
                }
            }
        }
        wanted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

        let mut given = 0;
        let mut waits = Vec::new();
        for (far2, id) in wanted {
            // Given with another of its group.
            if view.units.has.contains_key(&id) {
                continue;
            }
            let Some(unit) = units.units.get(&id) else {
                continue;
            };
            let alone = [id];
            let group = match unit.group {
                Some(group) => units.groups[group].as_slice(),
                None => &alone,
            };
            let members = || {
                group
                    .iter()
                    .filter_map(|id| Some((id, units.units.get(id)?)))
            };
            let weight: usize = members().map(|(_, unit)| unit.weight).sum();
            if !first && far2 >= 0.0 && given > 0 && given + weight > INSTANCES_PER_TURN {
                waits.push(id);
                continue;
            }
            if far2 >= 0.0 {
                given += weight;
            }
            for (id, unit) in members() {
                if !view.units.has.contains_key(id) {
                    view.units.give(*id, Rc::clone(&unit.above));
                    view.note_moved(*id);
                }
            }
        }
        view.units.more = first || !waits.is_empty();
        for id in leaving {
            let left = view.units.take(id);
            left.into_iter().for_each(|id| view.note_moved(id));
        }
        view.units.areas = foci
            .iter()
            .map(|focus| {
                let point = [Focus {
                    scale: 1.0,
                    ..*focus
                }];
                let missing = waits.iter().filter_map(|id| units.units.get(id));
                let nearest = missing.map(|unit| unit.distance2(&point, f32::INFINITY));
                Area {
                    centre: focus.at,
                    radius: nearest
                        .fold(reach2 / (focus.scale * focus.scale), f32::min)
                        .sqrt(),
                }
            })
            .collect();
    }

    /// What a client is told of how far round its foci it has everything, after its
    /// [`changes`](Self::changes) and its [terrain](Self::terrain_for): when that changed,
    /// and once that it has the persistent models. It also answers those who asked for a
    /// place to be streamed. The last says whether the persistent models have come with this
    /// turn, which the host tells the server's scripts.
    pub fn streamed(&mut self, model: &DataModel, view: &mut ClientView) -> (Vec<ToClient>, bool) {
        let mut messages = Vec::new();
        let streaming = Streaming::of(model).filter(|_| view.units.on);
        if let Some(streaming) = streaming.map(|streaming| streaming.within(view.limit)) {
            let mut areas = view.units.areas.clone();
            for area in &mut areas {
                if let Some(waiting) = view.terrain.nearest_waiting(area.centre) {
                    area.radius = area.radius.min(waiting);
                }
            }
            let differs = match &view.units.told {
                None => true,
                Some(told) => {
                    told.len() != areas.len()
                        || told.iter().zip(&areas).any(|(told, now)| {
                            apart(&told.centre, &now.centre) > TOLD_BY
                                || (told.radius - now.radius).abs() > TOLD_BY
                        })
                }
            };
            if differs {
                view.units.told = Some(areas.clone());
                messages.push(ToClient::Areas(areas.clone()));
            }
            let there = |at: [f32; 3]| {
                areas
                    .iter()
                    .any(|area| area.centre == at && area.radius >= streaming.min_radius)
            };
            let answered = view.foci.answer(there);
            messages.extend(answered.into_iter().map(ToClient::StreamedAround));
            self.distant_for(view, &mut messages);
        } else {
            let answered = view.foci.answer(|_| true);
            messages.extend(answered.into_iter().map(ToClient::StreamedAround));
        }
        let persistent =
            view.joined && !view.units.persistent_said && (!view.units.on || view.units.looks > 1);
        if persistent {
            view.units.persistent_said = true;
            messages.push(ToClient::PersistentLoaded);
        }
        (messages, persistent)
    }
}

impl ClientView {
    /// The client says that it runs short of memory, or no longer does. One that does
    /// gives up what is farthest from its foci, but nothing within the least radius, and is
    /// given nothing that far off, and more each time it says so.
    pub fn set_low_memory(&mut self, model: &DataModel, low: bool) {
        self.limit = match (Streaming::of(model), low) {
            (Some(streaming), true) => {
                let now = self.limit.unwrap_or(streaming.target_radius);
                Some((now * SHRINK).max(streaming.min_radius))
            }
            _ => None,
        };
        self.units.looked = None;
        self.terrain.look_again();
    }

    /// How far round its first focus the client has everything.
    pub fn loaded_radius(&self) -> Option<f32> {
        Some(self.units.areas.first()?.radius)
    }
}

fn apart(one: &[f32; 3], two: &[f32; 3]) -> f32 {
    let by = [0, 1, 2].map(|axis| one[axis] - two[axis]);
    by.iter().map(|by| by * by).sum::<f32>().sqrt()
}
