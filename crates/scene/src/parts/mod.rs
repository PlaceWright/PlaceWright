//! What is read of a part beside its block: clothes, custom meshes, fitted garments,
//! highlights and constraints.

pub(crate) mod clothing;
pub(crate) mod constraints;
pub(crate) mod fitting;
pub(crate) mod highlights;
pub(crate) mod look;
pub(crate) mod made;
pub(crate) mod models;
pub(crate) mod recipe;
mod wearer;
pub(crate) mod worn;
#[cfg(test)]
mod worn_tests;
