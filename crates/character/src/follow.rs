//! A character that another side simulates: the signals its controller would fire,
//! fired on this side's copy from what its owner reports.
//!
//! A game server does not move a player's character; the player's client does and
//! tells the server the result (see "Character ownership" in the overview). The
//! server's copy then takes the reported state and velocity, and this module fires
//! what the controller fires on the client, so that a server script hears
//! `StateChanged`, `Jumping`, `FreeFalling` and `Running` as it would on Roblox.

use std::collections::BTreeMap;

use placewright_core::humanoid::{self, HumanoidState};
use placewright_core::{DataModel, InstanceId, Value};

use crate::controller::{climbing_due, running_due, swimming_due};

/// The signal that tells a speed in a state, and the speed, if it is due: `Running`
/// over the ground, `Swimming` in every direction, `Climbing` upwards.
pub(crate) fn speed_due(
    state: HumanoidState,
    velocity: [f32; 3],
    told: f32,
    entered: bool,
) -> Option<(&'static str, f32)> {
    match state {
        HumanoidState::Running => Some(("Running", running_due(velocity, told, entered)?)),
        HumanoidState::Swimming => Some(("Swimming", swimming_due(velocity, told, entered)?)),
        HumanoidState::Climbing => Some(("Climbing", climbing_due(velocity, told, entered)?)),
        _ => None,
    }
}

/// The signal that says a state is entered and left, for one that has such a signal.
fn active_signal(state: HumanoidState) -> Option<&'static str> {
    Some(match state {
        HumanoidState::Jumping => "Jumping",
        HumanoidState::Freefall => "FreeFalling",
        HumanoidState::GettingUp => "GettingUp",
        HumanoidState::FallingDown => "FallingDown",
        HumanoidState::Ragdoll => "Ragdoll",
        HumanoidState::PlatformStanding => "PlatformStanding",
        HumanoidState::StrafingNoPhysics => "Strafing",
        HumanoidState::Seated => "Seated",
        _ => return None,
    })
}

/// Queues the signal of a state entered or left. `Seated` says with what seat.
fn announce_active(
    model: &mut DataModel,
    humanoid: InstanceId,
    state: HumanoidState,
    active: bool,
) {
    let Some(signal) = active_signal(state) else {
        return;
    };
    let mut args = vec![Value::Bool(active)];
    if state == HumanoidState::Seated {
        let seat = humanoid::seat_of(model, humanoid).filter(|_| active);
        args.push(Value::Instance(seat));
        if active {
            let seated = &humanoid::observed(model, humanoid).seated;
            seated.set(seated.get().wrapping_add(1));
        }
    }
    model.fire_named(humanoid, signal, &args);
}

/// Queues what announces a change of state from `old` to `new`: the signal of the
/// state left, `StateChanged`, then the signal of the state entered. The state itself
/// is not written.
pub fn announce(
    model: &mut DataModel,
    humanoid: InstanceId,
    old: HumanoidState,
    new: HumanoidState,
) {
    announce_active(model, humanoid, old, false);
    model.fire_named(humanoid, "StateChanged", &[old.value(), new.value()]);
    announce_active(model, humanoid, new, true);
}

/// What one followed `Humanoid` has been told.
#[derive(Debug, Default)]
struct Followed {
    /// The speed over the ground last reported.
    speed: [f32; 3],
    /// The speed `Running` last told.
    told: f32,
}

/// The `Humanoid`s this side follows, with what their signals need.
#[derive(Debug, Default)]
pub struct Follower {
    followed: BTreeMap<InstanceId, Followed>,
}

impl Follower {
    /// A follower of nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// A `Humanoid` has gone from `old` to `new`, by its owner's word, and the state is
    /// already written: queues `StateChanged` and the rest, and `Running` or
    /// `Swimming` on entering that state.
    pub fn entered(
        &mut self,
        model: &mut DataModel,
        humanoid: InstanceId,
        old: HumanoidState,
        new: HumanoidState,
    ) {
        if old == new {
            return;
        }
        announce(model, humanoid, old, new);
        let followed = self.followed.entry(humanoid).or_default();
        if let Some((signal, now)) = speed_due(new, followed.speed, followed.told, true) {
            followed.told = now;
            model.fire_named(humanoid, signal, &[Value::Number(f64::from(now))]);
        }
    }

    /// The owner reports the velocity of the root part: `Running` fires while the
    /// `Humanoid` runs, and `Swimming` while it swims, as the controller fires them.
    pub fn moved(&mut self, model: &mut DataModel, humanoid: InstanceId, velocity: [f32; 3]) {
        let followed = self.followed.entry(humanoid).or_default();
        followed.speed = velocity;
        let state = humanoid::state(model, humanoid);
        if let Some((signal, now)) = speed_due(state, velocity, followed.told, false) {
            followed.told = now;
            model.fire_named(humanoid, signal, &[Value::Number(f64::from(now))]);
        }
    }

    /// Forgets every `Humanoid` that is gone from the tree.
    pub fn forget_gone(&mut self, model: &DataModel) {
        self.followed
            .retain(|humanoid, _| model.is_destroyed(*humanoid) == Ok(false));
    }
}
