//! The editor's tests, in one program: each file is a module. None opens a window: what is
//! clicked is clicked in the layout, and what is drawn is drawn off screen.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

// `intel_tex_2`'s encoder has a part in C++ and does not say that it needs C++'s library,
// which nothing else in this program brings.
#[cfg(target_os = "linux")]
#[link(name = "stdc++")]
extern "C" {}

mod assets;
mod building;
mod changing;
mod colours;
mod course;
mod keeping;
mod making;
mod places;
mod player;
mod playing;
mod program;
mod saving;
mod support;
mod themes;
mod tools;
mod uploads;
mod using;
mod worlds;
