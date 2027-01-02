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

/// The name of a value that is a palette colour.
pub fn brick_name(value: &Value) -> Option<String> {
    let Value::Other(value) = value else {
        return None;
    };
    match other_variant(value)? {
        Variant::BrickColor(color) => Some(color.to_string()),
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

/// The palette of the colour picker: the number of the colour at each index, as the
/// public documentation of `BrickColor` lists them.
const PALETTE: [u16; 128] = [
    141, 301, 107, 26, 1012, 303, 1011, 304, 28, 1018, 302, 305, 306, 307, 308, 1021, 309, 310,
    1019, 135, 102, 23, 1010, 312, 313, 37, 1022, 1020, 1027, 311, 315, 1023, 1031, 316, 151, 317,
    318, 319, 1024, 314, 1013, 1006, 321, 322, 104, 1008, 119, 323, 324, 325, 320, 11, 1026, 1016,
    1032, 1015, 327, 1005, 1009, 29, 328, 1028, 208, 45, 329, 330, 331, 1004, 21, 332, 333, 24,
    334, 226, 1029, 335, 336, 342, 343, 338, 1007, 339, 133, 106, 340, 341, 1001, 1, 9, 1025, 337,
    344, 345, 1014, 105, 346, 347, 348, 349, 1030, 125, 101, 350, 192, 351, 352, 353, 354, 1002, 5,
    18, 217, 355, 356, 153, 357, 358, 359, 360, 38, 361, 362, 199, 194, 363, 364, 365, 1003,
];

/// The colour at an index of the 128-colour palette.
pub fn palette_brick_color(index: usize) -> Option<BrickColor> {
    BrickColor::from_number(*PALETTE.get(index)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_index_of_the_palette_is_a_colour() {
        for index in 0..PALETTE.len() {
            assert!(palette_brick_color(index).is_some(), "{index}");
        }
        assert_eq!(palette_brick_color(87), Some(BrickColor::White));
        assert_eq!(palette_brick_color(128), None);
    }
}
