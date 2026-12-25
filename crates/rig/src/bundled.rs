//! The rig and the clips that ship with the engine, from `assets/` in the repo. All
//! are original work; their sources are in `assets/source/`.

use placewright_core::value::asset::asset_id;

use crate::clip::Clip;
use crate::rig::Rig;
use crate::text::ParseError;

/// The content name of the default rig.
pub const DEFAULT_RIG: &str = "placewright://rigs/default";

/// The surfaces clothes lie on, round a limb and round the head of the default character:
/// the `CageMeshId` of the `WrapTarget` in each.
pub const LIMB_CAGE: &str = "placewright://avatar/cages/limb";
/// See [`LIMB_CAGE`].
pub const HEAD_CAGE: &str = "placewright://avatar/cages/head";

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

/// The content names of the same animations for a character of six parts, an R6 one.
pub mod classic {
    /// See [`super::IDLE`].
    pub const IDLE: &str = "placewright://animations/classic/idle";
    /// See [`super::WALK`].
    pub const WALK: &str = "placewright://animations/classic/walk";
    /// See [`super::JUMP`].
    pub const JUMP: &str = "placewright://animations/classic/jump";
    /// See [`super::FALL`].
    pub const FALL: &str = "placewright://animations/classic/fall";
    /// See [`super::SWIM`].
    pub const SWIM: &str = "placewright://animations/classic/swim";
    /// See [`super::SWIM_IDLE`].
    pub const SWIM_IDLE: &str = "placewright://animations/classic/swimidle";
    /// See [`super::CLIMB`].
    pub const CLIMB: &str = "placewright://animations/classic/climb";
    /// See [`super::SIT`].
    pub const SIT: &str = "placewright://animations/classic/sit";
    /// See [`super::TOOL_NONE`].
    pub const TOOL_NONE: &str = "placewright://animations/classic/toolnone";
    /// See [`super::TOOL_SLASH`].
    pub const TOOL_SLASH: &str = "placewright://animations/classic/toolslash";
    /// See [`super::TOOL_LUNGE`].
    pub const TOOL_LUNGE: &str = "placewright://animations/classic/toollunge";
    /// See [`super::WAVE`].
    pub const WAVE: &str = "placewright://animations/classic/wave";
    /// See [`super::POINT`].
    pub const POINT: &str = "placewright://animations/classic/point";
    /// See [`super::DANCE`].
    pub const DANCE: &str = "placewright://animations/classic/dance";
    /// See [`super::DANCE_2`].
    pub const DANCE_2: &str = "placewright://animations/classic/dance2";
    /// See [`super::DANCE_3`].
    pub const DANCE_3: &str = "placewright://animations/classic/dance3";
    /// See [`super::LAUGH`].
    pub const LAUGH: &str = "placewright://animations/classic/laugh";
    /// See [`super::CHEER`].
    pub const CHEER: &str = "placewright://animations/classic/cheer";
}

/// The default rig's text, as `assets/rigs/default.rig` holds it.
pub const RIG_TEXT: &str = include_str!("../../../assets/rigs/default.rig");

/// The text of the rig of the older kind, six parts, as `assets/rigs/classic.rig` holds
/// it.
pub const CLASSIC_RIG_TEXT: &str = include_str!("../../../assets/rigs/classic.rig");

/// The content name and the text of each named file of `assets/animations/`.
macro_rules! clip_texts {
    ($($name:path => $file:literal,)*) => {
        [$(($name, include_str!(concat!("../../../assets/animations/", $file, ".anim"))),)*]
    };
}

/// Each default clip's content name and text, as `assets/animations/` holds it.
pub const CLIP_TEXTS: [(&str, &str); 36] = clip_texts![
    IDLE => "idle",
    WALK => "walk",
    JUMP => "jump",
    FALL => "fall",
    SWIM => "swim",
    SWIM_IDLE => "swimidle",
    CLIMB => "climb",
    SIT => "sit",
    TOOL_NONE => "toolnone",
    TOOL_SLASH => "toolslash",
    TOOL_LUNGE => "toollunge",
    WAVE => "wave",
    POINT => "point",
    DANCE => "dance",
    DANCE_2 => "dance2",
    DANCE_3 => "dance3",
    LAUGH => "laugh",
    CHEER => "cheer",
    classic::IDLE => "classic/idle",
    classic::WALK => "classic/walk",
    classic::JUMP => "classic/jump",
    classic::FALL => "classic/fall",
    classic::SWIM => "classic/swim",
    classic::SWIM_IDLE => "classic/swimidle",
    classic::CLIMB => "classic/climb",
    classic::SIT => "classic/sit",
    classic::TOOL_NONE => "classic/toolnone",
    classic::TOOL_SLASH => "classic/toolslash",
    classic::TOOL_LUNGE => "classic/toollunge",
    classic::WAVE => "classic/wave",
    classic::POINT => "classic/point",
    classic::DANCE => "classic/dance",
    classic::DANCE_2 => "classic/dance2",
    classic::DANCE_3 => "classic/dance3",
    classic::LAUGH => "classic/laugh",
    classic::CHEER => "classic/cheer",
];

/// The default rig.
pub fn default_rig() -> Result<Rig, ParseError> {
    Rig::parse(RIG_TEXT)
}

/// The rig of the older kind.
pub fn classic_rig() -> Result<Rig, ParseError> {
    Rig::parse(CLASSIC_RIG_TEXT)
}

/// The default clips, each with its content name.
pub fn clips() -> Result<Vec<(&'static str, Clip)>, ParseError> {
    CLIP_TEXTS
        .iter()
        .map(|(name, text)| Ok((*name, Clip::parse(text)?)))
        .collect()
}

/// The ids of the platform's default animations, as games name them, each with ours that
/// does the same, for the same kind of character.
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
    (180435571, classic::IDLE),
    (180435792, classic::IDLE),
    (180426354, classic::WALK),
    (125750702, classic::JUMP),
    (180436148, classic::FALL),
    (180436334, classic::CLIMB),
    (178130996, classic::SIT),
    (182393478, classic::TOOL_NONE),
    (129967390, classic::TOOL_SLASH),
    (129967478, classic::TOOL_LUNGE),
    (128777973, classic::WAVE),
    (128853357, classic::POINT),
    (182435998, classic::DANCE),
    (182491037, classic::DANCE),
    (182491065, classic::DANCE),
    (182436842, classic::DANCE_2),
    (182491248, classic::DANCE_2),
    (182491277, classic::DANCE_2),
    (182436935, classic::DANCE_3),
    (182491368, classic::DANCE_3),
    (182491423, classic::DANCE_3),
    (129423131, classic::LAUGH),
    (129423030, classic::CHEER),
];

/// The content name of our animation that stands for one of the platform's default
/// animations. `None` for any other id.
pub fn replacement(id: &str) -> Option<&'static str> {
    let id = asset_id(id)?;
    let found = REPLACEMENTS.iter().find(|(theirs, _)| *theirs == id);
    found.map(|(_, ours)| *ours)
}
