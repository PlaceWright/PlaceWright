//! The parts a client's own scripts made, which its server knows nothing of. The client
//! simulates them beside those its server gave it. As on Roblox, one joined to what
//! another side has goes by who has that: a body is whose its root part is, and a local
//! part in one mechanism with a loose body of the server's stands still.

use std::collections::{BTreeSet, HashSet};

use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::{mechanism, DataModel, InstanceId};

use crate::assembly::Part;
use crate::constraint::body_of;
use crate::sync::{Arranged, Physics};
use crate::world::{Motion, PhysicsWorld};

/// How far another side's body goes in a step at most, in studs: what goes farther was put
/// there.
const FURTHEST_WAY: f32 = 20.0;

/// Says whether an instance is one that only this side has.
pub(crate) type MadeHere = fn(&DataModel, InstanceId) -> bool;

/// The local parts under `Workspace`, and which bodies stand still for what they are
/// joined to or where they are.
#[derive(Debug, Default)]
pub(crate) struct Locals {
    /// None where no part is: on a server, and where one side is the whole game.
    pub(crate) made_here: Option<MadeHere>,
    pub(crate) parts: BTreeSet<InstanceId>,
    /// The places the client has, each as its middle and how far it goes, in a place that
    /// streams.
    areas: Option<Vec<([f32; 3], f32)>>,
    /// The parts and root parts of the bodies that stand still.
    still: BTreeSet<InstanceId>,
    /// Those of them that do for what they are joined to, and the revision of the
    /// mechanisms they were found at; none when they are to be found anew.
    tied: BTreeSet<InstanceId>,
    found_at: Option<u64>,
    /// The bodies of another side's that were moved since the last step, with where each
    /// was.
    ways: Vec<(InstanceId, CFrame)>,
}

impl Locals {
    pub(crate) fn has(&self, part: InstanceId) -> bool {
        self.parts.contains(&part)
    }

    /// Has what is tied to what found anew.
    pub(crate) fn look_again(&mut self) {
        self.found_at = None;
    }

    /// Whether an instance is one that only this side has.
    pub(crate) fn is_own(&self, model: &DataModel, id: InstanceId) -> bool {
        self.made_here.is_some_and(|made_here| made_here(model, id))
    }
}

impl<W: PhysicsWorld> Physics<W> {
    /// Simulates the parts that `made_here` says only this side has, which no server will
    /// ever give it. A client does.
    pub fn simulate_local(&mut self, made_here: fn(&DataModel, InstanceId) -> bool) {
        self.locals.made_here = Some(made_here);
        self.welds.made_here = Some(made_here);
        self.arranged = None;
    }

    /// Says how far round which points this side has a place that streams: a local part
    /// beyond stands still until that reaches it, for the ground under it may not be there.
    pub fn keep_within(&mut self, areas: Vec<([f32; 3], f32)>) {
        self.locals.areas = Some(areas);
    }

    /// Whether a part is the server's and yet of a body that goes by a local part, so that
    /// the server's word does not move it.
    pub fn is_taken(&self, part: InstanceId) -> bool {
        !self.locals.parts.is_empty()
            && !self.locals.has(part)
            && (self.body_of(part)).is_some_and(|root| self.locals.has(root))
    }

    /// Whether a body is held where it is for what it is joined to or for where it is.
    pub(crate) fn is_still(&self, root: InstanceId) -> bool {
        self.locals.still.contains(&root)
    }

    /// Whether another side says where a part is, or nothing here may move it.
    pub(crate) fn is_theirs(&self, part: InstanceId) -> bool {
        self.is_still(part) || self.follows.has(part) && !self.locals.has(part)
    }

    /// Notes which of the parts that came or went are local.
    pub(crate) fn note_locals(&mut self, model: &DataModel, remade: &BTreeSet<InstanceId>) {
        if self.locals.made_here.is_none() {
            return;
        }
        for part in remade {
            let local = self.solids.part(*part).is_some() && self.locals.is_own(model, *part);
            let changed = if local {
                self.locals.parts.insert(*part)
            } else {
                self.locals.parts.remove(part)
            };
            if changed {
                self.locals.look_again();
            }
        }
    }

    /// Finds the bodies that stand still, and gives the parts of which that changed.
    pub(crate) fn hold_still(
        &mut self,
        model: &DataModel,
        arranged: &Arranged,
    ) -> BTreeSet<InstanceId> {
        let none = self.locals.parts.is_empty() && self.constraints.local.is_empty();
        if none && self.locals.still.is_empty() {
            return BTreeSet::new();
        }
        if std::mem::take(&mut self.constraints.local_came) {
            self.locals.look_again();
        }
        let mut still = BTreeSet::new();
        if !none {
            self.find_tied(model);
            still.clone_from(&self.locals.tied);
            self.add_beyond(model, arranged, &mut still);
        }
        let last = std::mem::replace(&mut self.locals.still, still);
        (last.symmetric_difference(&self.locals.still))
            .copied()
            .collect()
    }

    /// Finds what stands still for being in one mechanism with a loose body of another
    /// side's, by a local part or a local constraint.
    fn find_tied(&mut self, model: &DataModel) {
        let Some(mechanisms) = mechanism::kept(model) else {
            return;
        };
        let mechanisms = mechanisms.borrow();
        if self.locals.found_at == Some(mechanisms.revision()) {
            return;
        }
        self.locals.found_at = Some(mechanisms.revision());
        let ends = self.constraints.local.iter();
        let ends = ends.filter_map(|id| mechanism::link(model, *id));
        let ends = ends.flat_map(|link| link.parts).flatten();
        let parts: Vec<InstanceId> = self.locals.parts.iter().copied().chain(ends).collect();
        let mut tied = BTreeSet::new();
        let mut met = HashSet::new();
        for part in parts {
            let all = mechanisms.of_part(part).filter(|_| !met.contains(&part));
            let Some(all) = all.filter(|all| !all.anchored && all.assemblies.len() > 1) else {
                continue;
            };
            met.extend(all.assemblies.iter().flatten().copied());
            let (theirs, ours): (Vec<_>, Vec<_>) =
                (all.assemblies.iter()).partition(|parts| self.is_led_elsewhere(model, parts[0]));
            if !theirs.is_empty() {
                // A player's own character walks on, whatever a script ties it to.
                let ours = ours.into_iter().flatten();
                tied.extend(ours.filter(|part| !self.claimed.contains(part)));
            }
        }
        self.locals.tied = tied;
    }

    /// Whether another side moves the assembly a part is in.
    fn is_led_elsewhere(&mut self, model: &DataModel, part: InstanceId) -> bool {
        let root = self.root_of(model, part).unwrap_or(part);
        if self.claimed.contains(&root) {
            return body_of(model, &self.world, &self.claimed, root)
                .is_none_or(|body| self.world.motion(body) != Some(Motion::Dynamic));
        }
        self.follows.has(root) && !self.locals.has(root)
    }

    /// Adds the local bodies that are where the client does not have the place.
    fn add_beyond(&self, model: &DataModel, arranged: &Arranged, still: &mut BTreeSet<InstanceId>) {
        let Some(areas) = &self.locals.areas else {
            return;
        };
        let streams = model.service("Workspace").is_some_and(|workspace| {
            let read = model.read(workspace);
            read.flag("StreamingEnabled", false)
        });
        if !streams {
            return;
        }
        for part in &self.locals.parts {
            let root = arranged.root_of(*part);
            let at = self.solids.part(root).map(|root| root.desc.cframe.position);
            let here = at.is_some_and(|at| {
                let mut areas = areas.iter();
                areas.any(|(middle, reach)| length(sub(*middle, at)) <= *reach)
            });
            if !here && self.locals.has(root) {
                still.insert(root);
            }
        }
    }

    /// Notes that another side's word has just moved a loose body from where it was, for the
    /// step to take it there: then it shoves the local parts in its way and takes along
    /// those that lie on it, as a body that goes does and one put elsewhere does not.
    pub(crate) fn note_way(&mut self, root: InstanceId, from: CFrame) {
        let loose = |part: &Part| part.desc.motion == Motion::Dynamic;
        if self.locals.parts.is_empty() || !self.solids.part(root).is_some_and(loose) {
            return;
        }
        let to = self.solids.part(root).map(|part| part.desc.cframe.position);
        if to.is_some_and(|to| length(sub(to, from.position)) <= FURTHEST_WAY) {
            self.locals.ways.push((root, from));
        }
    }

    /// Sets the bodies of [`note_way`](Self::note_way) on their way, which takes `seconds`.
    pub(crate) fn go_ways(&mut self, seconds: f32) -> Vec<InstanceId> {
        let ways = std::mem::take(&mut self.locals.ways);
        for (root, from) in &ways {
            self.world.glide((*root).into(), *from, seconds);
        }
        ways.into_iter().map(|(root, _)| root).collect()
    }
}
