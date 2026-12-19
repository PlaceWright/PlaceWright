//! Sounds as plain samples: reading a WAV file, the commands a runtime gives to play
//! one, the output a host hears them through, and a mixer for an output that fills a
//! device's buffer. The engine's own sounds are files in `assets/sounds/`.
//!
//! This crate is client-safe: no files, threads, clocks or audio devices.

mod clip;
mod mixer;
mod output;
pub mod wav;

pub use clip::Clip;
pub use mixer::Mixer;
pub use output::{Command, Heard, Output, Recording, Settings, Silent, VoiceId};

/// The content id of the sound a character makes when it dies.
pub const DEATH: &str = "placewright://sounds/death";

/// The death sound, as `assets/sounds/death.wav` holds it.
pub const DEATH_WAV: &[u8] = include_bytes!("../../../assets/sounds/death.wav");
