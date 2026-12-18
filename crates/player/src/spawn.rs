//! Putting the player's character into the place. This is server-side work: it makes
//! instances and decides where they go, and knows nothing of input or drawing.

use placewright_character::CharacterSettings;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};

/// Where a character stands in a place with no spawn location: above the origin.
const NO_SPAWN: [f32; 3] = [0.0, 10.0, 0.0];

/// Builds the default rig as the player's character and stands it on the place's
/// first `SpawnLocation`, with the walk and jump numbers the place asks for.
pub fn spawn_character(model: &mut DataModel) -> Result<InstanceId, String> {
    let fail = |error: &dyn std::fmt::Display| format!("cannot spawn a character: {error}");
    let settings = CharacterSettings::from_starter_player(model);
    let rig = placewright_rig::bundled::default_rig().map_err(|error| fail(&error))?;
    let character = rig.build(model).map_err(|error| fail(&error))?;

    let number = |n: f32| Value::Number(f64::from(n));
    if let Ok(Some(humanoid)) = model.find_first_child_of_class(character, "Humanoid") {
        let wanted = [
            ("WalkSpeed", number(settings.walk_speed)),
            ("JumpHeight", number(settings.jump_height)),
            ("JumpPower", number(settings.jump_power)),
            ("UseJumpPower", Value::Bool(settings.use_jump_power)),
            ("MaxSlopeAngle", number(settings.max_slope_angle)),
        ];
        for (name, value) in wanted {
            model
                .set(humanoid, name, value)
                .map_err(|error| fail(&error))?;
        }
    }

    let workspace = model
        .create_service("Workspace")
        .map_err(|error| fail(&error))?;
    let position = spawn_point(model, workspace, settings.standing_height());
    if let Ok(Some(root)) = model.find_first_child(character, "HumanoidRootPart") {
        let cframe = CFrame::from_position(position);
        model
            .set(root, "CFrame", Value::CFrame(cframe))
            .map_err(|error| fail(&error))?;
    }
    model
        .set_parent(character, Some(workspace))
        .map_err(|error| fail(&error))?;
    placewright_rig::assemble_under(model, character);
    Ok(character)
}

/// Where the centre of a character's root part goes: standing on top of the first
/// `SpawnLocation` under `Workspace`.
fn spawn_point(model: &DataModel, workspace: InstanceId, standing_height: f32) -> [f32; 3] {
    let pad = model
        .descendants(workspace)
        .unwrap_or_default()
        .into_iter()
        .find(|id| model.is_a(*id, "SpawnLocation").unwrap_or(false));
    let Some(pad) = pad else {
        return NO_SPAWN;
    };
    match (model.get(pad, "CFrame"), model.get(pad, "Size")) {
        (Ok(Value::CFrame(at)), Ok(Value::Vector3(size))) => [
            at.position[0],
            at.position[1] + size[1] / 2.0 + standing_height,
            at.position[2],
        ],
        _ => NO_SPAWN,
    }
}
