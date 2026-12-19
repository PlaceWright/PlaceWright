//! Sounds as plain samples, and the engine's own sounds, which are made in code as
//! its stand-in images are: nothing here was recorded or copied.
//!
//! This crate is client-safe: no files, threads, clocks or audio devices.

mod clip;
pub mod effects;

pub use clip::Clip;
