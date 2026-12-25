//! Videos: reading a WebM file of VP8 pictures and Vorbis sound, and finding the picture
//! it shows at a moment.
//!
//! VP8, Vorbis and WebM are free of royalties; the formats uploads take, MP4 and MOV, hold
//! codecs that are not, so the packager has a game's videos made WebM. See
//! `.claude/docs/design/video.md`.
//!
//! This crate is client-safe: no files, threads or clocks.

mod colour;
mod film;
mod webm;

pub use film::{Film, Picture, Projector, Soundtrack};

/// Checks a whole file: what it says of itself, its first picture and its sound.
pub fn check(bytes: Vec<u8>) -> Result<(), String> {
    let film = std::sync::Arc::new(Film::open(bytes)?);
    if let Some(mut sound) = film.soundtrack()? {
        while sound.step()?.is_none() {}
    }
    let mut projector = Projector::new(film);
    match projector.turn_to(0.0, 1) {
        Some(_) => Ok(()),
        None => Err("its first picture is damaged".to_owned()),
    }
}
