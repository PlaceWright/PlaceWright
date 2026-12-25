//! Voxel terrain as a frame holds it, and the work on it that needs no device.
//!
//! The terrain's surface reaches the renderer already meshed, in chunks: triangles in
//! studs, with each corner's normal and material. The renderer uploads each chunk's
//! triangles once, uploads again only the chunks the [`TerrainMesh`] says changed, and
//! draws the chunks the camera can see.

pub(crate) mod blades;
mod chunks;
mod fitter;
pub(crate) mod grass;
pub(crate) mod group;
mod layers;
mod material;
mod mesh;
pub(crate) mod terrain_painter;
mod terrain_pipelines;
mod vertices;
mod water;

use std::rc::Rc;

pub use material::{
    TerrainImage, TerrainMaterial, TerrainTiling, DEFAULT_MATERIALS, DEFAULT_TERRAIN_COLORS,
    DEFAULT_TILE_STUDS, TERRAIN_MATERIALS,
};
pub use mesh::{TerrainChunk, TerrainMesh, TerrainTriangles};
pub use water::Water;

/// A place's voxel terrain, to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Terrain {
    /// The surface. The renderer keeps what it made of each chunk and makes again only
    /// the chunks that changed since the revision it last saw, so a host keeps one
    /// mesh and changes it, rather than handing over a new one.
    pub mesh: Rc<TerrainMesh>,
    /// Each material's look, by its number: its slot less two. One with no look
    /// is drawn in its default's colour alone, or grass's past the defaults.
    pub materials: Vec<TerrainMaterial>,
    pub water: Water,
    /// The blades of grass on the grass material, or `None` where
    /// `Terrain.Decoration` is false.
    pub grass: Option<crate::Grass>,
}
