//! The device: the renderer on `wgpu`, and what is slow to make on it.

mod capture;
mod draw;
pub(crate) mod faults;
pub(crate) mod graphics;
pub(crate) mod images;
pub(crate) mod later;
pub(crate) mod make;
mod over;
pub(crate) mod pipeline;
mod ready;
mod setup;
pub(crate) mod shaders;
mod shadow_pass;
pub(crate) mod targets;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod threaded;
mod viewports;
#[cfg(target_arch = "wasm32")]
pub(crate) mod warm;
pub(crate) mod wgpu_renderer;
mod window;
mod world_pass;
