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

mod air;
mod answers;
mod assembly;
mod bulk;
mod buoyancy;
mod constraint;
mod controllers;
mod cuts;
mod films;
mod ladder;
mod load;
mod local;
mod lookup;
mod material;
mod mirror;
mod movers;
mod parts;
mod rapier;
mod sensors;
mod shape;
mod solids;
mod step;
mod sync;
mod terrain;
mod vehicles;
mod welds;
mod world;

pub use answers::Answers;
pub use bulk::Bulk;
pub use buoyancy::{WATER_DENSITY, WATER_DRAG};
pub use cuts::{are_cuts, read_cuts, write_cuts};
pub use ladder::{climbable, Rung, RUNG_GAP};
pub use load::Load;
pub use placewright_core::world::{Filter, PartHit, Probe, Sending};
pub use rapier::RapierWorld;
pub use shape::{CutMesh, Fit, HullId, Hulls, MeshShape};
pub use solids::describe::collides_as;
pub use solids::joints::Held;
pub use sync::{Physics, SUBSTEPS};
pub use terrain::body::TERRAIN_CHUNKS_PER_SYNC;
pub use terrain::making::Runner;
pub use terrain::water::TerrainWater;
pub use terrain::TerrainMaterials;
pub use world::{
    BodyId, BoxDesc, CapsuleDesc, Contact, Form, GroundHit, JointAxis, JointDesc, JointId,
    LimbDesc, MadePiece, MemberDesc, MeshDesc, Motion, PhysicsWorld, RayHit, Rider, Surface,
};
