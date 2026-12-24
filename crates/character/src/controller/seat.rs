//! Sitting: in a seat, which carries the character, and on the ground.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::value::vector::add;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::{BodyId, PhysicsWorld};

use super::body::{Body, Form};
use super::walk::{enter, jump_speed, Tick};

/// The class of the seat that is driven.
const VEHICLE_SEAT: &str = "VehicleSeat";

/// One step of a character that sits: true if a seat holds it, and nothing else moves
/// it then. A jump gets it up, and so does `Sit` set to false; the seat's weld is the
/// other side's to take away. One that sits with no seat sits on the ground, and walks
/// nowhere.
pub(super) fn sit<W: PhysicsWorld>(
    model: &mut DataModel,
    world: &mut W,
    humanoid: InstanceId,
    body: &mut Body,
    tick: &Tick,
    before: HumanoidState,
) -> bool {
    let seat = humanoid::seat_of(model, humanoid);
    let weld = seat.and_then(|seat| humanoid::seat_weld(model, seat, body.root));
    if body.left_seat != weld {
        body.left_seat = None;
    }
    let held = seat.zip(weld.filter(|weld| body.left_seat != Some(*weld)));
    let read = model.read(humanoid);
    let (jump, sits) = (read.flag("Jump", false), read.flag("Sit", false));
    let evaluates = read.flag("EvaluateStateMachine", true);
    let may_jump = humanoid::state_enabled(model, humanoid, HumanoidState::Jumping);
    let Some((seat, weld)) = held else {
        if body.form == Form::Seated {
            if let Some(at) = model.read(body.root).cframe("CFrame") {
                body.reform(world, Form::Upright, &at);
            }
            let _ = model.set(humanoid, "Sit", Value::Bool(false));
            enter(model, humanoid, body, HumanoidState::GettingUp);
        } else if !evaluates {
            // Its states are for scripts to set.
            return false;
        } else if body.state == HumanoidState::Seated {
            if !sits && before != HumanoidState::Seated {
                let _ = model.set(humanoid, "Sit", Value::Bool(true));
            } else if !sits {
                enter(model, humanoid, body, HumanoidState::GettingUp);
            } else if jump && may_jump {
                let _ = model.set(humanoid, "Sit", Value::Bool(false));
            }
        } else if sits && humanoid::state_enabled(model, humanoid, HumanoidState::Seated) {
            enter(model, humanoid, body, HumanoidState::Seated);
        }
        if body.state == HumanoidState::Seated {
            body.way = [0.0; 3];
        }
        return false;
    };

    let id = BodyId::Instance(body.root);
    if body.form != Form::Seated {
        world.remove(id);
        body.form = Form::Seated;
        body.rise = None;
        body.tilt = 0.0;
        enter(model, humanoid, body, HumanoidState::Seated);
        let _ = model.set(humanoid, "Sit", Value::Bool(true));
        let air = Value::enum_item("Material", 1792);
        let _ = model.set_unchecked(humanoid, "FloorMaterial", air);
        return true;
    }
    let asked = body.state;
    let jump = (jump && may_jump) || asked == HumanoidState::Jumping;
    if jump || !sits || asked != HumanoidState::Seated {
        body.left_seat = Some(weld);
        let _ = model.set(humanoid, "Sit", Value::Bool(false));
        let _ = model.set(humanoid, "Jump", Value::Bool(false));
        let Some(at) = model.read(body.root).cframe("CFrame") else {
            return true;
        };
        body.reform(world, Form::Upright, &at);
        let leap = if jump {
            jump_speed(model, humanoid, tick.gravity)
        } else {
            0.0
        };
        world.set_linear_velocity(id, add(body.written_velocity, [0.0, leap, 0.0]));
        let next = if jump {
            HumanoidState::Jumping
        } else {
            HumanoidState::GettingUp
        };
        enter(model, humanoid, body, next);
        return true;
    }
    drive_seat(model, seat, body.way);
    true
}

/// Steers a `VehicleSeat` by the way its driver walks: along the seat is the throttle,
/// across it the steering.
fn drive_seat(model: &mut DataModel, seat: InstanceId, way: [f32; 3]) {
    if !model.is_a(seat, VEHICLE_SEAT).unwrap_or(false) {
        return;
    }
    let Some(at) = model.read(seat).cframe("CFrame") else {
        return;
    };
    let [right, _, back] = at.vector_to_object(way);
    for (name, value) in [("ThrottleFloat", -back), ("SteerFloat", right)] {
        let value = if value.abs() < 0.05 { 0.0 } else { value };
        let value = Value::Number(f64::from(value.clamp(-1.0, 1.0)));
        if model.get(seat, name).as_ref() != Ok(&value) {
            let _ = model.set(seat, name, value);
        }
    }
}
