//! Voxel terrain: the grid of voxels, reading the grid a place file stores, and the
//! mesh of its surface that the renderer draws and physics collides with. [`join`] joins
//! three versions of a terrain.
//!
//! A voxel is a cube 4 studs wide. It holds a solid material with how much of the
//! voxel it fills, and how much water is in it. Voxels are kept in chunks of 32 a side.
//!
//! This crate is client-safe: no files, threads or clocks, and no dependencies.

mod decode;
pub mod far;
mod grid;
pub mod join;
mod live;
mod material;
mod mesh;
mod slots;

pub use decode::DecodeError;
pub use grid::{Chunk, Grid, Voxel, CHUNK, CHUNK_STUDS, VOXEL_STUDS};
pub use live::Live;
pub use material::{Material, Shape};
pub use mesh::{mesh_chunk, ChunkMesh, Mesh, Mesher};
pub use slots::{
    Slot, SlotLook, Slots, SlotsError, FIRST_CUSTOM, FREED_COLOR, NEW_PLACE_COLORS, SLOTS,
};
