//! What the crates share about unions: the parts made of others, joined, cut or crossed.
//!
//! A place keeps the parts a union is made of. What loads the place makes a mesh of
//! them, which goes with the game's other meshes, and names it in the union.

/// The class of every union.
pub const CLASS: &str = "PartOperation";

/// The hidden property that names a union's mesh. In a place as Studio saves it, it
/// names the asset that holds the union's parts, if it is not they the place holds.
pub const MESH: &str = "Content";
