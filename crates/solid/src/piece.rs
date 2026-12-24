//! A part as it was when it was asked for, which an operation reads as a solid.

use std::rc::Rc;

use placewright_core::made::{mesh_of, middle_of, Made as Store};
use placewright_core::value::CFrame;
use placewright_core::{union, Reader};
use placewright_mesh::Solid;

use crate::form::{color_of, fills, is_negated, moved, Form};
use crate::Outcome;

/// One part an operation is of. It is what the part was when the operation began,
/// whatever becomes of the part while a mesh is fetched.
#[derive(Clone, Debug)]
pub struct Piece {
    name: Rc<str>,
    /// What it is where it has no mesh of its own.
    form: Form,
    mesh: Option<Rc<str>>,
    pub(crate) size: [f32; 3],
    middle: [f32; 3],
    pub(crate) frame: CFrame,
    /// `None` for a union each of whose faces has its own.
    color: Option<[u8; 3]>,
    pub(crate) is_negated: bool,
    pub(crate) is_mesh: bool,
    pub(crate) is_union: bool,
    /// Whether its mesh wears an image, which its colour then does not tint.
    has_image: bool,
}

impl Piece {
    /// Reads a part. Fails for what is no part, and for terrain.
    pub fn of(part: Reader<'_>) -> Result<Piece, String> {
        let name = part.text("Name").unwrap_or_default();
        if !part.is("BasePart") || part.is("Terrain") {
            return Err(format!("{name} is not a part solid modelling can work on"));
        }
        let (Some(size), Some(frame)) = (part.finite_vector("Size"), part.cframe("CFrame")) else {
            return Err(format!("{name} has no size or place"));
        };
        let is_mesh = part.is("MeshPart");
        let is_union = part.is(union::CLASS);
        let mesh = mesh_of(part);
        let form = match Form::of(part, size) {
            Err(why) if mesh.is_none() => return Err(why),
            form => form.unwrap_or_default(),
        };
        let named = |name: &str| part.content(name).is_some_and(|name| !name.is_empty());
        // The faces of a union have colours of their own but if it is told otherwise.
        let own = is_union && !part.flag("UsePartColor", false);
        Ok(Piece {
            name,
            form,
            mesh,
            size,
            middle: middle_of(part),
            frame,
            color: (!own).then(|| color_of(part)),
            is_negated: is_negated(part),
            is_mesh,
            is_union,
            has_image: is_mesh && named("TextureContent"),
        })
    }

    /// Whether it is a `MeshPart`, whose parts are `MeshPart`s too.
    pub fn is_mesh(&self) -> bool {
        self.is_mesh
    }

    /// The part's solid as the part sees it. A part whose mesh is not there is its box,
    /// as it is to physics.
    pub(crate) fn solid(&self, store: &Store) -> Outcome<Solid> {
        let Some(name) = &self.mesh else {
            let solid = self.form.solid();
            return Ok(Some(solid.colored(self.color.unwrap_or([255; 3]))));
        };
        let came = store.file(name).map(Ok).or_else(|| store.from_pack(name));
        let bytes = match came {
            None => return Ok(None),
            Some(came) => {
                came.map_err(|why| format!("the mesh of {} is not here: {why}", self.name))?
            }
        };
        let mesh = placewright_mesh::read(&bytes)
            .map_err(|why| format!("the mesh of {} cannot be read: {why}", self.name))?;
        let solid = if self.is_union {
            let solid = Solid::of_painted_mesh(&mesh);
            match self.color {
                Some(color) => solid.colored(color),
                None => solid,
            }
        } else {
            let color = self.color.filter(|_| !self.has_image);
            let solid = Solid::of_mesh(&mesh, color.unwrap_or([255; 3]));
            if !solid.is_closed() {
                let name = &self.name;
                return Err(format!("the mesh of {name} is not watertight"));
            }
            solid
        };
        Ok(Some(moved(&fills(&solid, self.size), self.middle)))
    }

    /// The part's solid as the part of `main` sees it.
    pub(crate) fn seen_from(&self, main: &CFrame, store: &Store) -> Outcome<Solid> {
        let Some(solid) = self.solid(store)? else {
            return Ok(None);
        };
        let rotation = main.inverse().times(&self.frame).rotation;
        let position = main.point_to_object(self.frame.position);
        Ok(Some(solid.placed([1.0; 3], rotation, position)))
    }
}
