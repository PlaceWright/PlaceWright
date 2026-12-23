//! What the renderer and physics share about a part's shape. Both read the same
//! properties, so neither names the other.
//!
//! A `Part` takes its shape from its `Shape`, an item of the `PartType` enum; a
//! `WedgePart` is always a wedge and a `CornerWedgePart` always a corner wedge. Every
//! other part, a `TrussPart` among them, is a block here.
//!
//! The solids, along the part's own axes, as Studio's ray casts and masses show them:
//!
//! - **Ball**: a sphere as wide as the part's shortest side, about its centre.
//! - **Cylinder**: round about the part's X axis and as long as `Size.X`; as wide as
//!   the shorter of `Size.Y` and `Size.Z`.
//! - **Wedge**: the box cut from the bottom of its front (-Z) edge to the top of its
//!   back: the bottom and the back (+Z) faces are whole, the two sides are triangles,
//!   and the slope faces up and to the front. Half the box.
//! - **CornerWedge**: a pyramid on the whole bottom face whose peak stands over the
//!   corner at +X and -Z: its right (+X) and front (-Z) faces are triangles, and it
//!   slopes down to the left and to the back. A third of the box.

use crate::tree::datamodel::{DataModel, InstanceId};
use crate::value::Value;

/// The solid a part is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartShape {
    #[default]
    Block,
    Ball,
    Cylinder,
    Wedge,
    CornerWedge,
}

impl PartShape {
    /// The shape of a part: from its class, then from its `Shape`.
    pub fn of(model: &DataModel, id: InstanceId) -> PartShape {
        let is = |class: &str| model.is_a(id, class).unwrap_or(false);
        if is("WedgePart") {
            return PartShape::Wedge;
        }
        if is("CornerWedgePart") {
            return PartShape::CornerWedge;
        }
        if !is("Part") {
            return PartShape::Block;
        }
        let Ok(Value::Enum(item)) = model.get(id, "Shape") else {
            return PartShape::Block;
        };
        match model
            .class_db()
            .enum_item("PartType", item.value)
            .map(|item| &*item.name)
        {
            Some("Ball") => PartShape::Ball,
            Some("Cylinder") => PartShape::Cylinder,
            Some("Wedge") => PartShape::Wedge,
            Some("CornerWedge") => PartShape::CornerWedge,
            _ => PartShape::Block,
        }
    }

    /// The box the solid fills, for a part of the given `Size`: the size itself but
    /// for a ball, a cube as wide as the shortest side, and a cylinder, as wide and
    /// deep as the shorter of its Y and Z.
    pub fn extent(self, size: [f32; 3]) -> [f32; 3] {
        match self {
            PartShape::Ball => {
                let side = size[0].min(size[1]).min(size[2]);
                [side; 3]
            }
            PartShape::Cylinder => {
                let across = size[1].min(size[2]);
                [size[0], across, across]
            }
            PartShape::Block | PartShape::Wedge | PartShape::CornerWedge => size,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_and_a_cylinder_take_their_shortest_sides() {
        let size = [6.0, 2.0, 4.0];
        assert_eq!(PartShape::Ball.extent(size), [2.0; 3]);
        assert_eq!(PartShape::Cylinder.extent(size), [6.0, 2.0, 2.0]);
        assert_eq!(PartShape::Wedge.extent(size), size);
        assert_eq!(PartShape::Block.extent(size), size);
    }
}
