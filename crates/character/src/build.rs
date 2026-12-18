//! Making a character in the tree: a `Model` holding a `Humanoid` and its root part.
//!
//! This is the server's half. Nothing here decides when or where a character is made,
//! and nothing here moves one.

use placewright_core::humanoid::ROOT_PART_NAME;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};

/// The size of the root part, as documented for an R15 character.
pub const ROOT_PART_SIZE: [f32; 3] = [2.0, 2.0, 1.0];

/// The numbers a new character's `Humanoid` is given.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterSettings {
    /// The model's `Name`.
    pub name: String,
    /// `Humanoid.WalkSpeed`, in studs per second.
    pub walk_speed: f32,
    /// `Humanoid.JumpHeight`, in studs. Used when `use_jump_power` is false.
    pub jump_height: f32,
    /// `Humanoid.JumpPower`, in studs per second. Used when `use_jump_power` is true.
    pub jump_power: f32,
    /// `Humanoid.UseJumpPower`.
    pub use_jump_power: bool,
    /// `Humanoid.MaxSlopeAngle`, in degrees.
    pub max_slope_angle: f32,
    /// `Humanoid.HipHeight`: how far the underside of the root part is above the floor
    /// when the character stands. It belongs to the rig.
    pub hip_height: f32,
}

impl Default for CharacterSettings {
    /// The defaults of the `StarterPlayer` class, and a hip height of 2.
    fn default() -> Self {
        CharacterSettings {
            name: "Character".to_owned(),
            walk_speed: 16.0,
            jump_height: 7.2,
            jump_power: 50.0,
            use_jump_power: true,
            max_slope_angle: 89.0,
            hip_height: 2.0,
        }
    }
}

impl CharacterSettings {
    /// The settings the place asks for: `StarterPlayer`'s `CharacterWalkSpeed`,
    /// `CharacterJumpHeight`, `CharacterJumpPower`, `CharacterUseJumpPower` and
    /// `CharacterMaxSlopeAngle`. Anything the place does not say keeps its default.
    pub fn from_starter_player(model: &DataModel) -> Self {
        let mut settings = Self::default();
        let Some(starter) = model.service("StarterPlayer") else {
            return settings;
        };
        let number = |name: &str, into: &mut f32| match model.get(starter, name) {
            Ok(Value::Number(n)) => *into = n as f32,
            Ok(Value::Int(n)) => *into = n as f32,
            _ => {}
        };
        number("CharacterWalkSpeed", &mut settings.walk_speed);
        number("CharacterJumpHeight", &mut settings.jump_height);
        number("CharacterJumpPower", &mut settings.jump_power);
        number("CharacterMaxSlopeAngle", &mut settings.max_slope_angle);
        if let Ok(Value::Bool(use_power)) = model.get(starter, "CharacterUseJumpPower") {
            settings.use_jump_power = use_power;
        }
        settings
    }

    /// How far the centre of the root part is above the floor when the character
    /// stands: the hip height and half the root part.
    pub fn standing_height(&self) -> f32 {
        self.hip_height + ROOT_PART_SIZE[1] / 2.0
    }
}

/// The instances of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Character {
    /// The `Model`.
    pub model: InstanceId,
    /// Its `Humanoid`.
    pub humanoid: InstanceId,
    /// Its `HumanoidRootPart`, which is also the model's `PrimaryPart`.
    pub root_part: InstanceId,
}

/// Makes the smallest character there is and puts it under `Workspace`: a `Model`
/// holding a part named `HumanoidRootPart` at `cframe` and a `Humanoid` with the
/// given settings. The root part is its `PrimaryPart`, and it cannot be seen.
///
/// The model is put together first and parented last, so a script that waits for the
/// character finds it whole. Fails if the class data lacks one of the classes.
pub fn build_character(
    model: &mut DataModel,
    settings: &CharacterSettings,
    cframe: CFrame,
) -> Result<Character, Error> {
    let workspace = model.create_service("Workspace")?;
    let character = model.create("Model")?;
    model.set(character, "Name", Value::string(&*settings.name))?;

    let root_part = model.create("Part")?;
    model.set(root_part, "Name", Value::string(ROOT_PART_NAME))?;
    model.set(root_part, "Size", Value::Vector3(ROOT_PART_SIZE))?;
    model.set(root_part, "Transparency", Value::Number(1.0))?;
    model.set(root_part, "CFrame", Value::CFrame(cframe))?;
    model.set_parent(root_part, Some(character))?;
    model.set(character, "PrimaryPart", Value::Instance(Some(root_part)))?;

    let humanoid = model.create("Humanoid")?;
    if let Some(r15) = model.class_db().enum_item("HumanoidRigType", "R15") {
        let rig_type = Value::enum_item("HumanoidRigType", r15.value);
        model.set(humanoid, "RigType", rig_type)?;
    }
    let number = |n: f32| Value::Number(f64::from(n));
    model.set(humanoid, "HipHeight", number(settings.hip_height))?;
    model.set(humanoid, "WalkSpeed", number(settings.walk_speed))?;
    model.set(humanoid, "JumpHeight", number(settings.jump_height))?;
    model.set(humanoid, "JumpPower", number(settings.jump_power))?;
    model.set(
        humanoid,
        "UseJumpPower",
        Value::Bool(settings.use_jump_power),
    )?;
    model.set(humanoid, "MaxSlopeAngle", number(settings.max_slope_angle))?;
    model.set_parent(humanoid, Some(character))?;

    model.set_parent(character, Some(workspace))?;
    Ok(Character {
        model: character,
        humanoid,
        root_part,
    })
}
