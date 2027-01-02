//! The renderer's tests, in one program: each file is a module.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

// `intel_tex_2`'s encoder has a part in C++ and does not say that it needs C++'s library,
// which nothing else in this program brings.
#[cfg(target_os = "linux")]
#[link(name = "stdc++")]
extern "C" {}

mod gui;
mod highlight;
mod live;
mod lost;
mod models;
mod sky;
mod support;
mod terrain;
mod window;
