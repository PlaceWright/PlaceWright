//! The colours of the older `BrickColor` palette, and which of them a colour is nearest.

use placewright_core::Value;
use rbx_types::{BrickColor, Variant};

use crate::convert::other_variant;

/// A palette colour, each channel 0 to 1.
pub fn brick_color_rgb(color: BrickColor) -> [f32; 3] {
    let rgb = color.to_color3uint8();
    [rgb.r, rgb.g, rgb.b].map(|n| f32::from(n) / 255.0)
}

/// The red, green and blue of a value that is a palette colour.
pub fn brick_rgb(value: &Value) -> Option<[f32; 3]> {
    let Value::Other(value) = value else {
        return None;
    };
    match other_variant(value)? {
        Variant::BrickColor(color) => Some(brick_color_rgb(*color)),
        _ => None,
    }
}

/// The palette colour nearest a colour: the one with the smallest sum of the distances
/// of the three channels, as the public documentation of `BrickColor.new` states. The
/// lowest number wins between two as near.
pub fn nearest_brick_color(color: [f32; 3]) -> BrickColor {
    // The palette's numbers end at 1032.
    let all = (1..=1032).filter_map(BrickColor::from_number);
    let distance = |candidate: &BrickColor| {
        let rgb = brick_color_rgb(*candidate);
        rgb.iter().zip(color).map(|(a, b)| (a - b).abs()).sum()
    };
    all.map(|candidate| (candidate, distance(&candidate)))
        .min_by(|(_, a): &(_, f32), (_, b)| a.total_cmp(b))
        .map_or(BrickColor::MediumStoneGrey, |(color, _)| color)
}
