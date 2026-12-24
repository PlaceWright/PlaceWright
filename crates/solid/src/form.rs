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

/// The solid of a part of its shape and its size, about its middle and in no colour.
pub fn form_of(shape: PartShape, size: [f32; 3]) -> Solid {
    let solid = match shape {
        PartShape::Block => Solid::block(),
        PartShape::Ball => Solid::ball(),
        PartShape::Cylinder => Solid::cylinder(),
        PartShape::Wedge => Solid::wedge(),
        PartShape::CornerWedge => Solid::corner_wedge(),
    };
    fills(&solid, shape.extent(size))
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
