//! Steps the world and writes what moved back to the tree: places, velocities, what hangs
//! from a moved part, what fell out of the world and what touched.

use placewright_core::value::CFrame;
use placewright_core::world::PartContact;
use placewright_core::{DataModel, InstanceId, Value};

use crate::assembly;
use crate::movers::turn_motor;
use crate::solids::touch::{self, Around};
use crate::sync::{Physics, ANGULAR_VELOCITY, LINEAR_VELOCITY};
use crate::terrain::body::terrain_of;
use crate::world::{BodyId, Motion, PhysicsWorld};

impl<W: PhysicsWorld> Physics<W> {
    /// The parts welded to one something else moves, in an order they can be placed in:
    /// the part each hangs from, itself, and where it is from that.
    pub fn hanging(&self) -> &[(InstanceId, InstanceId, CFrame)] {
        &self.hanging
    }

    /// The parts the last step moved: each with where it was before and where the step
    /// put it.
    pub fn moved(&self) -> &[(InstanceId, CFrame, CFrame)] {
        &self.moved
    }

    /// Whether any part is welded to one something else moves.
    pub fn hangs(&self) -> bool {
        !self.hanging.is_empty()
    }

    /// Puts each part welded to one something else moves where that one now is. The
    /// host calls it once whatever moves those parts has; [`step`](Self::step) does it
    /// too.
    pub fn place_hanging(&self, model: &mut DataModel) {
        for (leader, part, offset) in &self.hanging {
            let Some(at) = model.read(*leader).cframe("CFrame") else {
                continue;
            };
            let place = Value::CFrame(at.times(offset));
            if model.get(*part, "CFrame").as_ref() != Ok(&place) {
                // Fails only for a part already gone, which needs nothing more.
                let _ = model.set_quietly(*part, "CFrame", place);
            }
        }
    }

    /// One scheduler step of physics: [`sync`](Self::sync), simulate `dt` seconds in
    /// [`substeps`](Self::substeps) equal parts, write each moved unanchored part's
    /// transform to its `CFrame`, and destroy each unanchored part that fell below
    /// `Workspace.FallenPartsDestroyHeight`.
    ///
    /// The writes and the destruction queue their signals; the caller flushes them as
    /// it does for any other change.
    pub fn step(&mut self, model: &mut DataModel, dt: f64) {
        self.moved.clear();
        self.solids.refresh(model);
        for motor in std::mem::take(&mut self.solids.turning) {
            if turn_motor(model, motor) {
                self.solids.turning.insert(motor);
            }
        }
        self.turn_wheels(model, dt as f32);
        self.sync(model);
        for (weld, offset) in self.welds.took.drain(..) {
            // Fails only for a weld already gone, which needs nothing more.
            let _ = model.set_unchecked_quietly(weld, assembly::HELD_AT, Value::CFrame(offset));
        }
        self.buoy();
        self.read_air(model);
        self.read_controllers(model);
        self.heard = touch::listened(model);
        self.seen_contacts.clear();
        let part = (dt / f64::from(self.substeps)) as f32;
        for substep in 0..self.substeps {
            self.constraints.solve(&mut self.world, part);
            self.movers.solve(&mut self.world, part);
            self.drive(part);
            self.press_on();
            self.blow(part);
            self.world.step(part);
            self.note_contacts(f64::from(substep + 1) * f64::from(part));
        }
        self.loads.clear();
        self.movers.tell(model, &self.world);
        let floor = model.service("Workspace").and_then(|workspace| {
            let read = model.read(workspace);
            let height = read.any_number("FallenPartsDestroyHeight");
            let height = height.filter(|_| read.flag("FallHeightEnabled", true));
            height.map(|height| height as f32)
        });
        let mut fallen = Vec::new();
        let leaves_the_rest = self.follows.leaves_the_rest();
        for (id, tracked) in &mut self.tracked {
            let now = if tracked.desc.motion == Motion::Dynamic {
                let Some(now) = self.world.transform(BodyId::Instance(*id)) else {
                    continue;
                };
                if !now.position.iter().all(|n| n.is_finite()) {
                    continue;
                }
                if !leaves_the_rest && floor.is_some_and(|floor| now.position[1] < floor) {
                    fallen.push(*id);
                    continue;
                }
                now
            } else if self.follows.has(*id)
                && !leaves_the_rest
                && floor.is_some_and(|floor| tracked.desc.cframe.position[1] < floor)
            {
                fallen.push(*id);
                continue;
            } else if tracked.placed != tracked.desc.cframe {
                // Welded to an anchored part, and put in its place.
                tracked.desc.cframe
            } else {
                continue;
            };
            if now != tracked.placed && model.set_quietly(*id, "CFrame", Value::CFrame(now)).is_ok()
            {
                self.touches
                    .fly(*id, tracked.placed, now, tracked.desc.size);
                self.moved.push((*id, tracked.placed, now));
                tracked.placed = now;
            }
            tracked.desc.cframe = now;
            if tracked.desc.motion != Motion::Dynamic {
                continue;
            }
            // The velocities, for scripts to read: written when they change, so a
            // part that has come to rest is written once more, with none.
            let body = BodyId::Instance(*id);
            let velocities = [
                (
                    LINEAR_VELOCITY,
                    self.world.linear_velocity(body),
                    &mut tracked.linear,
                ),
                (
                    ANGULAR_VELOCITY,
                    self.world.angular_velocity(body),
                    &mut tracked.angular,
                ),
            ];
            for (name, now, last) in velocities {
                let Some(now) = now.filter(|v| v.iter().all(|n| n.is_finite())) else {
                    continue;
                };
                if *last != Some(now) && model.set_quietly(*id, name, Value::Vector3(now)).is_ok() {
                    *last = Some(now);
                }
            }
        }
        for id in fallen {
            self.tracked.remove(&id);
            self.world.remove(BodyId::Instance(id));
            destroy_fallen(model, id);
        }
        self.place_hanging(model);
    }

    /// Notes who struck whom in the part of a step just made, `time` seconds into it.
    fn note_contacts(&mut self, time: f64) {
        if self.heard.is_empty() && self.watched.is_empty() {
            return;
        }
        // A character's capsule stands for no part: its limbs are what touches.
        let part = |body: BodyId| match body {
            BodyId::Instance(id) if !self.claimed.contains(&id) => Some(id),
            _ => None,
        };
        let wanted = |body: BodyId| {
            part(body).is_some_and(|id| self.heard.contains(&id) || self.watched.contains(&id))
        };
        for contact in self.world.contacts(&wanted) {
            let [Some(one), Some(two)] = contact.bodies.map(part) else {
                continue;
            };
            if self.heard.contains(&one) || self.heard.contains(&two) {
                self.touches.strike(one, two);
            }
            if self.watched.contains(&one) || self.watched.contains(&two) {
                self.seen_contacts.push(PartContact {
                    parts: [one, two],
                    time,
                    point: contact.point,
                    normal: contact.normal,
                    velocity: contact.velocity,
                    area: contact.area,
                });
            }
        }
    }

    /// Finds which parts began or ceased to touch since the last time and queues
    /// `Touched` and `TouchEnded` for whoever listens. The host calls it once a step,
    /// when every part, the limbs of characters among them, is where the step put it.
    pub fn touch(&mut self, model: &mut DataModel) {
        self.solids.refresh(model);
        let terrain = terrain_of(model);
        let world = &self.world;
        let around = Around {
            limbs: &self.claimed,
            terrain,
            on_ground: &|solid, within| {
                let ground = terrain.map(BodyId::Instance);
                ground.is_some_and(|ground| world.is_near(ground, &solid.form(), within))
            },
        };
        self.solids
            .touch(model, &mut self.touches, &self.heard, &around);
    }

    /// Whether anything listens for touches, so that [`touch`](Self::touch) has work.
    pub fn is_heard(&self) -> bool {
        !self.heard.is_empty()
    }
}

/// Destroys a part that fell out of the world, and each model it leaves with no part.
fn destroy_fallen(model: &mut DataModel, id: InstanceId) {
    let mut holder = model.parent(id).ok().flatten();
    // Fails only for an instance already gone, which needs nothing more.
    let _ = model.destroy(id);
    while let Some(above) = holder {
        if model.class_name(above).ok().as_deref() != Some("Model") {
            return;
        }
        let below = model.descendants(above).unwrap_or_default();
        if below
            .iter()
            .any(|id| model.is_a(*id, crate::solids::PART_CLASS) == Ok(true))
        {
            return;
        }
        holder = model.parent(above).ok().flatten();
        let _ = model.destroy(above);
    }
}
