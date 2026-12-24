//! What a `ControllerManager` does: it moves the assembly of its `RootPart` by forces,
//! as the one of its controllers that is active says.
//!
//! What the tree says is read once a step, and the forces are worked out anew for each
//! part of it. A place with no manager has nothing to read.

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::sensor::{self, Sensed};
use placewright_core::value::vector::{
    add, along, angle_about, cross, direction, dot, length, scale, sub,
};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::constraint::{arc, body_of, turn_between};
use crate::sync::Physics;
use crate::world::{BodyId, Motion, PhysicsWorld};

type Triple = [f32; 3];

/// How fast an error in height, in turn or in the hold on a ladder is taken out, per
/// second: each second it would shrink by this many times its size.
const HEIGHT_GAIN: f32 = 20.0;
const TURN_GAIN: f32 = 50.0;
const HOLD_GAIN: f32 = 10.0;

/// The most a `GroundController` pushes a body up with, in studs per second squared: a
/// long fall is caught within the height it is held at.
const LIFT: f32 = 4000.0;

/// How far before its front a climbing part has what it climbs, in studs.
const CLIMB_GAP: f32 = 0.5;

/// How long a swimmer takes to reach its speed, in seconds.
const SWIM_SECONDS: f32 = 0.2;

/// A floor or a ladder under a controller.
#[derive(Clone, Copy, Debug)]
struct Hold {
    point: Triple,
    normal: Triple,
    /// How it moves there.
    velocity: Triple,
    /// Its body, if that can be pushed.
    body: Option<BodyId>,
}

/// How strongly and how fast a body is turned.
#[derive(Clone, Copy, Debug)]
struct Turning {
    torque: f32,
    speed: f32,
}

/// What the active controller asks for.
#[derive(Clone, Copy, Debug)]
enum Kind {
    Ground {
        floor: Hold,
        offset: f32,
        friction: f32,
        /// How fast its speed may change, if there is a limit.
        rate: Option<f32>,
        balance: Turning,
        turn: Turning,
    },
    Air {
        force: f32,
        keeps: bool,
        keeps_spin: bool,
        balance: Turning,
        turn: Turning,
    },
    Climb {
        ladder: Hold,
        force: f32,
        balance: Turning,
    },
    Swim {
        pitch: Turning,
        roll: Turning,
    },
}

/// One manager at work.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Drive {
    body: BodyId,
    /// The root part as the body sees it, and its size.
    part: CFrame,
    size: Triple,
    up: Triple,
    facing: Triple,
    /// The velocity asked for.
    velocity: Triple,
    /// The fastest it goes.
    top: f32,
    rigid: bool,
    kind: Kind,
}

impl<W: PhysicsWorld> Physics<W> {
    /// Reads every `ControllerManager` whose assembly this side simulates, and says of
    /// each controller whether it is active.
    pub(crate) fn read_controllers(&mut self, model: &mut DataModel) {
        self.drives.clear();
        let managers: Vec<InstanceId> = model.instances_of(sensor::MANAGER).collect();
        for manager in managers {
            let active = model.read(manager).instance("ActiveController");
            let active = active.filter(|id| {
                model.parent(*id) == Ok(Some(manager))
                    && model.is_a(*id, "ControllerBase") == Ok(true)
            });
            let works = active.is_some_and(|active| self.read_manager(model, manager, active));
            for id in model.children(manager).unwrap_or_default() {
                let now = works && active == Some(id);
                if model.is_a(id, "ControllerBase") == Ok(true)
                    && model.read(id).flag("Active", false) != now
                {
                    // Fails only for one already gone.
                    let _ = model.set_unchecked(id, "Active", Value::Bool(now));
                }
            }
        }
    }

    /// Puts one manager to work; whether its controller is active.
    fn read_manager(
        &mut self,
        model: &mut DataModel,
        manager: InstanceId,
        active: InstanceId,
    ) -> bool {
        let workspace = model.service("Workspace");
        if !workspace.is_some_and(|all| model.is_descendant_of(manager, all) == Ok(true)) {
            return false;
        }
        let Some(root) = model.read(manager).instance("RootPart") else {
            return false;
        };
        let Some(desc) = self.solids.part(root).map(|part| part.desc) else {
            return false;
        };
        // Whose a character is, its body says.
        let theirs = self.follows.has(root) && !self.claimed.contains(&root);
        if theirs || is_walked(model, root) {
            return false;
        }
        let Some(body) = body_of(model, &self.world, &self.claimed, root) else {
            return false;
        };
        let anchored = model.read(root).flag("Anchored", false);
        let moves = !anchored && self.world.motion(body) == Some(Motion::Dynamic);
        // One another side moves is held here; an anchored one is only still.
        if !moves && self.claimed.contains(&root) && !anchored {
            return false;
        }
        let class = model.class_name(active).ok();
        let seen = match class.as_deref() {
            Some("GroundController") => self.found(model, manager, "GroundSensor"),
            Some("ClimbController") => self.found(model, manager, "ClimbSensor"),
            _ => None,
        };
        let ground = class.as_deref() == Some("GroundController");
        if ground && seen.is_none() {
            return false;
        }
        if !moves {
            return true;
        }
        let Some(at) = self.world.transform(body) else {
            return false;
        };
        let read = model.read(manager);
        let base_turn = read.number("BaseTurnSpeed", 8.0).max(0.0);
        let facing = read.finite_vector("FacingDirection").and_then(direction);
        let own = model.read(active);
        let number = |name: &str, otherwise: f32| own.number(name, otherwise).max(0.0);
        let top = read.number("BaseMoveSpeed", 16.0).max(0.0) * number("MoveSpeedFactor", 1.0);
        let balance = Turning {
            torque: number("BalanceMaxTorque", 10_000.0),
            speed: number("BalanceSpeed", 100.0),
        };
        let turn = |torque: f32, factor: &str| Turning {
            torque,
            speed: base_turn * number(factor, 1.0),
        };
        let way = sensor::way_of(model, manager);
        let kind = match (class.as_deref(), seen) {
            (Some("GroundController"), Some((floor, part))) => {
                let theirs = self.surface_of(model, part);
                let (one, other) = (number("FrictionWeight", 1.0), theirs.friction_weight);
                let weights = (one + other).max(f32::EPSILON);
                let shared = number("Friction", 2.0) * one + theirs.friction * other;
                let seconds = if way == [0.0; 3] {
                    number("DecelerationTime", 0.0)
                } else {
                    number("AccelerationTime", 0.0)
                };
                Kind::Ground {
                    floor,
                    offset: number("GroundOffset", 1.0),
                    friction: shared / weights,
                    rate: (seconds > 0.0).then(|| top / seconds),
                    balance,
                    turn: turn(f32::INFINITY, "TurnSpeedFactor"),
                }
            }
            (Some("AirController"), _) => Kind::Air {
                force: number("MoveMaxForce", 1000.0),
                keeps: own.flag("MaintainLinearMomentum", true),
                keeps_spin: own.flag("MaintainAngularMomentum", true),
                balance,
                turn: turn(number("TurnMaxTorque", 10_000.0), "TurnSpeedFactor"),
            },
            (Some("ClimbController"), Some((ladder, _))) => Kind::Climb {
                ladder,
                force: number("MoveMaxForce", 10_000.0),
                balance,
            },
            // It holds on to nothing, and does nothing until it finds something.
            (Some("ClimbController"), None) => return true,
            (Some("SwimController"), _) => Kind::Swim {
                pitch: turn(number("PitchMaxTorque", 10_000.0), "PitchSpeedFactor"),
                roll: turn(number("RollMaxTorque", 10_000.0), "RollSpeedFactor"),
            },
            _ => return false,
        };
        self.drives.push(Drive {
            body,
            part: at.inverse().times(&desc.cframe),
            size: desc.size,
            up: sensor::up_of(model, manager),
            facing: facing.unwrap_or_default(),
            velocity: scale(way, top),
            top,
            rigid: own.flag("BalanceRigidityEnabled", false),
            kind,
        });
        true
    }

    /// The surface one of a manager's sensors finds, and its part.
    fn found(
        &mut self,
        model: &mut DataModel,
        manager: InstanceId,
        which: &str,
    ) -> Option<(Hold, InstanceId)> {
        let id = model.read(manager).instance(which)?;
        let sensed = if sensor::is_manual(model, id) {
            sensor::written(model, id)
        } else {
            let sensed = self.sense(model, id)?;
            sensor::note(model, id, sensed);
            sensed
        };
        let Sensed::Part {
            part: Some(part),
            frame,
            normal,
            ..
        } = sensed
        else {
            return None;
        };
        let point = frame.position;
        let velocity = self.velocity_at(model, part, point);
        let body = body_of(model, &self.world, &self.claimed, part).filter(|body| {
            !self.claimed.contains(&part) && self.world.motion(*body) == Some(Motion::Dynamic)
        });
        let hold = Hold {
            point,
            normal,
            velocity,
            body,
        };
        Some((hold, part))
    }

    /// Pushes what every manager moves, for the next part of a step.
    pub(crate) fn drive(&mut self, dt: f32) {
        for drive in &mut self.drives {
            // Fails only for a body already gone.
            let _ = push(drive, &mut self.world, dt);
        }
    }
}

/// Whether a `Humanoid` holds the character of a root part up itself, or is dead.
fn is_walked(model: &DataModel, root: InstanceId) -> bool {
    let Ok(Some(holder)) = model.parent(root) else {
        return false;
    };
    let Ok(Some(person)) = model.find_first_child_of_class(holder, "Humanoid") else {
        return false;
    };
    model.read(person).flag("EvaluateStateMachine", true)
        || humanoid::state(model, person) == HumanoidState::Dead
}

/// What a vector has across an axis.
fn across(v: Triple, axis: Triple) -> Triple {
    along(v, axis, -dot(v, axis))
}

/// A vector no longer than `most`.
fn at_most(v: Triple, most: f32) -> Triple {
    let long = length(v);
    if long > most {
        scale(v, most / long)
    } else {
        v
    }
}

/// How a body turns: what a torque adds to its spin each second, by the world's axes.
struct Inertia([Triple; 3]);

impl Inertia {
    fn of(world: &impl PhysicsWorld, body: BodyId) -> Inertia {
        let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        Inertia(axes.map(|axis| world.turned_by(body, axis)))
    }

    /// The torque that speeds the body up by that much each second.
    fn torque(&self, faster: Triple) -> Triple {
        let [a, b, c] = self.0;
        let whole = dot(a, cross(b, c));
        if whole.abs() < 1e-30 {
            return [0.0; 3];
        }
        [
            dot(faster, cross(b, c)) / whole,
            dot(a, cross(faster, c)) / whole,
            dot(a, cross(b, faster)) / whole,
        ]
    }

    /// The torque that turns the body by `off` more, one way of turning alone.
    fn towards(&self, off: Triple, spin: Triple, by: Turning, rigid: bool, dt: f32) -> Triple {
        let gain = TURN_GAIN.min(1.0 / dt);
        let mut wanted = scale(off, gain);
        if !rigid {
            wanted = at_most(wanted, by.speed);
            // No faster than it can still be stopped at the end of the turn.
            if let Some(axis) = direction(off).filter(|_| by.torque.is_finite()) {
                let heavy = length(self.torque(axis)).max(f32::EPSILON);
                let brakes = (1.6 * by.torque / heavy * length(off)).sqrt();
                wanted = at_most(wanted, brakes);
            }
        }
        let torque = self.torque(scale(sub(wanted, spin), 1.0 / dt));
        if rigid {
            torque
        } else {
            at_most(torque, by.torque)
        }
    }
}

/// The turn a body has yet to make upright, and the one about its height.
fn turns(drive: &Drive, part: &CFrame) -> (Triple, Option<Triple>) {
    let tilt = arc(part.up_vector(), drive.up);
    // Which way it would look if it stood.
    let look = direction(across(part.look_vector(), drive.up));
    let facing = direction(across(drive.facing, drive.up));
    let yaw = look
        .zip(facing)
        .map(|(look, facing)| scale(drive.up, angle_about(drive.up, look, facing)));
    (tilt, yaw)
}

/// The torque that keeps a body upright and turns it to where it faces.
fn upright(
    drive: &Drive,
    part: &CFrame,
    inertia: &Inertia,
    spin: Triple,
    [balance, turn]: [Turning; 2],
    keeps_spin: bool,
    dt: f32,
) -> Triple {
    let (tilt, yaw) = turns(drive, part);
    let about = scale(drive.up, dot(spin, drive.up));
    let level = inertia.towards(tilt, sub(spin, about), balance, drive.rigid, dt);
    if yaw.is_none() && keeps_spin {
        return level;
    }
    let round = inertia.towards(yaw.unwrap_or_default(), about, turn, false, dt);
    add(level, round)
}

/// Adds the push of one manager to the next part of a step.
fn push(drive: &mut Drive, world: &mut impl PhysicsWorld, dt: f32) -> Option<()> {
    let body = drive.body;
    world.wake(body);
    let part = world.transform(body)?.times(&drive.part);
    let centre = world.center_of_mass(body)?;
    let mass = world.mass(body)?;
    let velocity = world.linear_velocity(body)?;
    let spin = world.angular_velocity(body)?;
    let inertia = Inertia::of(world, body);
    let falls = [0.0, -world.gravity(), 0.0];
    // How it will move if nothing is done.
    let next = along(velocity, falls, dt);
    let up = drive.up;
    let (force, torque) = match &mut drive.kind {
        Kind::Ground {
            floor,
            offset,
            friction,
            rate,
            balance,
            turn,
        } => {
            floor.point = along(floor.point, floor.velocity, dt);
            let (balance, turn) = (*balance, *turn);
            let steep = dot(floor.normal, up).max(0.1);
            // How high over the floor its underside is.
            let below = dot(sub(floor.point, part.position), floor.normal) / steep;
            let gap = -below - drive.size[1] / 2.0;
            let seen = sub(velocity, floor.velocity);
            let flat = across(seen, up);
            // Along a slope, it goes up and down with it.
            let rise = -dot(flat, floor.normal) / steep;
            let off = *offset - gap;
            let gain = if off > 0.0 {
                HEIGHT_GAIN.min(1.0 / dt)
            } else {
                1.0 / dt
            };
            let wanted = dot(floor.velocity, up) + rise + off * gain;
            let lift = ((wanted - dot(next, up)) / dt).clamp(0.0, LIFT);
            // The floor pushes the way it looks, so a steep one pushes the body down it.
            let slides = scale(across(floor.normal, up), lift / steep);
            let goal = across(drive.velocity, up);
            let change = sub(goal, flat);
            let change = rate.map_or(change, |rate| at_most(change, rate * dt));
            let falls_across = across(falls, up);
            let grip = sub(scale(change, 1.0 / dt), add(slides, falls_across));
            let grip = at_most(grip, *friction * world.gravity().max(0.0));
            let force = scale(add(add(scale(up, lift), slides), grip), mass);
            if let Some(under) = floor.body {
                world.wake(under);
                world.add_force(under, scale(force, -1.0), floor.point, [0.0; 3]);
            }
            let by = [balance, turn];
            (force, upright(drive, &part, &inertia, spin, by, false, dt))
        }
        Kind::Air {
            force,
            keeps,
            keeps_spin,
            balance,
            turn,
        } => {
            let (by, keeps_spin) = ([*balance, *turn], *keeps_spin);
            let goal = across(drive.velocity, up);
            let push = if goal == [0.0; 3] && *keeps {
                goal
            } else {
                let change = sub(goal, across(velocity, up));
                at_most(scale(change, mass / dt), *force)
            };
            let torque = upright(drive, &part, &inertia, spin, by, keeps_spin, dt);
            (push, torque)
        }
        Kind::Climb {
            ladder,
            force,
            balance,
        } => {
            ladder.point = along(ladder.point, ladder.velocity, dt);
            let out = ladder.normal;
            let top = direction(across(up, out)).unwrap_or(up);
            let into = scale(out, -1.0);
            let right = cross(into, top);
            let [side, _, back] = part.vector_to_object(drive.velocity);
            let far = dot(sub(part.position, ladder.point), out);
            let off = drive.size[2] / 2.0 + CLIMB_GAP - far;
            let climbs = add(scale(top, -back), scale(right, side));
            let goal = add(
                along(climbs, out, off * HOLD_GAIN.min(1.0 / dt)),
                ladder.velocity,
            );
            let push = at_most(scale(sub(goal, next), mass / dt), *force);
            if let Some(held) = ladder.body {
                world.wake(held);
                world.add_force(held, scale(push, -1.0), ladder.point, [0.0; 3]);
            }
            let goal = facing(into, top);
            let off = turn_between(&part, &goal);
            (push, inertia.towards(off, spin, *balance, drive.rigid, dt))
        }
        Kind::Swim { pitch, roll } => {
            let change = sub(drive.velocity, velocity);
            let rate = drive.top / SWIM_SECONDS;
            let change = at_most(change, rate * dt);
            let push = scale(sub(scale(change, 1.0 / dt), falls), mass);
            (
                push,
                stroke(
                    drive.facing,
                    up,
                    &part,
                    &inertia,
                    spin,
                    [*pitch, *roll],
                    drive.rigid,
                    dt,
                ),
            )
        }
    };
    let fine = force.iter().chain(&torque).all(|n| n.is_finite());
    if fine {
        world.add_force(body, force, centre, torque);
    }
    Some(())
}

/// The frame that looks along `look` with its top towards `top`, which is across it.
fn facing(look: Triple, top: Triple) -> CFrame {
    let back = scale(look, -1.0);
    let right = cross(top, back);
    CFrame {
        position: [0.0; 3],
        rotation: [0, 1, 2].map(|i| [right[i], top[i], back[i]]),
    }
}

/// The torque that lays a swimmer along the way it faces, belly down.
#[allow(clippy::too_many_arguments)]
fn stroke(
    goal: Triple,
    up: Triple,
    part: &CFrame,
    inertia: &Inertia,
    spin: Triple,
    [pitch, roll]: [Turning; 2],
    rigid: bool,
    dt: f32,
) -> Triple {
    let off = direction(goal).map_or([0.0; 3], |top| {
        // One that faces straight up or down goes on looking where it looks.
        let look = direction(across(scale(up, -1.0), top))
            .filter(|_| dot(top, up).abs() < 0.99)
            .or_else(|| direction(across(part.look_vector(), top)));
        look.map_or([0.0; 3], |look| turn_between(part, &facing(look, top)))
    });
    let axis = part.right_vector();
    let share = |v: Triple| scale(axis, dot(v, axis));
    let (nod, nods) = (share(off), share(spin));
    let one = inertia.towards(nod, nods, pitch, rigid, dt);
    let rest = inertia.towards(sub(off, nod), sub(spin, nods), roll, rigid, dt);
    add(one, rest)
}
