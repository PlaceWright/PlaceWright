//! Brings one body up to date with the parts the tree says it is made of.

use std::collections::BTreeSet;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use crate::sync::{Physics, Tracked, ANGULAR_VELOCITY, LINEAR_VELOCITY};
use crate::world::{BodyId, BoxDesc, MemberDesc, Motion, PhysicsWorld};

/// How far apart, in studs or as a share of a turn, two places of a part are when a
/// joint's owner and the world put it there each in their own way.
const SAME_PLACE: f32 = 1e-3;

impl<W: PhysicsWorld> Physics<W> {
    /// Brings one body up to date with the tree: the parts welded into it, the root
    /// first, each with where it is from the root.
    pub(crate) fn mirror(
        &mut self,
        model: &DataModel,
        members: &[(InstanceId, CFrame)],
        turned: &BTreeSet<InstanceId>,
    ) {
        let root = members[0].0;
        let mut parts = Vec::with_capacity(members.len());
        for (id, _) in members {
            let Some(mut part) = self.solids.part(*id).copied() else {
                return;
            };
            // What another side simulates is one body as here, and stands where that side
            // has it.
            if self.is_theirs(*id) {
                part.desc.motion = Motion::Fixed;
            }
            parts.push(part);
        }
        let lone = members.len() == 1;
        // A part a script moved takes the whole body along.
        let moved = members.iter().zip(&parts).find_map(|((id, offset), part)| {
            let last = self.tracked.get(id)?;
            let now = part.desc.cframe;
            // One moved in its body was not moved with it, and where a motor's owner
            // puts a part is where it is but for the last digit.
            let same = last.placed == now
                || (!lone && self.reseated.contains(id))
                || (turned.contains(id) && near(&last.placed, &now));
            (!same).then(|| {
                if lone {
                    now
                } else {
                    now.times(&offset.inverse())
                }
            })
        });
        let carried = members.iter().any(|(id, _)| self.carried.contains(id));
        let known = self.tracked.get(&root);
        let origin = moved
            .or_else(|| known.map(|root| root.desc.cframe))
            .unwrap_or(parts[0].desc.cframe);
        let mut changed = moved.is_some() || known.is_none_or(|root| root.members != members.len());
        let motion = parts[0].desc.motion;
        let mut wanted = Vec::with_capacity(members.len());
        for ((id, offset), part) in members.iter().zip(&parts) {
            let last = self.tracked.get(id);
            let same_place = last.is_some_and(|last| last.root == root && last.offset == *offset);
            let cframe = match last {
                Some(last) if moved.is_none() && same_place => last.desc.cframe,
                _ if lone => origin,
                _ => origin.times(offset),
            };
            let desc = BoxDesc {
                cframe,
                motion,
                ..part.desc
            };
            let massless = part.massless && *id != root;
            changed |= !same_place
                || last.is_none_or(|last| last.desc != desc || last.massless != massless);
            wanted.push(MemberDesc {
                id: (*id).into(),
                desc,
                massless,
            });
        }
        let from = known.map(|root| root.desc.cframe);
        if changed {
            self.world.set_assembly(&wanted);
        }
        if let Some(from) = from.filter(|_| motion == Motion::Fixed && moved.is_some()) {
            self.note_way(root, from);
        }
        for (((id, offset), wanted), part) in members.iter().zip(&wanted).zip(&parts) {
            let placed = part.desc.cframe;
            if let Some(last) = self.tracked.get(id).filter(|_| carried) {
                self.touches.fly(*id, last.placed, placed, part.desc.size);
            } else if moved.is_some() && placed != wanted.desc.cframe {
                self.leapt.insert(*id);
            }
            let tracked = self.tracked.entry(*id).or_insert(Tracked {
                desc: wanted.desc,
                massless: wanted.massless,
                root,
                offset: *offset,
                members: 0,
                placed,
                linear: None,
                angular: None,
            });
            tracked.desc = wanted.desc;
            tracked.massless = wanted.massless;
            tracked.root = root;
            tracked.offset = *offset;
            tracked.members = if *id == root { members.len() } else { 0 };
            tracked.placed = placed;
            if motion == Motion::Dynamic {
                self.moving.insert(*id);
            } else {
                self.moving.remove(id);
                if placed != wanted.desc.cframe {
                    self.unsettled.insert(*id);
                }
            }
        }
        if motion != Motion::Dynamic {
            // The surface of an anchored part given a velocity moves; the part stays.
            for ((id, _), part) in members.iter().zip(&parts) {
                // Let go, it goes on as fast as the tree says.
                if let Some(tracked) = self.tracked.get_mut(id) {
                    (tracked.linear, tracked.angular) = (None, None);
                }
                let [linear, angular] = part.belt;
                self.world.set_belt((*id).into(), linear, angular);
            }
            return;
        }
        // A velocity a script set is the body's from now on. One that was never read is
        // taken only if it is not zero, so a part at rest that is replaced keeps what it
        // was doing. The root's own counts before the others'.
        for (id, _) in members.iter().rev() {
            let Some(tracked) = self.tracked.get_mut(id) else {
                continue;
            };
            let body = BodyId::Instance(*id);
            let read = |name: &str| model.read(*id).finite_vector(name);
            if let Some(linear) = read(LINEAR_VELOCITY) {
                if tracked
                    .linear
                    .map_or(linear != [0.0; 3], |last| last != linear)
                {
                    self.world.set_linear_velocity(body, linear);
                }
                tracked.linear = Some(linear);
            }
            if let Some(angular) = read(ANGULAR_VELOCITY) {
                if tracked
                    .angular
                    .map_or(angular != [0.0; 3], |last| last != angular)
                {
                    self.world.set_angular_velocity(body, angular);
                }
                tracked.angular = Some(angular);
            }
        }
    }
}

/// Whether two places are one but for rounding.
fn near(one: &CFrame, two: &CFrame) -> bool {
    let numbers = |at: &CFrame| {
        let turn = at.rotation.into_iter().flatten();
        at.position.into_iter().chain(turn).collect::<Vec<f32>>()
    };
    let (one, two) = (numbers(one), numbers(two));
    one.iter()
        .zip(&two)
        .all(|(a, b)| (a - b).abs() <= SAME_PLACE)
}
