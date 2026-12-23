//! The device: the renderer on `wgpu`, and what is slow to make on it.

pub(crate) mod later;
#[cfg(target_arch = "wasm32")]
pub(crate) mod warm;
pub(crate) mod wgpu_renderer;
