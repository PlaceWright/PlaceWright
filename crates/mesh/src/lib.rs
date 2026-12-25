//! Reads mesh files, the format every custom mesh of a game is delivered in, into
//! plain vertices and triangles, and puts a skinned mesh in a pose. It also makes meshes
//! of our own: a [`Solid`] joined and cut of others, which is what a union is, and an
//! [`EditMesh`], which is changed one vertex and face at a time.
//!
//! The bytes are laid out as the public community write-up describes them,
//! <https://devforum.roblox.com/t/roblox-filemesh-format-specification/326114>, and as
//! the files themselves show; the compressed part of version 7 as the public
//! [Draco specification](https://google.github.io/draco/spec/) does. A file may be cut
//! short, damaged or made to do harm: every one that does not read gives an error, and
//! what is allocated is bounded by the bytes there are or by the most a mesh may have.
//!
//! How a face moves is read and written only for the meshes scripts make, after the rest
//! of the file and in a layout of our own.
//!
//! This crate is client-safe: no files, threads or clocks.

mod bytes;
mod csg;
mod draco;
mod edit;
mod face;
mod math;
mod pose;
mod read;
mod smooth;
mod wrap;
mod write;

use std::fmt;

pub use csg::{Join, Solid};
pub use edit::{EditMesh, Given, Id, Kind, NewBone, Spot};
pub use face::{FacePose, FACE_CONTROLS};
pub use pose::{Frame, Pose};
pub use read::read;
pub use wrap::{
    bone_in_limb, fit, is_plain, limb_bone, plain_cage, AutoSkin, Cage, FitMap, Garment, Keeps,
    Layer, Limb, Reshape, Stretch, Transfer,
};

/// The most triangles and vertices a mesh may have, far above what a mesh may be
/// uploaded with.
pub const MOST_TRIANGLES: usize = 4_000_000;
pub const MOST_VERTICES: usize = 4_000_000;

/// A mesh. Space is the file's own: right-handed with Y up, in studs,
/// about the middle of the box round the mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    /// Three vertices for each triangle, anticlockwise seen from outside. Every one is
    /// a vertex there is.
    pub triangles: Vec<[u32; 3]>,
    /// The triangles that stand for those at each lesser level of detail, the fullest
    /// first; none for a mesh that has one level.
    pub lesser: Vec<Vec<[u32; 3]>>,
    /// The skeleton, a parent always before its children; empty for a mesh that does
    /// not bend.
    pub bones: Vec<Bone>,
    /// What moves each vertex: up to four bones and each one's share, which add up to
    /// 1. As many as there are vertices, or none when there are no bones.
    pub weights: Vec<[(u16, f32); 4]>,
    /// How a face moves: the poses of its controls, and the corrective ones. Only a
    /// mesh a script made has any.
    pub face: Vec<FacePose>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    /// A unit vector.
    pub normal: [f32; 3],
    /// From the image's top left corner, across and down.
    pub uv: [f32; 2],
    /// Multiplies the colour: red, green, blue and alpha.
    pub color: [u8; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    /// An earlier bone, or `None` for one that hangs from the part.
    pub parent: Option<usize>,
    /// Where it is in the mesh's own space with the mesh as it was made.
    pub rest: Frame,
}

impl Mesh {
    /// The lowest and the highest corner of the box round the mesh.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for vertex in &self.vertices {
            for axis in 0..3 {
                low[axis] = low[axis].min(vertex.position[axis]);
                high[axis] = high[axis].max(vertex.position[axis]);
            }
        }
        if self.vertices.is_empty() {
            return ([0.0; 3], [0.0; 3]);
        }
        (low, high)
    }
}

/// Why a mesh file does not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeshError {
    /// It does not begin as a mesh file does.
    NotAMesh,
    /// It ends before all it says it holds.
    Short,
    /// It holds something that cannot be, as the words say.
    Damaged(&'static str),
    /// It is of a version, or uses a way of storing things, that this does not read.
    Unknown(String),
    TooLarge,
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MeshError::NotAMesh => f.write_str("it is not a mesh file"),
            MeshError::Short => f.write_str("the mesh file is cut short"),
            MeshError::Damaged(why) => write!(f, "the mesh file is damaged: {why}"),
            MeshError::Unknown(what) => write!(f, "the mesh file uses {what}, not read yet"),
            MeshError::TooLarge => f.write_str("the mesh has too many triangles or vertices"),
        }
    }
}

impl std::error::Error for MeshError {}
