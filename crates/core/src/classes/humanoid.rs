//! What a `Humanoid`'s script API and its controller share. Both sides read and write
//! the same properties of the instance, so neither names the other.
//!
//! Two of the properties are ones scripts cannot see. The class data lists them as
//! hidden and not scriptable:
//!
//! - [`WALK_DIRECTION`] holds what `Humanoid:Move` asked for;
//! - [`STATE`] holds what `Humanoid:GetState` returns. `Humanoid:ChangeState` writes
//!   it, and the controller notices that it is not the state it last wrote.

use crate::tree::datamodel::{DataModel, InstanceId};
use crate::value::Value;

/// The class.
pub const CLASS: &str = "Humanoid";

/// The name of the part a `Humanoid` moves: the child of that name of its parent.
pub const ROOT_PART_NAME: &str = "HumanoidRootPart";

/// The property of a character's root part that holds its velocity, in studs per
/// second: whoever simulates the character writes it.
pub const ROOT_VELOCITY: &str = "AssemblyLinearVelocity";

/// The hidden property that holds the direction `Humanoid:Move` asked for, in world
/// space.
pub const WALK_DIRECTION: &str = "WalkDirection";

/// The hidden property that holds the state.
pub const STATE: &str = "NetworkHumanoidState";

/// The enum of the states.
pub const STATE_ENUM: &str = "HumanoidStateType";

/// A state of a `Humanoid`: an item of the `HumanoidStateType` enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HumanoidState {
    FallingDown,
    Ragdoll,
    GettingUp,
    Jumping,
    Swimming,
    Freefall,
    Flying,
    Landed,
    Running,
    RunningNoPhysics,
    StrafingNoPhysics,
    Climbing,
    Seated,
    PlatformStanding,
    Dead,
    Physics,
    /// The state of a `Humanoid` nothing has simulated yet.
    None,
}

impl HumanoidState {
    /// Every state, in the order of their numbers.
    pub const ALL: [HumanoidState; 17] = [
        HumanoidState::FallingDown,
        HumanoidState::Ragdoll,
        HumanoidState::GettingUp,
        HumanoidState::Jumping,
        HumanoidState::Swimming,
        HumanoidState::Freefall,
        HumanoidState::Flying,
        HumanoidState::Landed,
        HumanoidState::Running,
        HumanoidState::RunningNoPhysics,
        HumanoidState::StrafingNoPhysics,
        HumanoidState::Climbing,
        HumanoidState::Seated,
        HumanoidState::PlatformStanding,
        HumanoidState::Dead,
        HumanoidState::Physics,
        HumanoidState::None,
    ];

    /// The item's name.
    pub fn name(self) -> &'static str {
        match self {
            HumanoidState::FallingDown => "FallingDown",
            HumanoidState::Ragdoll => "Ragdoll",
            HumanoidState::GettingUp => "GettingUp",
            HumanoidState::Jumping => "Jumping",
            HumanoidState::Swimming => "Swimming",
            HumanoidState::Freefall => "Freefall",
            HumanoidState::Flying => "Flying",
            HumanoidState::Landed => "Landed",
            HumanoidState::Running => "Running",
            HumanoidState::RunningNoPhysics => "RunningNoPhysics",
            HumanoidState::StrafingNoPhysics => "StrafingNoPhysics",
            HumanoidState::Climbing => "Climbing",
            HumanoidState::Seated => "Seated",
            HumanoidState::PlatformStanding => "PlatformStanding",
            HumanoidState::Dead => "Dead",
            HumanoidState::Physics => "Physics",
            HumanoidState::None => "None",
        }
    }

    /// The item's number.
    pub fn number(self) -> u32 {
        match self {
            HumanoidState::FallingDown => 0,
            HumanoidState::Ragdoll => 1,
            HumanoidState::GettingUp => 2,
            HumanoidState::Jumping => 3,
            HumanoidState::Swimming => 4,
            HumanoidState::Freefall => 5,
            HumanoidState::Flying => 6,
            HumanoidState::Landed => 7,
            HumanoidState::Running => 8,
            HumanoidState::RunningNoPhysics => 10,
            HumanoidState::StrafingNoPhysics => 11,
            HumanoidState::Climbing => 12,
            HumanoidState::Seated => 13,
            HumanoidState::PlatformStanding => 14,
            HumanoidState::Dead => 15,
            HumanoidState::Physics => 16,
            HumanoidState::None => 18,
        }
    }

    /// The state of that number.
    pub fn from_number(number: u32) -> Option<HumanoidState> {
        Self::ALL.into_iter().find(|state| state.number() == number)
    }

    /// The state as a property value or a signal argument.
    pub fn value(self) -> Value {
        Value::enum_item(STATE_ENUM, self.number())
    }
}

/// The state a `Humanoid` is in: [`HumanoidState::None`] until something simulates it.
pub fn state(model: &DataModel, humanoid: InstanceId) -> HumanoidState {
    match model.get(humanoid, STATE) {
        Ok(Value::Enum(item)) => HumanoidState::from_number(item.value),
        _ => None,
    }
    .unwrap_or(HumanoidState::None)
}

/// Writes the state. No event is queued: the controller announces a change of state
/// itself, through `StateChanged`.
pub fn set_state(model: &mut DataModel, humanoid: InstanceId, state: HumanoidState) {
    // Fails only for class data without the property, which then has no states.
    let _ = model.set_quietly(humanoid, STATE, state.value());
}

/// The direction `Humanoid:Move` last asked for, in world space; zero if none.
pub fn walk_direction(model: &DataModel, humanoid: InstanceId) -> [f32; 3] {
    match model.get(humanoid, WALK_DIRECTION) {
        Ok(Value::Vector3(direction)) => direction,
        _ => [0.0; 3],
    }
}

/// Asks the `Humanoid` to walk in a direction of the world. No event is queued.
pub fn set_walk_direction(model: &mut DataModel, humanoid: InstanceId, direction: [f32; 3]) {
    let _ = model.set_quietly(humanoid, WALK_DIRECTION, Value::Vector3(direction));
}

/// The states a `Humanoid` may not enter, kept with the instance: one bit for each
/// state's number. `Humanoid:SetStateEnabled` writes it and the controller reads it.
#[derive(Debug, Default)]
pub struct DisabledStates(std::cell::Cell<u32>);

/// Whether the `Humanoid` may enter a state, as `Humanoid:GetStateEnabled` tells.
/// Every state is enabled until a script says otherwise.
pub fn state_enabled(model: &DataModel, humanoid: InstanceId, state: HumanoidState) -> bool {
    model
        .attached::<DisabledStates>(humanoid)
        .map_or(true, |disabled| {
            disabled.0.get() & (1 << state.number()) == 0
        })
}

/// Lets the `Humanoid` enter a state or keeps it out, as `Humanoid:SetStateEnabled`
/// does.
pub fn set_state_enabled(
    model: &DataModel,
    humanoid: InstanceId,
    state: HumanoidState,
    enabled: bool,
) {
    if let Ok(disabled) = model.attached::<DisabledStates>(humanoid) {
        let bit = 1 << state.number();
        let now = disabled.0.get();
        disabled.0.set(if enabled { now & !bit } else { now | bit });
    }
}
