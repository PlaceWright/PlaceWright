//! The hinges a `VehicleSeat` finds and turns.
//!
//! A hinge is a `Rotate` joint, or one of its kin, between what the seat is rigidly
//! joined to and something else, which is a wheel. A wheel is turned so that a vehicle
//! that rolls on it goes at the speed asked for, and those on one side faster than
//! those on the other to steer.

use std::collections::BTreeMap;

use placewright_core::humanoid;
use placewright_core::value::vector::{direction, dot};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId};

use crate::sync::Physics;
use crate::world::PhysicsWorld;

/// The seat that is driven.
const SEAT: &str = "VehicleSeat";

/// The joints with a hinge.
const HINGES: [&str; 3] = ["Rotate", "RotateP", "RotateV"];

/// How far along the seat's side an axle must lie to be a wheel's and not that of
/// something that steers.
const LEVEL: f32 = 0.5;

/// How fast each hinge of a driven seat now turns, in radians a second.
pub(crate) type Wheels = BTreeMap<InstanceId, f32>;

/// One hinge of a vehicle.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hinge {
    pub(crate) id: InstanceId,
    /// The part that is no part of what the seat is on, and whether it is the second.
    wheel: InstanceId,
    second: bool,
}

impl<W: PhysicsWorld> Physics<W> {
    /// The hinges between what a seat is rigidly joined to and other parts.
    pub(crate) fn hinges(&mut self, model: &DataModel, seat: InstanceId) -> Vec<Hinge> {
        self.solids.refresh(model);
        if self.solids.part(seat).is_none() {
            return Vec::new();
        }
        let joints = self.solids.joints(model);
        let own = joints.lot(seat);
        let mut found = Vec::new();
        for id in HINGES.iter().flat_map(|class| model.instances_of(class)) {
            let read = model.read(id);
            let part = |name: &str| read.instance_of(name, "BasePart");
            let (Some(one), Some(two)) = (part("Part0"), part("Part1")) else {
                continue;
            };
            let works = joints.of(one).any(|joint| joint.id == id);
            let on = [one, two].map(|part| joints.lot(part) == own);
            if works && on[0] != on[1] {
                found.push(Hinge {
                    id,
                    wheel: if on[0] { two } else { one },
                    second: on[0],
                });
            }
        }
        found
    }

    /// Brings the wheels of every driven `VehicleSeat` on towards the speed its driver
    /// asks for.
    pub(crate) fn turn_wheels(&mut self, model: &DataModel, dt: f32) {
        let seats: Vec<InstanceId> = model.instances_of(SEAT).collect();
        let last = std::mem::take(&mut self.wheels);
        for seat in seats {
            let read = model.read(seat);
            if read.flag("Disabled", false) {
                continue;
            }
            let [throttle, steer] =
                ["ThrottleFloat", "SteerFloat"].map(|name| read.number(name, 0.0).clamp(-1.0, 1.0));
            let idle = throttle == 0.0 && steer == 0.0;
            if idle && !is_driven(model, seat) {
                continue;
            }
            let Some(at) = read.cframe("CFrame") else {
                continue;
            };
            let goal = throttle * read.number("MaxSpeed", 25.0);
            let turn = steer * read.number("TurnSpeed", 1.0);
            let faster = read.number("Torque", 10.0).max(0.0) * dt;
            let right = at.right_vector();
            let wheels: Vec<Wheel> = self
                .hinges(model, seat)
                .into_iter()
                .filter_map(|hinge| self.wheel(model, &hinge, right))
                .collect();
            let count = wheels.len().max(1) as f32;
            let middle = wheels.iter().map(|wheel| wheel.side).sum::<f32>() / count;
            for wheel in wheels {
                // The outer wheels go further round a bend.
                let wanted = goal - turn * (wheel.side - middle);
                let step = faster / wheel.radius;
                let wanted = wanted / wheel.radius * wheel.sign;
                let now = last.get(&wheel.id).copied().unwrap_or(0.0);
                let next = now + (wanted - now).clamp(-step, step);
                self.wheels.insert(wheel.id, next);
            }
        }
    }

    fn wheel(&self, model: &DataModel, hinge: &Hinge, right: [f32; 3]) -> Option<Wheel> {
        let part = &self.solids.part(hinge.wheel)?.desc;
        let read = model.read(hinge.id);
        let first = model.read(read.instance("Part0")?).cframe("CFrame")?;
        let on = read.cframe("C0").unwrap_or(CFrame::IDENTITY);
        let axle = direction(first.times(&on).back_vector())?;
        let along = dot(axle, right);
        if along.abs() < LEVEL {
            return None;
        }
        // Across the axle, the wheel is as big as its widest.
        let own = part.cframe.vector_to_object(axle).map(f32::abs);
        let thin = (0..3).max_by(|a, b| own[*a].total_cmp(&own[*b]))?;
        let across = (0..3).filter(|axis| *axis != thin);
        let radius = across.map(|axis| part.size[axis]).fold(0.05, f32::max) / 2.0;
        // Rolling forwards is a turn about the way to the left.
        let forwards = if along < 0.0 { 1.0 } else { -1.0 };
        Some(Wheel {
            id: hinge.id,
            side: dot(part.cframe.position, right),
            radius,
            sign: if hinge.second { forwards } else { -forwards },
        })
    }
}

/// Whether someone sits in a seat.
fn is_driven(model: &DataModel, seat: InstanceId) -> bool {
    matches!(
        model.find_first_child(seat, humanoid::SEAT_WELD),
        Ok(Some(_))
    )
}

/// A hinge that turns a wheel.
struct Wheel {
    id: InstanceId,
    /// How far to the right the wheel is.
    side: f32,
    radius: f32,
    /// Which way the hinge turns when the vehicle goes forwards.
    sign: f32,
}
