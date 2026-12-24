//! Seats: who sits down in a `Seat` or a `VehicleSeat`, and who gets up.
//!
//! A character that touches a free seat is put in it: a weld named `SeatWeld` holds its
//! root part, the seat's `Occupant` and the `Humanoid`'s `SeatPart` and `Sit` say so,
//! and whoever moves the character has it sit from then on. It gets up when that side
//! says it is no longer `Seated`, as it is after a jump, or when anything here takes
//! away what holds it.

use std::collections::BTreeMap;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

use crate::touch::{Solid, Touchers};

/// The classes a character can sit in.
pub const CLASSES: [&str; 2] = ["Seat", "VehicleSeat"];

/// How far over the top of the seat the underside of the root part is, in studs: about
/// the thickness of a leg.
pub const LEG_ROOM: f32 = 0.5;

/// How long after getting up a character is not taken by a seat again, in seconds.
pub const STAND_SECONDS: f64 = 3.0;

/// One character in a seat.
#[derive(Debug)]
struct Rider {
    humanoid: InstanceId,
    weld: InstanceId,
    /// How often it had sat down before this: once more, and its mover knows.
    seated: u32,
    /// How high its root part was when last seen.
    height: f32,
}

/// Keeps a character that is made larger or smaller as far above its seat as it was.
fn keep_above(model: &mut DataModel, rider: &mut Rider) {
    let Some((_, root)) = humanoid::root_part(model, rider.humanoid) else {
        return;
    };
    let height = model.read(root).vector("Size").unwrap_or_default()[1];
    let more = height - std::mem::replace(&mut rider.height, height);
    let held = model.read(rider.weld).cframe("C0");
    if let Some(mut at) = held.filter(|_| more != 0.0) {
        at.position[1] += more / 2.0;
        // Fails only for a weld that is gone, which holds nothing.
        let _ = model.set(rider.weld, "C0", Value::CFrame(at));
    }
}

/// The seats of the place, and who sits in them.
#[derive(Debug, Default)]
pub(crate) struct Seats {
    riders: BTreeMap<InstanceId, Rider>,
    /// When each character that got up may be taken by a seat again.
    standing: BTreeMap<InstanceId, f64>,
}

impl Seats {
    /// `Seat:Sit(humanoid)`, and what touching the seat does. Nothing for a seat that
    /// is taken or off, or a character that has no root part, sits, or may not.
    pub(crate) fn sit(
        &mut self,
        model: &mut DataModel,
        seat: InstanceId,
        humanoid: InstanceId,
    ) -> Result<bool, Error> {
        let Some((_, root)) = humanoid::root_part(model, humanoid) else {
            return Ok(false);
        };
        let size = |part| model.read(part).vector("Size").unwrap_or_default();
        let height = size(root)[1];
        let up = size(seat)[1] / 2.0 + LEG_ROOM + height / 2.0;
        if self.riders.contains_key(&seat)
            || model.read(seat).flag("Disabled", false)
            || humanoid::seat_of(model, humanoid).is_some()
            || humanoid::state(model, humanoid) == HumanoidState::Dead
            || !humanoid::state_enabled(model, humanoid, HumanoidState::Seated)
        {
            return Ok(false);
        }
        let weld = model.create("Weld")?;
        for (name, value) in [
            ("Name", Value::string(humanoid::SEAT_WELD)),
            ("Part0", Value::Instance(Some(seat))),
            ("Part1", Value::Instance(Some(root))),
            ("C0", Value::CFrame(CFrame::from_position([0.0, up, 0.0]))),
        ] {
            model.set(weld, name, value)?;
        }
        model.set_parent(weld, Some(seat))?;
        let seated = humanoid::observed(model, humanoid).seated.get();
        model.set_unchecked(seat, "Occupant", Value::Instance(Some(humanoid)))?;
        model.set_unchecked(humanoid, "SeatPart", Value::Instance(Some(seat)))?;
        model.set(humanoid, "Sit", Value::Bool(true))?;
        self.riders.insert(
            seat,
            Rider {
                humanoid,
                weld,
                seated,
                height,
            },
        );
        Ok(true)
    }

    /// One step: those that got up, then those that sat down.
    pub(crate) fn step(&mut self, model: &mut DataModel, now: f64, touchers: &Touchers) {
        let gone: Vec<InstanceId> = self
            .riders
            .iter()
            .filter(|(seat, rider)| !sits(model, **seat, rider))
            .map(|(seat, _)| *seat)
            .collect();
        for seat in gone {
            if let Some(rider) = self.riders.remove(&seat) {
                stand(model, seat, &rider);
                self.standing.insert(rider.humanoid, now + STAND_SECONDS);
            }
        }
        self.standing.retain(|_, until| *until > now);

        for rider in self.riders.values_mut() {
            keep_above(model, rider);
        }

        let seats: Vec<(InstanceId, Solid)> = free_seats(model)
            .into_iter()
            .filter(|seat| !self.riders.contains_key(seat))
            .filter_map(|seat| Some((seat, Solid::of(model, seat)?)))
            .collect();
        if seats.is_empty() {
            return;
        }
        for toucher in touchers.all(model) {
            let humanoid = toucher.humanoid;
            let on_its_feet = !model.read(humanoid).flag("Sit", false)
                && !model.read(humanoid).flag("PlatformStand", false)
                && !model.read(toucher.root).flag("Anchored", false);
            if !on_its_feet || self.standing.contains_key(&humanoid) {
                continue;
            }
            let own = |seat| model.is_descendant_of(seat, toucher.character) == Ok(true);
            let touched = seats.iter().find(|(seat, solid)| {
                touchers.touches(model, toucher, *seat, solid) && !own(*seat)
            });
            if let Some((seat, _)) = touched {
                // Fails only for a tree without the class of the weld.
                let _ = self.sit(model, *seat, humanoid);
            }
        }
    }
}

/// The seats under `Workspace` that take someone who touches them.
fn free_seats(model: &DataModel) -> Vec<InstanceId> {
    let Some(workspace) = model.service("Workspace") else {
        return Vec::new();
    };
    let mut seats = Vec::new();
    for class in CLASSES {
        seats.extend(model.instances_of(class));
    }
    seats.retain(|seat| {
        let read = model.read(*seat);
        !read.flag("Disabled", false)
            && read.flag("CanTouch", true)
            && model.is_descendant_of(*seat, workspace) == Ok(true)
    });
    seats
}

/// Whether the seat still holds its rider.
fn sits(model: &DataModel, seat: InstanceId, rider: &Rider) -> bool {
    let there = |id| matches!(model.parent(id), Ok(Some(_)));
    let state = humanoid::state(model, rider.humanoid);
    let sat = humanoid::observed(model, rider.humanoid).seated.get() != rider.seated;
    let workspace = model.service("Workspace");
    let in_place = workspace.is_some_and(|w| model.is_descendant_of(seat, w) == Ok(true));
    in_place
        && !model.read(seat).flag("Disabled", false)
        && there(rider.humanoid)
        && there(rider.weld)
        && humanoid::seat_of(model, rider.humanoid) == Some(seat)
        && model.read(rider.humanoid).flag("Sit", false)
        && state != HumanoidState::Dead
        && (!sat || state == HumanoidState::Seated)
}

/// Takes away what says a character sits.
fn stand(model: &mut DataModel, seat: InstanceId, rider: &Rider) {
    // Each fails only for an instance that is gone.
    let nobody = Value::Instance(None);
    let _ = model.destroy(rider.weld);
    let _ = model.set_unchecked(seat, "Occupant", nobody.clone());
    if model.read(rider.humanoid).instance("SeatPart") == Some(seat) {
        let _ = model.set_unchecked(rider.humanoid, "SeatPart", nobody);
    }
    let _ = model.set(rider.humanoid, "Sit", Value::Bool(false));
    if model.is_a(seat, "VehicleSeat") == Ok(true) {
        for name in ["ThrottleFloat", "SteerFloat"] {
            let _ = model.set(seat, name, Value::Number(0.0));
        }
    }
}
