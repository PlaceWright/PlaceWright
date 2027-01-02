//! The list of how long each sound and each video of a pack is, for its server's half.

use placewright_core::video;
use placewright_pack::{ids, Kind, PackBuilder};
use placewright_video::Film;

/// Adds the list, of the sounds and videos the pack has so far and of the engine's own
/// sounds. One that cannot be read is left out: a client says so as it loads it.
pub fn list(builder: &mut PackBuilder) {
    let engine = placewright_sound::CHARACTER_SOUNDS.into_iter();
    let engine = engine.map(|(id, bytes)| (vec![id], bytes));
    let mut lengths = Vec::new();
    for (names, bytes) in engine.chain(builder.named(Kind::Sound)) {
        if let Ok(seconds) = placewright_sound::seconds(bytes) {
            lengths.extend(names.into_iter().map(|name| (name.to_owned(), seconds)));
        }
    }
    for (names, bytes) in builder.named(Kind::Video) {
        if let Ok(film) = Film::open(bytes.to_vec()) {
            let listed = |name: &str| (video::listed(name, film.size()), film.length());
            lengths.extend(names.into_iter().map(listed));
        }
    }
    let list = placewright_sound::write_lengths(&lengths);
    builder.add(ids::SOUND_LENGTHS, Kind::SoundLengths, list);
}
