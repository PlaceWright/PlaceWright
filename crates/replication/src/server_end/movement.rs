//! Taking a client's word for its own character: where it went, within limits, the states
//! it entered, and putting it back.

use std::rc::Rc;

use placewright_core::humanoid::{self, HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::workspace::gravity;
use placewright_core::{sensor, DataModel, InstanceId, Value};

use crate::messages::message::Movement;
use crate::server_end::view::ClientView;

/// How far a client may say its own character went since it last said, as limits of
/// speed. A movement past them is refused and the client is put back where the
/// server has the character. They are generous on purpose: they catch the
/// impossible, such as a teleport the server did not make, not a fast player. Every
/// distance is in studs and every speed in studs per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovementLimits {
    /// The speed over the ground allowed is `WalkSpeed` times this, plus
    /// `walk_slack`.
    pub walk_factor: f32,
    pub walk_slack: f32,
    /// The upward speed allowed is the speed of a jump times this, plus
    /// `rise_slack`. A jump's speed is `JumpPower`, or with `UseJumpPower` false the
    /// speed that rises `JumpHeight`.
    pub rise_factor: f32,
    pub rise_slack: f32,
    /// The downward speed allowed is what `Workspace.Gravity` gives after this many
    /// seconds of falling.
    pub fall_seconds: f32,
    /// The time the speeds are allowed for is the time since the client's last
    /// movement was taken, at most `most_elapsed`, plus `time_slack` for the
    /// unevenness of delivery. A client that said nothing for longer gains nothing.
    pub time_slack: f32,
    pub most_elapsed: f32,
    /// Allowed in every direction on top of the rest.
    pub distance_slack: f32,
}

impl Default for MovementLimits {
    fn default() -> Self {
        MovementLimits {
            walk_factor: 2.0,
            walk_slack: 10.0,
            rise_factor: 1.5,
            rise_slack: 10.0,
            fall_seconds: 3.0,
            time_slack: 0.25,
            most_elapsed: 1.0,
            distance_slack: 4.0,
        }
    }
}

/// What the server made of a client's [`Movement`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The character is where the client said. Holds its `Humanoid`, if it has one.
    Taken(Option<InstanceId>),
    /// It was said before a later movement, or before the last correction, or of a
    /// character that is dead: it is dropped.
    Stale,
    /// It is not the root part of the client's own character: it is dropped.
    NotOwned,
    /// It is impossible: numbers that are not finite, or farther than the limits
    /// allow. The client is to be put back where the server has the character.
    Refused,
}

impl ClientView {
    /// Whether `id` is the `Humanoid` of a character the client simulates: its own, or
    /// one that is no player's.
    fn own_humanoid(&self, model: &DataModel, id: InstanceId) -> bool {
        if self.leads(id) {
            return true;
        }
        let Some(character) = self.character(model) else {
            return false;
        };
        model.parent(id) == Ok(Some(character))
            && model.class_name(id).ok().as_deref() == Some(HUMANOID)
    }

    /// Sets a property to what the client said, and remembers it so that the client
    /// is not told it back. The change signals fire as for any change.
    fn heard(&mut self, model: &mut DataModel, id: InstanceId, property: &str, value: Value) {
        if model.get(id, property).ok().as_ref() == Some(&value) {
            return;
        }
        if model.set_unchecked(id, property, value.clone()).is_ok() {
            self.echo.insert((id, Rc::from(property)), value);
        }
    }

    /// Takes the client's word for where its simulation put its own character: the
    /// root part's `CFrame` and velocity, and the `Humanoid`'s `MoveDirection`.
    /// `part` is the instance the movement names, and `now` the server's clock in
    /// seconds.
    ///
    /// Only the root part of the client's own living character is its to move. A
    /// movement said before a later one, or before the client took its last
    /// correction, is dropped. One with numbers that are not finite, or that goes
    /// farther than `limits` allow since the last one taken, is refused, and the
    /// client is to be put back. The root part is written quietly, as a simulation's
    /// move is; the server's placing of jointed parts puts the rest round it.
    pub fn accept_movement(
        &mut self,
        model: &mut DataModel,
        part: InstanceId,
        movement: &Movement,
        limits: &MovementLimits,
        now: f64,
    ) -> Verdict {
        let Some(character) = self.character(model) else {
            return Verdict::NotOwned;
        };
        if model.find_first_child(character, ROOT_PART_NAME) != Ok(Some(part)) {
            return Verdict::NotOwned;
        }
        let late = self
            .last_sequence
            .is_some_and(|sequence| movement.sequence <= sequence);
        if late || movement.correction != self.correction {
            return Verdict::Stale;
        }
        let humanoid = model
            .find_first_child_of_class(character, HUMANOID)
            .ok()
            .flatten();
        // The dead lie where they fell, and one in a seat is where the seat is.
        if humanoid.is_some_and(|h| {
            humanoid::state(model, h) == HumanoidState::Dead
                || humanoid::seated_frame(model, h, part).is_some()
        }) {
            return Verdict::Stale;
        }
        let elapsed = self.last_taken.map(|at| (now - at) as f32);
        let Some(from) = model.read(part).cframe("CFrame") else {
            return Verdict::NotOwned;
        };
        if !movement_is_finite(movement)
            || !within(model, humanoid, &from, &movement.cframe, elapsed, limits)
        {
            self.refused = true;
            self.last_sequence = Some(movement.sequence);
            return Verdict::Refused;
        }
        self.last_sequence = Some(movement.sequence);
        self.last_taken = Some(now);
        let _ = model.set_quietly(part, "CFrame", Value::CFrame(movement.cframe));
        let velocity = Value::Vector3(movement.velocity);
        let _ = model.set_quietly(part, humanoid::ROOT_VELOCITY, velocity);
        self.placed = Some((part, movement.cframe));
        if let Some(humanoid) = humanoid {
            let direction = Value::Vector3(movement.move_direction);
            self.heard(model, humanoid, "MoveDirection", direction);
        }
        Verdict::Taken(humanoid)
    }

    /// Takes the client's word for the states the `Humanoid` of its own character
    /// entered, in order, and returns each change made as the state left and the
    /// state entered, for whoever fires their signals. Death is the server's to
    /// decide: `Dead` is skipped, and nothing is taken once the server's `Humanoid` is
    /// dead. A number that is no state is skipped. The client is not told the state
    /// back.
    pub fn accept_states(
        &mut self,
        model: &mut DataModel,
        id: InstanceId,
        states: &[u32],
    ) -> Vec<(HumanoidState, HumanoidState)> {
        let mut changes = Vec::new();
        if !self.own_humanoid(model, id) {
            return changes;
        }
        for state in states.iter().filter_map(|n| HumanoidState::from_number(*n)) {
            let now = humanoid::state(model, id);
            if now == HumanoidState::Dead {
                break;
            }
            if state == HumanoidState::Dead || state == now {
                continue;
            }
            humanoid::set_state(model, id, state);
            changes.push((now, state));
        }
        if let Some((_, last)) = changes.last() {
            self.echo.insert((id, humanoid::STATE.into()), last.value());
        }
        changes
    }

    /// Takes the client's word for what its own `Humanoid` stands on, as the number of
    /// a `Material` item, and whether it jumped. Returns whether the `Humanoid` is the
    /// client's.
    pub fn accept_humanoid(
        &mut self,
        model: &mut DataModel,
        id: InstanceId,
        floor_material: u32,
        jump: bool,
    ) -> bool {
        if !self.own_humanoid(model, id) || humanoid::state(model, id) == HumanoidState::Dead {
            return false;
        }
        let material = Value::enum_item("Material", floor_material);
        self.heard(model, id, "FloorMaterial", material);
        self.heard(model, id, "Jump", Value::Bool(jump));
        true
    }

    /// Whether the client may say what plays on this `Animator`: one in its own
    /// character.
    pub fn owns_animator(&self, model: &DataModel, id: InstanceId) -> bool {
        let Some(character) = self.character(model) else {
            return false;
        };
        model.class_name(id).ok().as_deref() == Some("Animator")
            && model.is_descendant_of(id, character).unwrap_or(false)
    }

    /// Whether the client is to be put back, and where: once a turn, after its
    /// changes. Gives the root part of its own living character, where the server has
    /// it, and the number of the correction, if the server moved it somewhere the
    /// client did not say or refused a movement since the last call. A character
    /// the client has just been told of is where it was told it is.
    pub fn correction(&mut self, model: &DataModel) -> Option<(InstanceId, CFrame, u32)> {
        let character = self.alive_character(model)?;
        let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
        let cframe = model.read(root).cframe("CFrame")?;
        let humanoid = model.find_first_child_of_class(character, HUMANOID).ok()?;
        let seated = humanoid.is_some_and(|h| humanoid::seated_frame(model, h, root).is_some());
        let moved = match self.placed {
            Some((placed, at)) if placed == root && !seated => at != cframe,
            _ => {
                self.placed = Some((root, cframe));
                self.refused = false;
                return None;
            }
        };
        if !moved && !self.refused {
            return None;
        }
        self.refused = false;
        self.correction = self.correction.wrapping_add(1);
        self.placed = Some((root, cframe));
        Some((root, cframe, self.correction))
    }
}

fn movement_is_finite(movement: &Movement) -> bool {
    let cframe = &movement.cframe;
    cframe.position.iter().all(|n| n.is_finite())
        && cframe.rotation.iter().flatten().all(|n| n.is_finite())
        && movement.velocity.iter().all(|n| n.is_finite())
        && movement.move_direction.iter().all(|n| n.is_finite())
}

/// Whether going from `from` to `to` keeps within the limits, for a character with
/// that `Humanoid`, `elapsed` seconds after the last movement taken.
fn within(
    model: &DataModel,
    humanoid: Option<InstanceId>,
    from: &CFrame,
    to: &CFrame,
    elapsed: Option<f32>,
    limits: &MovementLimits,
) -> bool {
    let pull = gravity(model).max(0.0);
    let (walk, jump) = match humanoid {
        Some(h) => {
            let of = model.read(h);
            let walk = of.number("WalkSpeed", 16.0).max(0.0);
            // One moved by a `ControllerManager` goes as fast as that one says.
            let root = placewright_core::humanoid::root_part(model, h);
            let manager = root.and_then(|(_, root)| sensor::manager_of(model, root));
            let walk = manager.map_or(walk, |id| walk.max(sensor::top_speed(model, id)));
            let jump = if !of.flag("UseJumpPower", true) {
                (2.0 * pull * of.number("JumpHeight", 7.2).max(0.0)).sqrt()
            } else {
                of.number("JumpPower", 50.0).max(0.0)
            };
            (walk, jump)
        }
        None => (16.0, 50.0),
    };
    let time = elapsed
        .filter(|elapsed| elapsed.is_finite())
        .unwrap_or(limits.most_elapsed)
        .clamp(0.0, limits.most_elapsed)
        + limits.time_slack;
    let [dx, dy, dz] = [0, 1, 2].map(|axis| to.position[axis] - from.position[axis]);
    let across = (dx * dx + dz * dz).sqrt();
    let slack = limits.distance_slack;
    across <= (walk * limits.walk_factor + limits.walk_slack) * time + slack
        && dy <= (jump * limits.rise_factor + limits.rise_slack) * time + slack
        && -dy <= pull * limits.fall_seconds * time + slack
}
