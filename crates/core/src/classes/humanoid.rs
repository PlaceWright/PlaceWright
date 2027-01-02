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
use crate::value::{CFrame, Value};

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
    model
        .read(humanoid)
        .vector(WALK_DIRECTION)
        .unwrap_or_default()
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

/// The character of a `Humanoid` and its root part: what holds the `Humanoid`, unless
/// that is `Workspace` itself, and the part named `HumanoidRootPart` there.
pub fn root_part(model: &DataModel, humanoid: InstanceId) -> Option<(InstanceId, InstanceId)> {
    let character = model.parent(humanoid).ok()??;
    if Some(character) == model.service("Workspace") {
        return None;
    }
    let root = model.find_first_child(character, ROOT_PART_NAME).ok()??;
    model
        .is_a(root, "BasePart")
        .unwrap_or(false)
        .then_some((character, root))
}

/// The hidden property of a `Humanoid` and of an accessory that says what size it was
/// last brought to along each axis, against its own; and that of a `Humanoid`'s head.
pub const APPLIED_SCALE: &str = "AppliedScale";
/// See [`APPLIED_SCALE`].
pub const APPLIED_HEAD_SCALE: &str = "AppliedHeadScale";

/// The hidden property of a joint of an R15 character that says it turns only as far as
/// that of a standard one on Roblox, where a `BallSocketConstraint` beside it says so.
pub const LIMITED_JOINT: &str = "TurnsAsStandard";

/// The hidden property that counts the calls of `Humanoid:MoveTo`. It crosses to the
/// side that moves the character, which starts to walk when the number is one it has not
/// seen. The side that decides the tree counts in even numbers and one that follows it
/// in odd ones, so neither ever repeats a number the other gave.
pub const WALK_REQUEST: &str = "WalkToRequest";

/// Asks the `Humanoid` to walk to a point of the world, which goes with `part` from now
/// on if one is given. `follows` says this side's tree is a copy of another's.
pub fn request_walk(
    model: &mut DataModel,
    humanoid: InstanceId,
    point: [f32; 3],
    part: Option<InstanceId>,
    follows: bool,
) {
    let on = part.and_then(|part| model.read(part).cframe("CFrame"));
    let point = on.map_or(point, |on| on.point_to_object(point));
    // Fails only for class data without the properties, which then has no such walk.
    let _ = model.set(humanoid, "WalkToPart", Value::Instance(part));
    let _ = model.set(humanoid, "WalkToPoint", Value::Vector3(point));
    let next = walk_request(model, humanoid) + 1;
    let next = next + i64::from((next % 2 != 0) != follows);
    let _ = model.set_unchecked(humanoid, WALK_REQUEST, Value::Int(next));
}

/// The number of the last walk asked for; zero if none was.
pub fn walk_request(model: &DataModel, humanoid: InstanceId) -> i64 {
    model.read(humanoid).whole(WALK_REQUEST, 0)
}

/// Where in the world the `Humanoid` was last asked to walk: `WalkToPoint`, from
/// `WalkToPart` if that names a part.
pub fn walk_goal(model: &DataModel, humanoid: InstanceId) -> [f32; 3] {
    let read = model.read(humanoid);
    let point = read.finite_vector("WalkToPoint").unwrap_or_default();
    let on = read.instance_of("WalkToPart", "BasePart");
    on.and_then(|on| model.read(on).cframe("CFrame"))
        .map_or(point, |on| on.point_to_world(point))
}

/// The parts of a character's body that collide, by name: its head and torso.
pub const TRUNK: [&str; 4] = ["Head", "Torso", "UpperTorso", "LowerTorso"];

/// The limbs of a character's body, by name. They do not collide.
pub const LIMBS: [&str; 16] = [
    "Left Arm",
    "Right Arm",
    "Left Leg",
    "Right Leg",
    "LeftUpperArm",
    "LeftLowerArm",
    "LeftHand",
    "RightUpperArm",
    "RightLowerArm",
    "RightHand",
    "LeftUpperLeg",
    "LeftLowerLeg",
    "LeftFoot",
    "RightUpperLeg",
    "RightLowerLeg",
    "RightFoot",
];

/// The weld that holds a sitting character to its seat, by its name. It is in the seat,
/// with the seat as its `Part0` and the root part as its `Part1`.
pub const SEAT_WELD: &str = "SeatWeld";

/// The seat a `Humanoid` sits in: its `SeatPart`, if that is still in the tree.
pub fn seat_of(model: &DataModel, humanoid: InstanceId) -> Option<InstanceId> {
    let seat = model.read(humanoid).instance("SeatPart")?;
    matches!(model.parent(seat), Ok(Some(_))).then_some(seat)
}

/// The weld that holds the root part to the seat, if it is there.
pub fn seat_weld(model: &DataModel, seat: InstanceId, root: InstanceId) -> Option<InstanceId> {
    let children = model.children(seat).ok()?;
    children.into_iter().find(|weld| {
        model.is_a(*weld, "Weld").unwrap_or(false)
            && model.read(*weld).instance("Part1") == Some(root)
    })
}

/// How high the underside of a character's root part is above the floor it stands on:
/// its hip height and, for an R6 body, whose hip height is measured from the top of
/// its legs, the length of a leg.
pub fn standing_height(model: &DataModel, character: InstanceId, humanoid: InstanceId) -> f32 {
    let mut height = model.read(humanoid).number("HipHeight", 0.0);
    if matches!(model.get(humanoid, "RigType"), Ok(Value::Enum(item)) if item.value == 0) {
        if let Ok(Some(leg)) = model.find_first_child(character, "Left Leg") {
            height += model.read(leg).vector("Size").map_or(0.0, |size| size[1]);
        }
    }
    height
}

/// Where a sitting character's seat has its root part.
pub fn seated_frame(model: &DataModel, humanoid: InstanceId, root: InstanceId) -> Option<CFrame> {
    let seat = seat_of(model, humanoid)?;
    let weld = model.read(seat_weld(model, seat, root)?);
    let offset = weld.cframe("C0")? * weld.cframe("C1")?.inverse();
    Some(model.read(seat).cframe("CFrame")? * offset)
}

/// What the side that simulates or follows a `Humanoid` keeps with it for others to
/// read.
#[derive(Debug, Default)]
pub struct Observed {
    /// How many times it has entered `Seated`: a seat knows from it that the character
    /// has sat down, however far behind the side that moves it is.
    pub seated: std::cell::Cell<u32>,
    /// The velocity of what it last stood on.
    pub floor_velocity: std::cell::Cell<[f32; 3]>,
}

/// What is kept of a `Humanoid`; see [`Observed`].
pub fn observed(model: &DataModel, humanoid: InstanceId) -> std::rc::Rc<Observed> {
    model.attached::<Observed>(humanoid).unwrap_or_default()
}
