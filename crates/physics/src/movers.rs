//! The older movers, `BodyVelocity` and its kin, and the joints that turn.
//!
//! Each mover pulls the assembly of the part it is in towards a goal with a power, a
//! damping and a cap, which are its own numbers. The power is for each unit of mass, as
//! measured in Studio, so a heavy body is held as a light one is, and only the cap is a
//! force. The pull is worked out from where the step will leave the body and not from
//! where it is, so a strong one settles on its goal in place of shooting past it.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use placewright_core::mover::{is_fired, Moving};
use placewright_core::value::vector::{add, direction, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::constraint::{arc, body_of, turn_between};
use crate::vehicles::Wheels;
use crate::world::{BodyId, JointAxis, JointDesc, JointId, Motion, PhysicsWorld};

/// How near its goal a `BodyPosition` says it is there, in studs.
const REACHED: f32 = 0.1;

/// The steps in a second, by which the speeds of the older motors are counted.
const STEPS: f32 = 60.0;

type Triple = [f32; 3];

/// What one mover asks for, in its own numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asks {
    Velocity {
        goal: Triple,
        most: Triple,
    },
    Position {
        goal: Triple,
        power: f32,
        damping: f32,
        most: Triple,
    },
    Turn {
        goal: CFrame,
        power: f32,
        damping: f32,
        most: Triple,
    },
    Spin {
        goal: Triple,
        most: Triple,
    },
    Force(Triple),
    /// A force and where it is, both as the part sees them.
    Thrust(Triple, Triple),
    Rocket {
        goal: Triple,
        radius: f32,
        speed: f32,
        thrust: [f32; 3],
        turn: [f32; 2],
        most_turn: Triple,
    },
}

#[derive(Debug)]
struct Mover {
    body: BodyId,
    asks: Asks,
    wake: bool,
    /// Whether it has said that it is at its goal.
    told: bool,
    state: Rc<Moving>,
    seen: u64,
}

/// Every mover and turning joint at work.
#[derive(Debug, Default)]
pub(crate) struct Movers {
    all: BTreeMap<InstanceId, Mover>,
    axles: BTreeMap<InstanceId, JointDesc>,
    pass: u64,
    /// Seconds of simulation since the start.
    time: f64,
}

fn asks(model: &DataModel, id: InstanceId, class: &str) -> Option<Asks> {
    let read = model.read(id);
    let triple = |name: &str| read.finite_vector(name).unwrap_or_default();
    // A cap may well be endless.
    let cap = |name: &str| {
        let most = read.vector(name).unwrap_or_default();
        most.map(|n| {
            if n.is_nan() {
                0.0
            } else {
                n.abs().min(f32::MAX)
            }
        })
    };
    let number = |name: &str| read.number(name, 0.0).max(0.0);
    Some(match class {
        "BodyVelocity" => Asks::Velocity {
            goal: triple("Velocity"),
            most: cap("MaxForce"),
        },
        "BodyPosition" => Asks::Position {
            goal: triple("Position"),
            power: number("P"),
            damping: number("D"),
            most: cap("MaxForce"),
        },
        "BodyGyro" => Asks::Turn {
            goal: read.cframe("CFrame")?,
            power: number("P"),
            damping: number("D"),
            most: cap("MaxTorque"),
        },
        "BodyAngularVelocity" => Asks::Spin {
            goal: triple("AngularVelocity"),
            most: cap("MaxTorque"),
        },
        "BodyForce" => Asks::Force(triple("Force")),
        "BodyThrust" => Asks::Thrust(triple("Force"), triple("Location")),
        "RocketPropulsion" if is_fired(model, id) => {
            let target = read.instance_of("Target", "BasePart");
            let at = target.and_then(|target| model.read(target).finite_vector("Position"));
            let turn = number("CartoonFactor");
            Asks::Rocket {
                goal: add(at.unwrap_or_default(), triple("TargetOffset")),
                radius: number("TargetRadius"),
                speed: number("MaxSpeed"),
                thrust: [number("ThrustP"), number("ThrustD"), number("MaxThrust")],
                turn: [number("TurnP") * turn, number("TurnD") * turn],
                most_turn: cap("MaxTorque"),
            }
        }
        _ => return None,
    })
}

impl Movers {
    /// Brings the movers up to date with the tree: each that is in a part under
    /// `Workspace` whose body moves.
    pub(crate) fn read(
        &mut self,
        model: &DataModel,
        workspace: InstanceId,
        world: &mut impl PhysicsWorld,
        claimed: &BTreeSet<InstanceId>,
        hanging: &[(InstanceId, InstanceId, CFrame)],
        wheels: &Wheels,
    ) {
        self.pass += 1;
        // A part welded to a character, as a board it rides, is of the character's body:
        // what pushes the part pushes that. The parts are in the order they hang in.
        let mut held: BTreeMap<InstanceId, InstanceId> = BTreeMap::new();
        for (from, part, _) in hanging {
            held.insert(*part, held.get(from).copied().unwrap_or(*from));
        }
        for class in placewright_core::mover::CLASSES {
            for id in model.instances_of(class) {
                let Some(part) = model.parent(id).ok().flatten() else {
                    continue;
                };
                if model.is_descendant_of(part, workspace) != Ok(true) {
                    continue;
                }
                let holder = held.get(&part).copied();
                let body = body_of(model, world, claimed, holder.unwrap_or(part));
                let Some(body) = body.filter(|id| world.motion(*id) == Some(Motion::Dynamic))
                else {
                    continue;
                };
                let Ok(state) = model.attached::<Moving>(id) else {
                    continue;
                };
                let Some(mut asks) = asks(model, id, class) else {
                    continue;
                };
                // The body of a character is not about its root part, which is what is to
                // be at the goal, nor about a part that hangs from it.
                if let (Asks::Position { goal, .. }, BodyId::Instance(root)) = (&mut asks, body) {
                    if claimed.contains(&root) {
                        let at = world.transform(body).map(|at| at.position);
                        let part = holder.map_or(root, |_| part);
                        let part = model.read(part).cframe("CFrame").map(|at| at.position);
                        if let (Some(at), Some(part)) = (at, part) {
                            *goal = add(*goal, sub(at, part));
                        }
                    }
                }
                let mover = self.all.entry(id).or_insert(Mover {
                    body,
                    asks,
                    wake: true,
                    told: false,
                    state,
                    seen: self.pass,
                });
                mover.seen = self.pass;
                if mover.asks != asks || mover.body != body {
                    mover.wake = true;
                    // A target that moves is still the same target.
                    mover.told &= matches!(asks, Asks::Rocket { .. });
                    mover.asks = asks;
                    mover.body = body;
                }
            }
        }
        let pass = self.pass;
        self.all.retain(|_, mover| {
            let keep = mover.seen == pass;
            if !keep {
                mover.state.force.set([0.0; 3]);
                // What it held up falls.
                world.wake(mover.body);
            }
            keep
        });
        self.read_axles(model, workspace, world, claimed, wheels);
    }

    /// Adds the push of each mover to the next part of a step, `dt` seconds long.
    pub(crate) fn solve(&mut self, world: &mut impl PhysicsWorld, dt: f32) {
        self.time += f64::from(dt);
        for mover in self.all.values_mut() {
            let body = mover.body;
            let goes = match mover.asks {
                Asks::Velocity { goal, .. } | Asks::Spin { goal, .. } => goal != [0.0; 3],
                Asks::Rocket { .. } => true,
                _ => false,
            };
            if std::mem::take(&mut mover.wake) || goes {
                world.wake(body);
            } else if world.is_asleep(body) {
                continue;
            }
            let Some(push) = push(&mover.asks, body, world, dt) else {
                continue;
            };
            mover.state.force.set(push.force);
            world.add_force(body, push.force, push.point, push.torque);
        }
    }

    /// Fires `ReachedTarget` for each mover that has come to its goal.
    pub(crate) fn tell(&mut self, model: &mut DataModel, world: &impl PhysicsWorld) {
        for (id, mover) in &mut self.all {
            let (goal, within) = match mover.asks {
                Asks::Position { goal, .. } => (goal, REACHED),
                Asks::Rocket { goal, radius, .. } => (goal, radius),
                _ => continue,
            };
            let Some(at) = world.transform(mover.body) else {
                continue;
            };
            let there = length(sub(goal, at.position)) <= within;
            if there && !mover.told {
                mover.told = true;
                model.fire_named(*id, "ReachedTarget", &[]);
            } else if !there && matches!(mover.asks, Asks::Rocket { .. }) {
                mover.told = false;
            }
        }
    }

    // ----- Joints that turn -----

    /// Gives the world a hinge for each `Rotate` joint and its kin. They turn about the
    /// Z axis of `C0`.
    fn read_axles(
        &mut self,
        model: &DataModel,
        workspace: InstanceId,
        world: &mut impl PhysicsWorld,
        claimed: &BTreeSet<InstanceId>,
        wheels: &Wheels,
    ) {
        let mut now = BTreeMap::new();
        for class in ["Rotate", "RotateP", "RotateV", "VelocityMotor"] {
            for id in model.instances_of(class) {
                let read = model.read(id);
                let part = |name: &str| read.instance_of(name, "BasePart");
                let (Some(one), Some(two)) = (part("Part0"), part("Part1")) else {
                    continue;
                };
                let inside = |id| model.is_descendant_of(id, workspace) == Ok(true);
                if one == two || !read.flag("Enabled", true) || !inside(id) {
                    continue;
                }
                let bodies = [one, two].map(|part| body_of(model, world, claimed, part));
                let [Some(first), Some(second)] = bodies else {
                    continue;
                };
                let frame = |name: &str| read.cframe(name).unwrap_or(CFrame::IDENTITY);
                let speed = match class {
                    "Rotate" => None,
                    "VelocityMotor" => Some(read.number("MaxVelocity", 0.0) * STEPS),
                    _ => surface_speed(model, one, &frame("C0"), self.time),
                };
                let speed = wheels.get(&id).copied().or(speed);
                let about = speed.map_or(JointAxis::Free, |velocity| JointAxis::Driven {
                    velocity,
                    max_force: f32::MAX,
                    limits: None,
                });
                let desc = JointDesc {
                    first: Some(first),
                    second,
                    first_frame: frame("C0"),
                    second_frame: frame("C1"),
                    linear: [JointAxis::Locked; 3],
                    angular: [JointAxis::Locked, JointAxis::Locked, about],
                };
                let turns = speed.is_some_and(|speed| speed != 0.0);
                if turns || self.axles.get(&id) != Some(&desc) {
                    world.set_joint(JointId(id, 0), &desc, true);
                }
                now.insert(id, desc);
            }
        }
        for id in self.axles.keys().filter(|id| !now.contains_key(id)) {
            world.remove_joint(JointId(*id, 0));
        }
        self.axles = now;
    }
}

/// The speed the surface of a part turns a joint on it at, in radians a second, from
/// that face's `SurfaceInput` and its two numbers; `None` if the face has no input.
fn surface_speed(model: &DataModel, part: InstanceId, on: &CFrame, time: f64) -> Option<f32> {
    let out = on.back_vector();
    let axis = (0..3).max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs()))?;
    let faces = [["Left", "Right"], ["Bottom", "Top"], ["Front", "Back"]];
    let face = faces[axis][usize::from(out[axis] > 0.0)];
    let read = model.read(part);
    let number = |name: &str| read.number(&format!("{face}{name}"), 0.0);
    let (a, b) = (number("ParamA"), number("ParamB"));
    match &*read.item_name(&format!("{face}SurfaceInput"))? {
        "Constant" => Some(b * STEPS),
        "Sin" => Some(a * (f64::from(b) * time * f64::from(STEPS)).sin() as f32 * STEPS),
        _ => None,
    }
}

/// How an older motor's second part is turned from its first.
pub(crate) fn turned(model: &DataModel, motor: InstanceId) -> CFrame {
    let angle = model.read(motor).number("CurrentAngle", 0.0);
    CFrame::from_axis_angle([0.0, 0.0, 1.0], f64::from(angle))
}

/// Turns a `Motor` or a `Motor6D` one step towards its `DesiredAngle`, by no more than
/// its `MaxVelocity`. False once it is there.
pub(crate) fn turn_motor(model: &mut DataModel, motor: InstanceId) -> bool {
    let read = model.read(motor);
    let most = read.number("MaxVelocity", 0.0).max(0.0);
    let (now, goal) = (
        read.number("CurrentAngle", 0.0),
        read.number("DesiredAngle", 0.0),
    );
    if most == 0.0 || now == goal {
        return false;
    }
    let next = now + (goal - now).clamp(-most, most);
    let posed = read.is("Motor6D");
    // Each fails only for a motor already gone, which turns no more.
    let set = model.set_unchecked_quietly(motor, "CurrentAngle", Value::Number(f64::from(next)));
    if posed {
        let pose = Value::CFrame(turned(model, motor));
        let _ = model.set_unchecked_quietly(motor, "Transform", pose);
    }
    set.is_ok() && next != goal
}

// ----- The push of one mover -----

struct Push {
    force: Triple,
    point: Triple,
    torque: Triple,
}

/// What brings a body to where a spring and a damper would have it at the end of a
/// step: `off` is how far the goal is, `speed` how fast the body goes, `pulled` what
/// else speeds it up, and `yields` how readily it is moved.
fn pull(
    off: f32,
    speed: f32,
    pulled: f32,
    yields: f32,
    [power, damping]: [f32; 2],
    dt: f32,
) -> f32 {
    let speed = speed + pulled * dt;
    (power * (off - speed * dt) - damping * speed) / (1.0 + (power * dt + damping) * dt * yields)
}

fn each(f: impl Fn(usize) -> f32, most: Triple) -> Triple {
    [0, 1, 2].map(|axis| {
        let push = f(axis);
        if push.is_finite() {
            push.clamp(-most[axis], most[axis])
        } else {
            0.0
        }
    })
}

/// How readily a body turns about each axis of the world.
fn turns(body: BodyId, world: &impl PhysicsWorld) -> Triple {
    [0, 1, 2].map(|axis| {
        let mut about = [0.0; 3];
        about[axis] = 1.0;
        world.turned_by(body, about)[axis]
    })
}

fn push(asks: &Asks, body: BodyId, world: &impl PhysicsWorld, dt: f32) -> Option<Push> {
    let at = world.transform(body)?;
    let centre = world.center_of_mass(body)?;
    let mass = world.mass(body)?;
    let yields = 1.0 / mass.max(f32::EPSILON);
    let speed = world.linear_velocity(body)?;
    let spin = world.angular_velocity(body)?;
    let falls = [0.0, -world.gravity(), 0.0];
    let through = |force: Triple| Push {
        force,
        point: centre,
        torque: [0.0; 3],
    };
    let about = |torque: Triple| Push {
        force: [0.0; 3],
        point: centre,
        torque,
    };
    let turning = |off: Triple, by: [f32; 2], most: Triple| {
        let yields = turns(body, world);
        each(|i| pull(off[i], spin[i], 0.0, yields[i], by, dt), most)
    };
    // What a force leaves a body of this mass at the end of the step, whatever it weighs,
    // with what holds it up against gravity.
    let lifted = |gains: f32, axis: usize| mass * (gains - falls[axis]);
    Some(match *asks {
        // The goal is met in one step where the cap allows, whatever `P` is.
        Asks::Velocity { goal, most } => {
            through(each(|i| lifted((goal[i] - speed[i]) / dt, i), most))
        }
        Asks::Position {
            goal,
            power,
            damping,
            most,
        } => {
            let off = sub(goal, at.position);
            let by = [power, damping];
            through(each(
                |i| lifted(pull(off[i], speed[i], 0.0, 1.0, by, dt), i),
                most,
            ))
        }
        Asks::Turn {
            goal,
            power,
            damping,
            most,
        } => {
            let turn = turn_between(&at, &goal);
            let angle = length(turn);
            // It pulls by the sine of how far it is turned, as if of every body's
            // inertia, and with a quarter of its numbers.
            let off = scale(turn, angle.sin().max(0.0) / angle.max(f32::EPSILON));
            let by = [power / 4.0, damping / 4.0];
            let yields = turns(body, world);
            about(each(
                |i| pull(off[i], spin[i], 0.0, 1.0, by, dt) / yields[i],
                most,
            ))
        }
        Asks::Spin { goal, most } => {
            let yields = turns(body, world);
            about(each(|i| (goal[i] - spin[i]) / (dt * yields[i]), most))
        }
        Asks::Force(force) => through(force),
        Asks::Thrust(force, location) => Push {
            force: at.vector_to_world(force),
            point: at.point_to_world(location),
            torque: [0.0; 3],
        },
        Asks::Rocket {
            goal,
            speed: most_speed,
            thrust: [power, damping, most],
            turn,
            most_turn,
            ..
        } => {
            let to = sub(goal, at.position);
            let far = length(to);
            let way = direction(to).unwrap_or_default();
            let wanted = scale(way, most_speed.min(power * far));
            // The powers are those of a body of mass 1, so that a heavy one needs
            // more thrust and not more power.
            let by = [0.0, (power + damping) * mass];
            let force = each(
                |i| pull(0.0, speed[i] - wanted[i], falls[i], yields, by, dt),
                [f32::MAX; 3],
            );
            let strong = length(force);
            let force = if strong > most {
                scale(force, most / strong)
            } else {
                force
            };
            // Its front turns to the target.
            let off = arc(at.look_vector(), way);
            Push {
                force,
                point: centre,
                torque: turning(off, turn, most_turn),
            }
        }
    })
}
