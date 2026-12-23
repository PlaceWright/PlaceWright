//! The physics interface, the Rapier world behind it, and the DataModel sync.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. `clippy.toml` in this crate enforces that.
//!
//! - [`PhysicsWorld`] is the interface, in our own types only. The engine behind it can
//!   be swapped without touching a caller.
//! - [`RapierWorld`] is the one implementation.
//! - [`Physics`] mirrors the parts under `Workspace` into a world, steps it, and writes
//!   the simulated transforms back.
//!
//! Lengths are studs, times are seconds. The design is in `.claude/docs/design/physics.md`.

mod assembly;
mod chains;
mod constraint;
mod material;
mod rapier;
mod sync;
mod terrain;
mod water;
mod world;

pub use rapier::RapierWorld;
pub use sync::{PartHit, Physics, SUBSTEPS, TERRAIN_CHUNKS_PER_SYNC, WATER_DENSITY, WATER_DRAG};
pub use terrain::TerrainMaterials;
pub use water::TerrainWater;
pub use world::{
    BodyId, BoxDesc, CapsuleDesc, GroundHit, JointAxis, JointDesc, JointId, MemberDesc, MeshDesc,
    Motion, PhysicsWorld, RayHit, Surface,
};
