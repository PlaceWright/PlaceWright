//! What the crates share about sounds.

/// The property of a `Sound` or an `AudioPlayer` that holds what was last done to it and
/// when, as the server did it: a client does the same on being told. No script sees it.
pub const CUE: &str = "PlaybackCue";

/// The properties each side works out for itself, from the clips it has and the wires it
/// sees, which no client is told.
const OF_THIS_SIDE: [&str; 4] = ["Connected", "IsLoaded", "IsReady", "TimeLength"];

/// The classes that have them.
const CLASSES: [&str; 4] = ["AudioPlayer", "AudioTextToSpeech", "Sound", "Wire"];

/// Whether a property of a class says something of this side alone.
pub fn is_of_this_side(class: &str, property: &str) -> bool {
    OF_THIS_SIDE.contains(&property) && CLASSES.contains(&class)
}

/// Whether a property is of one playing of a sound, and so no copy's.
pub fn is_of_one_playing(property: &str) -> bool {
    property == CUE
}
