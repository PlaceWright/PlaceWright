//! The rig and the clips that ship with the engine, from `assets/` in the repo. All
//! are original work; their sources are in `assets/source/`.

use placewright_core::value::asset::asset_id;

use crate::clip::Clip;
use crate::rig::Rig;
use crate::text::ParseError;

/// The content name of the default rig.
pub const DEFAULT_RIG: &str = "placewright://rigs/default";

/// The content names of the default animations: what an `Animation.AnimationId` is
/// set to for each.
pub const IDLE: &str = "placewright://animations/idle";
/// See [`IDLE`].
pub const WALK: &str = "placewright://animations/walk";
/// See [`IDLE`].
pub const JUMP: &str = "placewright://animations/jump";
/// See [`IDLE`].
pub const FALL: &str = "placewright://animations/fall";
/// See [`IDLE`].
pub const SWIM: &str = "placewright://animations/swim";
/// See [`IDLE`]. Treading water.
pub const SWIM_IDLE: &str = "placewright://animations/swimidle";

/// The default rig's text, as `assets/rigs/default.rig` holds it.
pub const RIG_TEXT: &str = include_str!("../../../assets/rigs/default.rig");

/// Each default clip's content name and text, as `assets/animations/` holds it.
pub const CLIP_TEXTS: [(&str, &str); 6] = [
    (IDLE, include_str!("../../../assets/animations/idle.anim")),
    (WALK, include_str!("../../../assets/animations/walk.anim")),
    (JUMP, include_str!("../../../assets/animations/jump.anim")),
    (FALL, include_str!("../../../assets/animations/fall.anim")),
    (SWIM, include_str!("../../../assets/animations/swim.anim")),
    (
        SWIM_IDLE,
        include_str!("../../../assets/animations/swimidle.anim"),
    ),
];

/// The default rig.
pub fn default_rig() -> Result<Rig, ParseError> {
    Rig::parse(RIG_TEXT)
}

/// The default clips, each with its content name.
pub fn clips() -> Result<Vec<(&'static str, Clip)>, ParseError> {
    CLIP_TEXTS
        .iter()
        .map(|(name, text)| Ok((*name, Clip::parse(text)?)))
        .collect()
}

/// The ids of the platform's default animations for an R15 character, as games and its
/// own documentation name them, each with ours that does the same.
const REPLACEMENTS: [(u64, &str); 8] = [
    (507766388, IDLE),
    (507766666, IDLE),
    (507777826, WALK),
    (507767714, WALK),
    (507765000, JUMP),
    (507767968, FALL),
    (507784897, SWIM),
    (507785072, SWIM_IDLE),
];

/// The content name of our animation that stands for one of the platform's default
/// animations. `None` for any other id.
pub fn replacement(id: &str) -> Option<&'static str> {
    let id = asset_id(id)?;
    let found = REPLACEMENTS.iter().find(|(theirs, _)| *theirs == id);
    found.map(|(_, ours)| *ours)
}
