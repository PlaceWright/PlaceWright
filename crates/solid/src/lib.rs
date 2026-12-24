//! Solid modelling: the solid each part is, and new parts made by joining, cutting,
//! crossing, breaking, sweeping and taking apart those of others.
//!
//! What a place's unions are made of when it is loaded and what a script makes as the
//! game runs both come from here. The solids themselves are of
//! [`placewright_mesh::Solid`].

mod form;
mod fragment;
mod keep;
mod make;
mod piece;
mod swap;

pub use form::{color_of, fills, form_of, is_negated};
pub use fragment::{sites, Around, Fragments, Sites};
pub use keep::{constraints_to_preserve, Keep, Kept, Welds};
pub use make::{Made, Options, Work};
pub use piece::Piece;
pub use swap::{apply_mesh, mesh_part, mesh_size, read_mesh, substitute_geometry};

/// What an operation comes to: `None` while it waits for a mesh of the game's pack.
pub type Outcome<T> = Result<Option<T>, String>;

/// Why a solid cannot be made that has more faces than a mesh may.
pub const TOO_MANY: &str = "it has too many faces";
