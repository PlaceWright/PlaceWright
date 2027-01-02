//! The loose parts one client simulates: what it is told of them, and what its word may
//! do to them.
//!
//! The host decides who has what, and gives a client whole mechanisms, each as a group
//! with a number. The client then says where the group's bodies are, and is not told that
//! back. If a server script moves one, or the client says something impossible, the
//! client is told where the group is after all, and given it anew under a higher epoch;
//! what it says under the old one is stale.
//!
//! An anchored part keeps its velocities and goes on with them when it is let go. Those a
//! client gave it are taken from it instead, so that no client's word outlasts the anchor.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::mechanism;
use placewright_core::ownership::Ownership;
use placewright_core::value::vector::length;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

use crate::messages::message::{PartReport, ToClient};
use crate::server_end::server::{ClientView, Replicator};

const PLACE: &str = "CFrame";
const LINEAR: &str = "AssemblyLinearVelocity";
const ANGULAR: &str = "AssemblyAngularVelocity";

/// What whoever simulates a part writes of it.
pub(crate) const MOVED: [&str; 3] = [PLACE, LINEAR, ANGULAR];

/// How far a client may say a part went, as limits of speed in studs per second and of
/// distance in studs. **Proposed:** the check is our own; Roblox documents that it makes
/// none. It catches a part put somewhere else, not one that moves oddly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartLimits {
    /// The most a part may move or, in radians per second, turn.
    pub most_speed: f32,
    /// The distance allowed is the part's speed, or this if it is slower, times this
    /// factor and the time it has not yet used, at most `most_elapsed`, and `slack` on top.
    pub least_speed: f32,
    pub factor: f32,
    pub slack: f32,
    pub most_elapsed: f32,
}

impl Default for PartLimits {
    fn default() -> Self {
        PartLimits {
            most_speed: 2000.0,
            least_speed: 50.0,
            factor: 1.5,
            slack: 10.0,
            most_elapsed: 1.0,
        }
    }
}

/// A body a client is given: its parts, and if it is a character that is no player's,
/// its `Humanoid` and its root part. Of such a one the client says where the root part
/// is, and the states and the rest of the `Humanoid`, as it does of its own.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OwnedBody {
    pub parts: Vec<InstanceId>,
    pub character: Option<(InstanceId, InstanceId)>,
}

/// A body of a group, and what the client last said of it.
#[derive(Debug)]
struct Body {
    parts: Vec<InstanceId>,
    character: Option<(InstanceId, InstanceId)>,
    /// The part it was said of, and what.
    said: InstanceId,
    cframe: CFrame,
    linear: [f32; 3],
    angular: [f32; 3],
    sequence: Option<u32>,
    heard: f64,
    /// The seconds since then, and those before that its way has not taken: words sent apart
    /// that come together are each allowed the time between them.
    spare: f32,
    /// Whether the velocities it has are of the client's word, and not a script's: the
    /// linear one and the angular one.
    of_client: [bool; 2],
    /// Whether an anchor holds it, and no word of the client's counts.
    anchored: bool,
}

#[derive(Debug)]
struct Group {
    epoch: u32,
    bodies: Vec<Body>,
    /// Whether the client is still to be told it has it.
    untold: bool,
}

/// The groups one client simulates.
#[derive(Debug, Default)]
pub(crate) struct Owned {
    groups: BTreeMap<u32, Group>,
    /// Each part of them, with its group and its body's place in that.
    pub(crate) parts: HashMap<InstanceId, (u32, usize)>,
    /// The revision of the mechanisms at which what is anchored was last looked for.
    looked_at: Option<u64>,
    /// The `Humanoid`s of the characters among them, each with its group.
    humanoids: HashMap<InstanceId, u32>,
    /// What the client is told of its own parts this once.
    pub(crate) again: HashSet<(InstanceId, Rc<str>)>,
    /// The groups taken from it that it has not been told of.
    taken: Vec<u32>,
}

/// Whether two places are the same but for the rounding of a body's parts.
fn same_place(one: &CFrame, two: &CFrame) -> bool {
    let near = |a: &[f32; 3], b: &[f32; 3], by: f32| (0..3).all(|i| (a[i] - b[i]).abs() <= by);
    near(&one.position, &two.position, 0.01)
        && (0..3).all(|row| near(&one.rotation[row], &two.rotation[row], 0.001))
}

/// Whether the rotation is one: three upright rows of length 1.
fn is_rotation(rows: &[[f32; 3]; 3]) -> bool {
    let dot = |a: &[f32; 3], b: &[f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let [x, y, z] = rows;
    let turned = [
        x[1] * y[2] - x[2] * y[1],
        x[2] * y[0] - x[0] * y[2],
        x[0] * y[1] - x[1] * y[0],
    ];
    rows.iter().all(|row| (dot(row, row) - 1.0).abs() < 0.01)
        && dot(x, y).abs() < 0.01
        && dot(&turned, z) > 0.98
}

fn vector(model: &DataModel, id: InstanceId, name: &str) -> [f32; 3] {
    model.read(id).vector(name).unwrap_or_default()
}

fn write(model: &mut DataModel, id: InstanceId, name: &str, value: Value) {
    // Fails only for a part already gone, which needs nothing more.
    let _ = model.set_quietly(id, name, value);
}

impl Body {
    fn now(model: &DataModel, body: OwnedBody, now: f64) -> Option<Body> {
        let OwnedBody { parts, character } = body;
        let said = match character {
            Some((_, root)) => root,
            None => *parts.first()?,
        };
        Some(Body {
            cframe: model.read(said).cframe(PLACE)?,
            linear: vector(model, said, LINEAR),
            angular: vector(model, said, ANGULAR),
            said,
            parts,
            character,
            sequence: None,
            heard: now,
            spare: 0.0,
            of_client: [false; 2],
            anchored: false,
        })
    }

    /// The parts whose velocities are the body's: of a character the root part alone.
    fn led(&self) -> &[InstanceId] {
        match &self.character {
            Some((_, root)) => std::slice::from_ref(root),
            None => &self.parts,
        }
    }

    /// Whether it is a character that lies dead or is where a seat has it, which no
    /// client's word moves.
    fn is_elsewhere(&self, model: &DataModel) -> bool {
        self.character.is_some_and(|(humanoid, root)| {
            humanoid::state(model, humanoid) == HumanoidState::Dead
                || humanoid::seated_frame(model, humanoid, root).is_some()
        })
    }

    /// Whether the client may have the body where it says, by the server's clock. If it may,
    /// the time the way there takes is spent.
    fn may_go(&mut self, from: &CFrame, to: &PartReport, now: f64, limits: &PartLimits) -> bool {
        let finite = to
            .cframe
            .position
            .iter()
            .chain(&to.linear)
            .chain(&to.angular)
            .all(|n| n.is_finite());
        // A rotation with a number that is not finite is none.
        if !finite || !is_rotation(&to.cframe.rotation) {
            return false;
        }
        let speed = length(to.linear);
        if speed > limits.most_speed || length(to.angular) > limits.most_speed {
            return false;
        }
        let speed = speed.max(length(self.linear)).max(limits.least_speed);
        let elapsed = ((now - self.heard) as f32).max(0.0);
        let spare = (self.spare + elapsed).min(limits.most_elapsed);
        let went = [0, 1, 2].map(|axis| to.cframe.position[axis] - from.position[axis]);
        let (went, reach) = (length(went), speed * limits.factor);
        if went > reach * spare + limits.slack {
            return false;
        }
        self.spare = (spare - went / reach).max(0.0);
        self.heard = now;
        true
    }
}

impl ClientView {
    /// Gives the client a mechanism to simulate, as the bodies it is made of, under a
    /// number no other group had. The client must have been told of every part. It hears
    /// of it with [`Replicator::owned`].
    pub fn own(&mut self, model: &DataModel, group: u32, bodies: &[OwnedBody], now: f64) {
        let bodies: Vec<Body> = bodies
            .iter()
            .filter_map(|body| Body::now(model, body.clone(), now))
            .collect();
        for (index, body) in bodies.iter().enumerate() {
            for part in &body.parts {
                self.owned.parts.insert(*part, (group, index));
            }
            if let Some((humanoid, _)) = body.character {
                self.owned.humanoids.insert(humanoid, group);
            }
        }
        let (epoch, untold) = (0, true);
        let given = Group {
            epoch,
            bodies,
            untold,
        };
        self.owned.groups.insert(group, given);
        self.owned.looked_at = None;
    }

    /// Takes a mechanism from the client. It is told where its parts are from then on.
    pub fn disown(&mut self, group: u32) {
        let Some(taken) = self.owned.groups.remove(&group) else {
            return;
        };
        self.owned.humanoids.retain(|_, of| *of != group);
        for part in taken.bodies.into_iter().flat_map(|body| body.parts) {
            // It may have been given again in another group.
            if self
                .owned
                .parts
                .get(&part)
                .is_some_and(|(of, _)| *of == group)
            {
                self.owned.parts.remove(&part);
                for name in MOVED {
                    self.note_set(part, &name.into());
                }
            }
        }
        if !taken.untold {
            self.owned.taken.push(group);
        }
    }

    /// Takes the client's word for where a body of its own is and how it moves. `part` is
    /// the part the report names, and `now` the server's clock. What is not the client's,
    /// or was said before something later, is dropped; what is impossible is answered by
    /// giving the client the group anew. Gives the `Humanoid` of the character it moved,
    /// if it is one's root part.
    pub fn accept_part(
        &mut self,
        model: &mut DataModel,
        part: InstanceId,
        report: &PartReport,
        sequence: u32,
        limits: &PartLimits,
        now: f64,
    ) -> Option<InstanceId> {
        let (group, index) = self.owned.parts.get(&part).copied()?;
        let group = self.owned.groups.get_mut(&group)?;
        let body = &mut group.bodies[index];
        let late = body.sequence.is_some_and(|last| sequence <= last);
        if late || report.epoch != group.epoch || group.untold {
            return None;
        }
        let of_root = body.character.is_none_or(|(_, root)| root == part);
        if !of_root || body.anchored || body.is_elsewhere(model) {
            return None;
        }
        let from = model.read(part).cframe(PLACE)?;
        body.sequence = Some(sequence);
        if !body.may_go(&from, report, now, limits) {
            self.give_anew(model, part, now);
            return None;
        }
        body.said = part;
        body.cframe = report.cframe;
        body.linear = report.linear;
        body.angular = report.angular;
        body.of_client = [true; 2];
        if let Some(ownership) = Ownership::of(model) {
            ownership.carry(part);
        }
        // The physics takes the rest of the body along.
        write(model, part, PLACE, Value::CFrame(report.cframe));
        for part in body.led() {
            write(model, *part, LINEAR, Value::Vector3(report.linear));
            write(model, *part, ANGULAR, Value::Vector3(report.angular));
        }
        body.character.map(|(humanoid, _)| humanoid)
    }

    /// Tells the client where every part of a group is, and gives it the group under a
    /// new epoch.
    fn give_anew(&mut self, model: &DataModel, part: InstanceId, now: f64) {
        let Some((group, _)) = self.owned.parts.get(&part) else {
            return;
        };
        let Some(group) = self.owned.groups.get_mut(group) else {
            return;
        };
        group.epoch = group.epoch.wrapping_add(1);
        group.untold = true;
        let mut tell = Vec::new();
        for body in &mut group.bodies {
            tell.extend(body.led().iter().copied());
            let (sequence, of_client, anchored) = (body.sequence, body.of_client, body.anchored);
            let given = OwnedBody {
                parts: body.parts.clone(),
                character: body.character,
            };
            if let Some(at) = Body::now(model, given, now) {
                *body = at;
                body.sequence = sequence;
                body.of_client = of_client;
                body.anchored = anchored;
            }
        }
        for part in tell {
            for name in MOVED {
                self.tell_again(part, name);
            }
        }
    }

    fn tell_again(&mut self, part: InstanceId, name: &str) {
        let name: Rc<str> = name.into();
        self.note_set(part, &name);
        self.owned.again.insert((part, name));
    }

    /// Stops each body of the client's that the server has anchored, by one of its parts or
    /// by a weld to one that is: of its velocities, those the client gave it are zero from
    /// then on. One a script set since is the script's, and stays. To be called before the
    /// groups are decided anew and before [`check_owned`](Self::check_owned).
    pub fn stop_anchored(&mut self, model: &mut DataModel) {
        if self.owned.groups.is_empty() {
            return;
        }
        let Some(mechanisms) = mechanism::kept(model) else {
            return;
        };
        let mechanisms = mechanisms.borrow();
        if self.owned.looked_at == Some(mechanisms.revision()) {
            return;
        }
        self.owned.looked_at = Some(mechanisms.revision());
        let mut stopped = Vec::new();
        let groups = self.owned.groups.values_mut();
        for body in groups.flat_map(|group| &mut group.bodies) {
            // One that is anchored whole is of no mechanism.
            let is_held = |part: &InstanceId| {
                model.read(*part).flag("Anchored", false)
                    || mechanisms.of_part(*part).is_some_and(|all| all.anchored)
            };
            body.anchored = body.parts.iter().any(is_held);
            if !body.anchored {
                continue;
            }
            let said = [body.linear, body.angular];
            for (at, name) in [LINEAR, ANGULAR].into_iter().enumerate() {
                if !std::mem::take(&mut body.of_client[at]) {
                    continue;
                }
                let led = body.led().iter().copied();
                let as_said = led.filter(|part| vector(model, *part, name) == said[at]);
                stopped.extend(as_said.map(|part| (part, name)));
            }
        }
        // `check_owned` finds them changed, and tells the client.
        for (part, name) in stopped {
            write(model, part, name, Value::Vector3([0.0; 3]));
        }
    }

    /// Looks for what the server did to the client's parts itself, once a turn after its
    /// steps: a part a script moved gives the group anew; a velocity a script set is
    /// told as it is.
    pub fn check_owned(&mut self, model: &DataModel, now: f64) {
        let mut moved = Vec::new();
        let mut pushed = Vec::new();
        for group in self.owned.groups.values_mut() {
            for body in &mut group.bodies {
                let place = model.read(body.said).cframe(PLACE);
                if body.is_elsewhere(model) {
                    // Where the seat has it is where it gets up from.
                    body.cframe = place.unwrap_or(body.cframe);
                    continue;
                }
                if place.is_some_and(|place| !same_place(&place, &body.cframe)) {
                    moved.push(body.said);
                    break;
                }
                for part in body.led() {
                    for (name, said) in [(LINEAR, body.linear), (ANGULAR, body.angular)] {
                        if vector(model, *part, name) != said {
                            pushed.push((*part, name));
                        }
                    }
                }
            }
        }
        for part in moved {
            self.give_anew(model, part, now);
        }
        for (part, name) in pushed {
            let value = vector(model, part, name);
            self.tell_again(part, name);
            let Some((group, index)) = self.owned.parts.get(&part) else {
                continue;
            };
            if let Some(group) = self.owned.groups.get_mut(group) {
                let body = &mut group.bodies[*index];
                if name == LINEAR {
                    body.linear = value;
                    body.of_client[0] = false;
                } else {
                    body.angular = value;
                    body.of_client[1] = false;
                }
            }
        }
    }

    /// Whether the client simulates the character of that `Humanoid`, which is no
    /// player's.
    pub(crate) fn leads(&self, humanoid: InstanceId) -> bool {
        self.owned.humanoids.contains_key(&humanoid)
    }

    /// Whether the client simulates that part, which it is then not told the place of.
    pub fn simulates(&self, part: InstanceId) -> bool {
        self.owned.parts.contains_key(&part)
    }
}

impl Replicator {
    /// What the client is told of the parts it simulates this turn, after its changes:
    /// the groups taken from it, and then those given to it.
    pub fn owned(&mut self, view: &mut ClientView) -> Vec<ToClient> {
        let mut messages: Vec<ToClient> = view
            .owned
            .taken
            .drain(..)
            .map(|group| ToClient::Disown { group })
            .collect();
        for (number, group) in &mut view.owned.groups {
            if std::mem::take(&mut group.untold) {
                let parts = group.bodies.iter().flat_map(|body| &body.parts);
                messages.push(ToClient::Own {
                    group: *number,
                    epoch: group.epoch,
                    parts: parts.map(|part| self.name(*part)).collect(),
                });
            }
        }
        messages
    }
}
