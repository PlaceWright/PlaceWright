//! The solid of a part that is no mesh, and what all solid modelling asks of a part.

use placewright_core::part::PartShape;
use placewright_core::tags::Tags;
use placewright_core::Reader;
use placewright_mesh::Solid;

/// The tags of a negative part: what a script gives it, as the [public
/// guide](https://create.roblox.com/docs/parts/solid-modeling#negate) says, and what
/// the public study of saved files found in them.
const NEGATED: [&str; 2] = ["rbxNegate", "rbxNegated"];

const LEVEL: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Turned so that what was along X is along Y.
const UPRIGHT: [[f32; 3]; 3] = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];

/// Whether a part is cut out of the others it is joined with: one made a negative, by
/// its class or by its tag.
pub fn is_negated(of: Reader<'_>) -> bool {
    let tags = || of.value("Tags");
    of.is("NegateOperation")
        || tags().is_some_and(|tags| {
            Tags::of(&tags).is_some_and(|tags| NEGATED.iter().any(|tag| tags.has(tag)))
        })
}

/// The colour of a part, as its faces have it.
pub fn color_of(of: Reader<'_>) -> [u8; 3] {
    let color = of.color("Color", [1.0; 3]);
    color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The form of a part that is no mesh of its own: its shape, or what a `SpecialMesh` or
/// its like in the part has it look as, which is what Studio joins and cuts.
#[derive(Clone, Copy, Debug, Default)]
pub struct Form {
    shape: PartShape,
    /// The box it fills, before it is stood up.
    size: [f32; 3],
    /// Whether its X is along the part's Y, as a `CylinderMesh`'s is.
    upright: bool,
    middle: [f32; 3],
}

impl Form {
    /// Reads a part of a size. Fails for a part with a mesh that solid modelling does not
    /// take, in Studio either.
    pub fn of(part: Reader<'_>, size: [f32; 3]) -> Result<Form, String> {
        let children = part.model.children(part.id).unwrap_or_default();
        let mut children = children.into_iter().rev();
        // Of several it is the last that counts.
        let mesh = children.find(|child| part.model.read(*child).is("DataModelMesh"));
        let Some(mesh) = mesh.map(|mesh| part.model.read(mesh)) else {
            let shape = PartShape::of(part.model, part.id);
            return Ok(Form {
                shape,
                size: shape.extent(size),
                upright: false,
                middle: [0.0; 3],
            });
        };
        let upright = mesh.is("CylinderMesh");
        let kind = mesh
            .item_name("MeshType")
            .filter(|_| mesh.is("SpecialMesh"));
        let shape = match kind.as_deref() {
            _ if upright => PartShape::Cylinder,
            _ if mesh.is("BlockMesh") => PartShape::Block,
            Some("Brick" | "Torso") => PartShape::Block,
            Some("Sphere") => PartShape::Ball,
            Some("Cylinder") => PartShape::Cylinder,
            Some("Wedge") => PartShape::Wedge,
            _ => {
                let name = part.text("Name").unwrap_or_default();
                let kind = kind.as_deref().unwrap_or("FileMesh");
                return Err(format!(
                    "{name} has a mesh of the type {kind}, which solid modelling does not take"
                ));
            }
        };
        let scale = mesh.finite_vector("Scale").unwrap_or([1.0; 3]);
        let [x, y, z] = [0, 1, 2].map(|axis| (size[axis] * scale[axis]).abs());
        let size = if upright { [y, x, z] } else { [x, y, z] };
        Ok(Form {
            shape,
            // A ball is drawn out to the whole of its box, unlike a part that is one.
            size: match shape {
                PartShape::Ball => size,
                _ => shape.extent(size),
            },
            upright,
            middle: mesh.finite_vector("Offset").unwrap_or_default(),
        })
    }

    /// The solid as the part sees it, in no colour.
    pub fn solid(&self) -> Solid {
        let solid = fills(&unit(self.shape), self.size);
        let turned = if self.upright { UPRIGHT } else { LEVEL };
        if !self.upright && self.middle == [0.0; 3] {
            return solid;
        }
        solid.placed([1.0; 3], turned, self.middle)
    }
}

fn unit(shape: PartShape) -> Solid {
    match shape {
        PartShape::Block => Solid::block(),
        PartShape::Ball => Solid::ball(),
        PartShape::Cylinder => Solid::cylinder(),
        PartShape::Wedge => Solid::wedge(),
        PartShape::CornerWedge => Solid::corner_wedge(),
    }
}

/// A solid stretched to a size and put about the middle.
pub fn fills(solid: &Solid, size: [f32; 3]) -> Solid {
    let (low, high) = solid.bounds();
    let stretch = [0, 1, 2].map(|axis| {
        let own = high[axis] - low[axis];
        if own > 0.0 {
            (f64::from(size[axis]) / own) as f32
        } else {
            1.0
        }
    });
    let middle = [0, 1, 2].map(|axis| (-(low[axis] + high[axis]) / 2.0) as f32 * stretch[axis]);
    solid.placed(stretch, LEVEL, middle)
}

/// A solid moved and not turned.
pub(crate) fn moved(solid: &Solid, by: [f32; 3]) -> Solid {
    if by == [0.0; 3] {
        return solid.clone();
    }
    solid.placed([1.0; 3], LEVEL, by)
}
