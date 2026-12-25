//! The renderer's tests, in one program: each file is a module.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

mod gui;
mod highlight;
mod live;
mod models;
mod support;
mod terrain;
