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
/// See [`IDLE`].
pub const CLIMB: &str = "placewright://animations/climb";
/// See [`IDLE`].
pub const SIT: &str = "placewright://animations/sit";
/// See [`IDLE`]. The arm that holds a tool.
pub const TOOL_NONE: &str = "placewright://animations/toolnone";
/// See [`IDLE`].
pub const TOOL_SLASH: &str = "placewright://animations/toolslash";
/// See [`IDLE`].
pub const TOOL_LUNGE: &str = "placewright://animations/toollunge";
/// See [`IDLE`]. An emote, as those after it are.
pub const WAVE: &str = "placewright://animations/wave";
/// See [`WAVE`].
pub const POINT: &str = "placewright://animations/point";
/// See [`WAVE`].
pub const DANCE: &str = "placewright://animations/dance";
/// See [`WAVE`].
pub const DANCE_2: &str = "placewright://animations/dance2";
/// See [`WAVE`].
pub const DANCE_3: &str = "placewright://animations/dance3";
/// See [`WAVE`].
pub const LAUGH: &str = "placewright://animations/laugh";
/// See [`WAVE`].
pub const CHEER: &str = "placewright://animations/cheer";

/// The default rig's text, as `assets/rigs/default.rig` holds it.
pub const RIG_TEXT: &str = include_str!("../../../assets/rigs/default.rig");

/// The content name and the text of each named file of `assets/animations/`.
macro_rules! clip_texts {
    ($($name:ident: $file:literal,)*) => {
        [$(($name, include_str!(concat!("../../../assets/animations/", $file, ".anim"))),)*]
    };
}

/// Each default clip's content name and text, as `assets/animations/` holds it.
pub const CLIP_TEXTS: [(&str, &str); 18] = clip_texts![
    IDLE: "idle",
    WALK: "walk",
    JUMP: "jump",
    FALL: "fall",
    SWIM: "swim",
    SWIM_IDLE: "swimidle",
    CLIMB: "climb",
    SIT: "sit",
    TOOL_NONE: "toolnone",
    TOOL_SLASH: "toolslash",
    TOOL_LUNGE: "toollunge",
    WAVE: "wave",
    POINT: "point",
    DANCE: "dance",
    DANCE_2: "dance2",
    DANCE_3: "dance3",
    LAUGH: "laugh",
    CHEER: "cheer",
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

/// The ids of the platform's default animations, as games name them, each with ours that
/// does the same. Those of the older character of six parts are here too, so that
/// nothing asks for the platform's own; ours move the parts of an R15 character alone.
const REPLACEMENTS: [(u64, &str); 50] = [
    (507766388, IDLE),
    (507766666, IDLE),
    (507766951, IDLE),
    (507777826, WALK),
    (507767714, WALK),
    (507765000, JUMP),
    (507767968, FALL),
    (507765644, CLIMB),
    (2506281703, SIT),
    (507784897, SWIM),
    (507785072, SWIM_IDLE),
    (507768375, TOOL_NONE),
    (522635514, TOOL_SLASH),
    (522638767, TOOL_LUNGE),
    (507770239, WAVE),
    (507770453, POINT),
    (507771019, DANCE),
    (507771955, DANCE),
    (507772104, DANCE),
    (507776043, DANCE_2),
    (507776720, DANCE_2),
    (507776879, DANCE_2),
    (507777268, DANCE_3),
    (507777451, DANCE_3),
    (507777623, DANCE_3),
    (507770818, LAUGH),
    (507770677, CHEER),
    // The older character's.
    (180435571, IDLE),
    (180435792, IDLE),
    (180426354, WALK),
    (125750702, JUMP),
    (180436148, FALL),
    (180436334, CLIMB),
    (178130996, SIT),
    (182393478, TOOL_NONE),
    (129967390, TOOL_SLASH),
    (129967478, TOOL_LUNGE),
    (128777973, WAVE),
    (128853357, POINT),
    (182435998, DANCE),
    (182491037, DANCE),
    (182491065, DANCE),
    (182436842, DANCE_2),
    (182491248, DANCE_2),
    (182491277, DANCE_2),
    (182436935, DANCE_3),
    (182491368, DANCE_3),
    (182491423, DANCE_3),
    (129423131, LAUGH),
    (129423030, CHEER),
];

/// The content name of our animation that stands for one of the platform's default
/// animations. `None` for any other id.
pub fn replacement(id: &str) -> Option<&'static str> {
    let id = asset_id(id)?;
    let found = REPLACEMENTS.iter().find(|(theirs, _)| *theirs == id);
    found.map(|(_, ours)| *ours)
}
