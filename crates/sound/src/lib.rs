//! Sounds as plain samples: reading a WAV, an Ogg Vorbis or an MP3 file, the mix
//! a runtime makes of what is to be heard, the engine that renders one, and the output a
//! host hears it through. The engine's own sounds are files in `assets/sounds/`.
//!
//! This crate is client-safe: no files, threads, clocks or audio devices.

mod clip;
mod engine;
mod layout;
mod length;
pub mod mix;
mod mp3;
mod ogg;
mod output;
mod reader;
mod roll_off;
mod vorbis;
pub mod wav;
mod wire;

pub use clip::Clip;
pub use engine::{gain_at, Engine, Level, Reading};
pub use layout::{Layout, Speaker, SPEAKERS};
pub use length::{read_lengths, seconds, write_lengths};
pub use mix::{Mix, NodeId};
pub use output::{Command, Heard, Late, Output, Recording, Settings, Silent};
pub use reader::{read, Reader};
pub use roll_off::{rolled_off, spread};
pub use vorbis::Vorbis;
pub use wire::{read_mix, read_reading, write_mix, write_reading};

/// The content id of the sound a character makes when it dies.
pub const DEATH: &str = "placewright://sounds/death";

/// The death sound, as `assets/sounds/death.wav` holds it.
pub const DEATH_WAV: &[u8] = include_bytes!("../../../assets/sounds/death.wav");

/// The sounds the default script plays for a character, each by its content id.
pub const CHARACTER_SOUNDS: [(&str, &[u8]); 9] = [
    (DEATH, DEATH_WAV),
    (
        "placewright://sounds/climbing",
        include_bytes!("../../../assets/sounds/climbing.wav"),
    ),
    (
        "placewright://sounds/falling",
        include_bytes!("../../../assets/sounds/falling.wav"),
    ),
    (
        "placewright://sounds/getting_up",
        include_bytes!("../../../assets/sounds/getting_up.wav"),
    ),
    (
        "placewright://sounds/jumping",
        include_bytes!("../../../assets/sounds/jumping.wav"),
    ),
    (
        "placewright://sounds/landing",
        include_bytes!("../../../assets/sounds/landing.wav"),
    ),
    (
        "placewright://sounds/running",
        include_bytes!("../../../assets/sounds/running.wav"),
    ),
    (
        "placewright://sounds/splash",
        include_bytes!("../../../assets/sounds/splash.wav"),
    ),
    (
        "placewright://sounds/swimming",
        include_bytes!("../../../assets/sounds/swimming.wav"),
    ),
];
