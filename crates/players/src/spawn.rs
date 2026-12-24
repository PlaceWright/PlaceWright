//! Where a character spawns, and building it there.

use placewright_core::humanoid::{CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, Error, InstanceId, Value};
use placewright_rig::Rig;

use crate::appearance::{dress, DESCRIPTION};

/// The name of the `Model` under `StarterPlayer` that replaces the default rig.
const STARTER_CHARACTER: &str = "StarterCharacter";

/// The name of the `HumanoidDescription` under `StarterPlayer` that every player's
/// character looks as.
const STARTER_DESCRIPTION: &str = "StarterHumanoidDescription";

/// The name of the `Humanoid` under `StarterPlayer` that replaces the default one.
const STARTER_HUMANOID: &str = "StarterHumanoid";

/// What `StarterPlayer` says of a character's `Humanoid`: the property there, and the
/// property of the `Humanoid` it sets.
const STARTER_SETTINGS: [(&str, &str); 9] = [
    ("CharacterWalkSpeed", "WalkSpeed"),
    ("CharacterJumpHeight", "JumpHeight"),
    ("CharacterJumpPower", "JumpPower"),
    ("CharacterUseJumpPower", "UseJumpPower"),
    ("CharacterMaxSlopeAngle", "MaxSlopeAngle"),
    ("CharacterBreakJointsOnDeath", "BreakJointsOnDeath"),
    ("AutoJumpEnabled", "AutoJumpEnabled"),
    ("NameDisplayDistance", "NameDisplayDistance"),
    ("HealthDisplayDistance", "HealthDisplayDistance"),
];

/// Where a character is put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpawnPoint {
    /// The point the character stands on.
    pub(crate) floor: [f32; 3],
    /// The turn about the vertical it faces, in radians. Zero looks along -Z.
    pub(crate) yaw: f32,
    /// Seconds its `ForceField` lasts; none if zero.
    pub(crate) protection: f64,
}

/// How far apart over the ground, in studs, the root parts of two characters must be
/// for a spawn point to count as free: the width of two characters' bodies, and a
/// stud between them.
pub(crate) const SPAWN_CLEARANCE: f32 = 3.0;

/// With no usable `SpawnLocation` a character stands at the origin.
const NO_SPAWN: SpawnPoint = SpawnPoint {
    floor: [0.0; 3],
    yaw: 0.0,
    protection: 0.0,
};

fn is_spawn(model: &DataModel, id: InstanceId) -> bool {
    model.is_a(id, "SpawnLocation").unwrap_or(false)
}

/// Whether the player may spawn at the `SpawnLocation`: it is neutral, or the player
/// is on a team and its colour is the spawn's.
fn open_to(model: &DataModel, spawn: InstanceId, player: InstanceId) -> bool {
    if model.read(spawn).flag("Neutral", true) {
        return true;
    }
    !model.read(player).flag("Neutral", true)
        && matches!(
            (model.get(spawn, "TeamColor"), model.get(player, "TeamColor")),
            (Ok(spawn), Ok(player)) if spawn == player && spawn != Value::Nil
        )
}

/// Chooses where the player's character spawns.
///
/// The first character of a player who was teleported to a `SpawnLocation` by name
/// appears there. `Player.RespawnLocation` is used if it is a `SpawnLocation` under `Workspace` that
/// is open to the player. Otherwise every enabled `SpawnLocation` under `Workspace`
/// that is open to the player is a candidate, and `random` picks among them.
pub(crate) fn choose(
    model: &DataModel,
    player: InstanceId,
    random: &mut dyn FnMut() -> u32,
) -> SpawnPoint {
    let Some(workspace) = model.service("Workspace") else {
        return NO_SPAWN;
    };
    let named = crate::arriving::take(model, player).and_then(|name| {
        let named = |id: &InstanceId| {
            is_spawn(model, *id)
                && model.name(*id).is_ok_and(|own| *own == *name)
                && model.read(*id).flag("Enabled", true)
                && open_to(model, *id, player)
        };
        let all = model.descendants(workspace).unwrap_or_default();
        all.into_iter().find(named)
    });
    let respawn = model
        .read(player)
        .instance_of("RespawnLocation", "SpawnLocation");
    let asked = named.or(respawn).filter(|spawn| {
        model.is_descendant_of(*spawn, workspace).unwrap_or(false) && open_to(model, *spawn, player)
    });
    let spawn = asked.or_else(|| {
        let open: Vec<InstanceId> = model
            .descendants(workspace)
            .unwrap_or_default()
            .into_iter()
            .filter(|id| is_spawn(model, *id))
            .filter(|id| model.read(*id).flag("Enabled", true) && open_to(model, *id, player))
            .collect();
        match open.len() {
            0 => None,
            1 => Some(open[0]),
            many => Some(open[random() as usize % many]),
        }
    });
    let Some(spawn) = spawn else {
        return NO_SPAWN;
    };
    let read = model.read(spawn);
    let (Some(at), Some(size)) = (read.cframe("CFrame"), read.vector("Size")) else {
        return NO_SPAWN;
    };
    // The top of the pad, however it is turned: half its extent along the vertical.
    let up = at.rotation[1];
    let half_height: f32 = (0..3).map(|axis| (up[axis] * size[axis]).abs() / 2.0).sum();
    let look = at.look_vector();
    let flat = (look[0] * look[0] + look[2] * look[2]).sqrt();
    let centre = [at.position[0], at.position[1] + half_height, at.position[2]];
    SpawnPoint {
        floor: free_spot(model, workspace, &at, size, centre),
        yaw: if flat > 1e-4 {
            (-look[0]).atan2(-look[2])
        } else {
            0.0
        },
        protection: read.wide_number("Duration", 0.0).max(0.0),
    }
}

/// The root parts of the characters under `Workspace`.
fn standing(model: &DataModel, workspace: InstanceId) -> Vec<[f32; 3]> {
    let mut found = Vec::new();
    for id in model.descendants(workspace).unwrap_or_default() {
        if !model.is_a(id, HUMANOID).unwrap_or(false) {
            continue;
        }
        let Ok(Some(character)) = model.parent(id) else {
            continue;
        };
        if let Ok(Some(root)) = model.find_first_child(character, ROOT_PART_NAME) {
            if let Some(at) = model.read(root).cframe("CFrame") {
                found.push(at.position);
            }
        }
    }
    found
}

/// The point on top of the pad to stand a character on: its centre, or, if another
/// character stands there, the nearest point on the pad that none stands near, tried
/// in rings [`SPAWN_CLEARANCE`] apart. A pad with no room left gives its centre.
fn free_spot(
    model: &DataModel,
    workspace: InstanceId,
    pad: &CFrame,
    size: [f32; 3],
    centre: [f32; 3],
) -> [f32; 3] {
    let others = standing(model, workspace);
    let free = |point: [f32; 3]| {
        others.iter().all(|other| {
            let (dx, dz) = (other[0] - point[0], other[2] - point[2]);
            (dx * dx + dz * dz).sqrt() >= SPAWN_CLEARANCE
        })
    };
    if free(centre) {
        return centre;
    }
    let (right, back) = (pad.right_vector(), pad.back_vector());
    let (half_x, half_z) = (size[0] / 2.0, size[2] / 2.0);
    for ring in 1..=8 {
        let radius = SPAWN_CLEARANCE * ring as f32;
        let around = 8 * ring;
        for step in 0..around {
            let angle = std::f32::consts::TAU * step as f32 / around as f32;
            // From the right of the pad round, so that the first is beside the
            // character at the centre rather than ahead of it.
            let (x, z) = (radius * angle.cos(), radius * angle.sin());
            if x.abs() > half_x || z.abs() > half_z {
                continue;
            }
            let point = [
                centre[0] + right[0] * x + back[0] * z,
                centre[1] + right[1] * x + back[1] * z,
                centre[2] + right[2] * x + back[2] * z,
            ];
            if free(point) {
                return point;
            }
        }
    }
    centre
}

/// A child of `StarterPlayer` of that name and class.
fn starter(model: &DataModel, name: &str, class: &str) -> Option<InstanceId> {
    let starter_player = model.service("StarterPlayer")?;
    let found = model.find_first_child(starter_player, name).ok()??;
    model.is_a(found, class).unwrap_or(false).then_some(found)
}

/// How the place says every player looks, if it does.
pub(crate) fn starter_description(model: &DataModel) -> Option<InstanceId> {
    starter(model, STARTER_DESCRIPTION, DESCRIPTION)
}

/// Whether the place brings its own character, which nothing dresses.
pub(crate) fn has_own_character(model: &DataModel) -> bool {
    starter(model, STARTER_CHARACTER, "Model").is_some()
}

/// Gives the default rig the place's `StarterHumanoid` in place of its own. The rig
/// keeps what belongs to it: the hip height, the rig type and an `Animator`.
fn replace_humanoid(
    model: &mut DataModel,
    character: InstanceId,
    starter_humanoid: InstanceId,
) -> Result<(), Error> {
    let humanoid = model.clone_tree(starter_humanoid)?;
    model.set(humanoid, "Name", Value::string("Humanoid"))?;
    if let Some(old) = model.find_first_child_of_class(character, HUMANOID)? {
        for name in ["HipHeight", "RigType"] {
            let value = model.get(old, name)?;
            model.set(humanoid, name, value)?;
        }
        if model
            .find_first_child_of_class(humanoid, "Animator")?
            .is_none()
        {
            if let Some(animator) = model.find_first_child_of_class(old, "Animator")? {
                model.set_parent(animator, Some(humanoid))?;
            }
        }
        model.destroy(old)?;
    }
    model.set_parent(humanoid, Some(character))
}

/// Builds the player's character and stands it at the spawn point, under `Workspace`.
///
/// The character is the place's `StarterCharacter` if `StarterPlayer` holds a `Model`
/// of that name, and the given rig otherwise. The rig's `Humanoid` is the place's
/// `StarterHumanoid` if there is one; otherwise it takes its walk and jump numbers
/// from `StarterPlayer`. The model is named after the player and its `Humanoid` shows
/// the player's display name. It is put together first and parented last, so whoever
/// waits for the character finds it whole.
pub(crate) fn build(
    model: &mut DataModel,
    rig: &Rig,
    player: InstanceId,
    point: &SpawnPoint,
) -> Result<InstanceId, Error> {
    let workspace = model.create_service("Workspace")?;
    let character = match starter(model, STARTER_CHARACTER, "Model") {
        Some(custom) => model.clone_tree(custom)?,
        None => {
            let character = dress::build(model, rig, false)?;
            match starter(model, STARTER_HUMANOID, HUMANOID) {
                Some(starter_humanoid) => replace_humanoid(model, character, starter_humanoid)?,
                None => apply_starter_settings(model, character)?,
            }
            character
        }
    };
    let name = model.name(player)?;
    model.set(character, "Name", Value::String(name))?;

    let mut standing = 0.0;
    if let Some(humanoid) = model.find_first_child_of_class(character, HUMANOID)? {
        if let Ok(display @ Value::String(_)) = model.get(player, "DisplayName") {
            model.set(humanoid, "DisplayName", display)?;
        }
        let full = model.get(humanoid, "MaxHealth")?;
        model.set(humanoid, "Health", full)?;
        standing += placewright_core::humanoid::standing_height(model, character, humanoid);
    }
    if let Some(root) = model.find_first_child(character, ROOT_PART_NAME)? {
        if let Some(size) = model.read(root).vector("Size") {
            standing += size[1] / 2.0;
        }
        let [x, y, z] = point.floor;
        let cframe = CFrame::upright([x, y + standing, z], point.yaw);
        // The whole of it goes there, so that what is welded on stays where it is held.
        if let Some(from) = model.read(root).cframe("CFrame") {
            let shift = cframe.times(&from.inverse());
            for part in model.descendants(character)? {
                if !model.read(part).is("BasePart") {
                    continue;
                }
                if let Some(at) = model.read(part).cframe("CFrame") {
                    model.set(part, "CFrame", Value::CFrame(shift.times(&at)))?;
                }
            }
        }
        model.set(root, "CFrame", Value::CFrame(cframe))?;
    }
    if point.protection > 0.0 {
        let field = model.create("ForceField")?;
        model.set_parent(field, Some(character))?;
    }
    placewright_rig::assemble_under(model, character);
    model.set_parent(character, Some(workspace))?;
    Ok(character)
}

/// Sets the `Humanoid`'s walk and jump numbers to what `StarterPlayer` says.
fn apply_starter_settings(model: &mut DataModel, character: InstanceId) -> Result<(), Error> {
    let Some(starter_player) = model.service("StarterPlayer") else {
        return Ok(());
    };
    let Some(humanoid) = model.find_first_child_of_class(character, HUMANOID)? else {
        return Ok(());
    };
    for (from, to) in STARTER_SETTINGS {
        match model.get(starter_player, from) {
            Ok(Value::Nil) | Err(_) => {}
            Ok(value) => model.set(humanoid, to, value)?,
        }
    }
    // Without the classic death a body stays whole when it dies.
    if !model.read(starter_player).flag("ClassicDeath", true) {
        model.set(humanoid, "BreakJointsOnDeath", Value::Bool(false))?;
    }
    Ok(())
}
