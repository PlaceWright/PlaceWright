//! Videos: reading a WebM file of VP8 pictures and Vorbis sound, and finding the picture
//! it shows at a moment.
//!
//! VP8, Vorbis and WebM are free of royalties; the formats uploads take, MP4 and MOV, hold
//! codecs that are not, so a game's videos are made WebM before they are packed. See
//! `.claude/docs/design/video.md`.
//!
//! This crate is client-safe: no files, threads or clocks.

mod colour;
mod film;
mod webm;

pub use film::{Film, Picture, Projector, Soundtrack};

/// How a developer makes a file the engine plays of any other.
pub const HOW_TO_MAKE: &str = "Make a WebM of VP8 and Vorbis of it, as with `ffmpeg -i video.mp4 \
     -c:v libvpx -b:v 2M -c:a libvorbis video.webm`";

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
