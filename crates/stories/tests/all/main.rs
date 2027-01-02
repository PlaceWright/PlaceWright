//! The stories' tests, in one program: each file is a module. None opens a window: what is
//! clicked is clicked in the layout, and what is drawn is drawn off screen. The game they are
//! of is `fixtures/projects/stories`, whose libraries are stand-ins written for it.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

// `intel_tex_2`'s encoder has a part in C++ and does not say that it needs C++'s library,
// which nothing else in this program brings.
#[cfg(target_os = "linux")]
#[link(name = "stdc++")]
extern "C" {}

mod finding;
mod kinds;
mod saving;
mod shots;
mod support;
mod using;
