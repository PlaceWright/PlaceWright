//! The constraints between parts: read from the tree at each step, and turned into the
//! world's joints and forces before each part of one.
//!
//! [`spec`] reads what each constraint asks for. [`solve`] turns one into joints and
//! forces from where its two attachments are now; [`rows`] has the joints several of
//! them share.

pub(crate) mod chains;
mod rows;
mod solve;
mod spec;

use std::collections::{BTreeMap, BTreeSet};

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use crate::local::Locals;
use crate::world::{BodyId, JointDesc, JointId, Motion, PhysicsWorld};
use solve::Slot;
pub(crate) use solve::{arc, turn_between};
use spec::{Asked, End, Spec};

/// The most joints one constraint makes.
const MOST_JOINTS: usize = 8;

/// How far, in studs, an attachment moved from outside must go to wake what a
/// constraint holds to it.
const NUDGE: f32 = 1e-4;

/// One constraint at work.
#[derive(Debug)]
struct Active {
    spec: Spec,
    /// The step that last saw it.
    seen: u64,
    /// What it remembers from one part of a step to the next.
    slots: [Slot; 4],
    /// The joints it has in the world.
    joints: [Option<JointDesc>; MOST_JOINTS],
    /// Where its attachments were when last looked at.
    last: Option<[CFrame; 2]>,
    /// Whether its bodies are to be woken.
    wake: bool,
}

/// Every constraint of a world.
#[derive(Debug, Default)]
pub(crate) struct Constraints {
    active: BTreeMap<InstanceId, Active>,
    /// What each constraint in the tree asks for, with the revision of its settings
    /// that was read and the step that last saw it.
    known: BTreeMap<InstanceId, (u64, Option<Asked>, u64)>,
    /// Those of them that only this side has.
    pub(crate) local: BTreeSet<InstanceId>,
    /// Whether one of those came since this was last taken back.
    pub(crate) local_came: bool,
    pass: u64,
}

impl Constraints {
    /// Brings the constraints up to date with the tree: those enabled among `all`
    /// whose attachments are on parts the world has. `claimed` are the parts something
    /// else moves: one is held through the body of its character, if it has one. `locals`
    /// says which only this side has.
    pub(crate) fn read(
        &mut self,
        model: &DataModel,
        workspace: InstanceId,
        world: &mut impl PhysicsWorld,
        claimed: &BTreeSet<InstanceId>,
        locals: &Locals,
    ) {
        self.pass += 1;
        let mut passing = BTreeSet::new();
        let under = |id: &InstanceId| model.is_descendant_of(*id, workspace) == Ok(true);
        for id in model.instances_of("NoCollisionConstraint").filter(under) {
            passing.extend(pair(model, world, claimed, id));
        }
        let all = spec::CLASSES
            .iter()
            .flat_map(|class| model.instances_of(class).map(move |id| (*class, id)));
        for (class, id) in all.filter(|(_, id)| under(id)) {
            let id = &id;
            let end = |attachment| seat(model, world, claimed, attachment);
            let revision = model.settings_revision(*id).unwrap_or_default();
            let known = self.known.entry(*id).or_insert_with(|| {
                if locals.is_own(model, *id) {
                    self.local.insert(*id);
                    self.local_came = true;
                }
                (u64::MAX, None, 0)
            });
            if known.0 != revision {
                *known = (revision, spec::asked(model, *id, class), 0);
            }
            known.2 = self.pass;
            let Some(spec) = known.1.and_then(|asked| spec::spec(&asked, &end)) else {
                continue;
            };
            let moves = |end: &End| {
                end.body
                    .is_some_and(|body| world.motion(body) == Some(Motion::Dynamic))
            };
            if !spec.ends.iter().any(moves) {
                continue;
            }
            match self.active.get_mut(id) {
                Some(active) => {
                    active.seen = self.pass;
                    if active.spec != spec {
                        active.wake = true;
                        active.spec = spec;
                    }
                }
                None => {
                    self.active.insert(
                        *id,
                        Active {
                            spec,
                            seen: self.pass,
                            slots: Default::default(),
                            joints: [None; MOST_JOINTS],
                            last: None,
                            wake: true,
                        },
                    );
                }
            }
        }
        let pass = self.pass;
        self.known.retain(|id, (_, _, seen)| {
            let keep = *seen == pass;
            if !keep {
                self.local.remove(id);
            }
            keep
        });
        self.active.retain(|id, active| {
            let keep = active.seen == pass;
            if !keep {
                for (index, joint) in active.joints.iter().enumerate() {
                    if joint.is_some() {
                        world.remove_joint(JointId(*id, index as u8));
                    }
                }
                // What a mover held up falls.
                for body in active.spec.ends.iter().filter_map(|end| end.body) {
                    world.wake(body);
                }
            }
            keep
        });
        world.set_passing(passing);
    }

    /// Gives the world the joints and forces of its next step, `dt` seconds long.
    pub(crate) fn solve(&mut self, world: &mut impl PhysicsWorld, dt: f32) {
        for (id, active) in &mut self.active {
            let frames = active.spec.ends.map(|end| match end.body {
                Some(body) => world.transform(body).map(|at| at.times(&end.local)),
                None => Some(end.local),
            });
            let [Some(first), Some(second)] = frames else {
                continue;
            };
            let frames = [first, second];
            let bodies = active.spec.ends.map(|end| end.body);
            let rests = bodies
                .iter()
                .flatten()
                .all(|body| world.motion(*body) != Some(Motion::Dynamic) || world.is_asleep(*body));
            if rests {
                let nudged = active.last.is_none_or(|last| {
                    last.iter().zip(&frames).any(|(last, now)| {
                        last.position
                            .iter()
                            .chain(last.rotation.iter().flatten())
                            .zip(now.position.iter().chain(now.rotation.iter().flatten()))
                            .any(|(last, now)| (last - now).abs() > NUDGE)
                    })
                });
                if !(nudged || active.wake) {
                    continue;
                }
                active.wake = true;
            }
            active.last = Some(frames);
            let out = solve::solve(&active.spec, &mut active.slots, frames, world, dt);
            let wake = std::mem::take(&mut active.wake) || out.busy;
            if wake {
                for body in bodies.into_iter().flatten() {
                    world.wake(body);
                }
            }
            for (index, (had, wanted)) in active.joints.iter_mut().zip(out.joints).enumerate() {
                let joint = JointId(*id, index as u8);
                match wanted {
                    Some(desc) if *had != Some(desc) => world.set_joint(joint, &desc, false),
                    None if had.is_some() => {
                        world.remove_joint(joint);
                    }
                    _ => {}
                }
                *had = wanted;
            }
            for push in out.pushes.into_iter().flatten() {
                world.add_force(push.body, push.force, push.point, push.torque);
            }
        }
    }
}

/// The two parts of an enabled `NoCollisionConstraint`.
fn pair(
    model: &DataModel,
    world: &impl PhysicsWorld,
    claimed: &BTreeSet<InstanceId>,
    id: InstanceId,
) -> Option<(BodyId, BodyId)> {
    let read = model.read(id);
    if !read.flag("Enabled", true) {
        return None;
    }
    let part = |name: &str| body_of(model, world, claimed, read.instance(name)?);
    Some((part("Part0")?, part("Part1")?))
}

/// The body a part is in. A character is one body, its root part's, which stands
/// upright however the part is turned.
pub(crate) fn body_of(
    model: &DataModel,
    world: &impl PhysicsWorld,
    claimed: &BTreeSet<InstanceId>,
    part: InstanceId,
) -> Option<BodyId> {
    let own = BodyId::Instance(part);
    if !claimed.contains(&part) || world.contains(own) {
        return world.contains(own).then_some(own);
    }
    let siblings = model.children(model.parent(part).ok()??).ok()?;
    siblings
        .into_iter()
        .filter(|sibling| claimed.contains(sibling))
        .map(BodyId::Instance)
        .find(|body| world.contains(*body))
}

/// What an attachment is held by: the body of its part, or the world for one in the
/// terrain. `None` for one on nothing the world has.
fn seat(
    model: &DataModel,
    world: &impl PhysicsWorld,
    claimed: &BTreeSet<InstanceId>,
    attachment: InstanceId,
) -> Option<End> {
    let (part, local) = placewright_core::constraint::seat(model, attachment)?;
    let Some(part) = part else {
        return Some(End { body: None, local });
    };
    let body = body_of(model, world, claimed, part)?;
    if !claimed.contains(&part) {
        return Some(End {
            body: Some(body),
            local,
        });
    }
    let at = model.read(part).cframe("CFrame")?;
    Some(End {
        body: Some(body),
        local: world.transform(body)?.inverse().times(&at).times(&local),
    })
}
