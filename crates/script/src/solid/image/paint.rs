//! How the pixels a script draws are put over those of an image: each item of
//! `ImageCombineType` and of `ImageAlphaType`, as the public reference has them.

/// Red, green, blue and alpha, each from 0 to 1.
pub(super) type Rgba = [f32; 4];

pub(super) fn read(pixel: &[u8]) -> Rgba {
    [0, 1, 2, 3].map(|n| pixel.get(n).map_or(0.0, |byte| f32::from(*byte) / 255.0))
}

fn byte(share: f32) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The items of `ImageCombineType`, by their numbers.
pub(super) const BLEND_SOURCE_OVER: u32 = 1;
pub(super) const OVERWRITE: u32 = 2;
const ADD: u32 = 3;
const MULTIPLY: u32 = 4;
pub(super) const ALPHA_BLEND: u32 = 5;
const NORMAL_MAP_BLEND: u32 = 6;
const SUBTRACT: u32 = 7;

/// The items of `ImageAlphaType`, by their numbers.
pub(super) const DEFAULT: u32 = 1;
const LOCK_CANVAS_ALPHA: u32 = 2;
const LOCK_CANVAS_COLOR: u32 = 3;

/// How what is drawn is put over what is there.
#[derive(Clone, Copy, Debug)]
pub(super) struct Paint {
    pub combine: u32,
    pub alpha: u32,
}

impl Paint {
    /// Puts one pixel over another. `cover` is how much of it what is drawn covers.
    pub(super) fn put(self, pixel: &mut [u8], drawn: Rgba, cover: f32) {
        if cover <= 0.0 {
            return;
        }
        let there = read(pixel);
        let mut made = self.combined(there, drawn);
        if cover < 1.0 {
            made = mixed(there, made, cover);
        }
        let kept = match self.alpha {
            LOCK_CANVAS_ALPHA => 3..4,
            LOCK_CANVAS_COLOR => 0..3,
            _ => 0..0,
        };
        for (channel, to) in pixel.iter_mut().enumerate().take(4) {
            if !kept.contains(&channel) {
                *to = byte(made[channel]);
            }
        }
    }

    /// Whether what is drawn simply replaces what was there.
    pub(super) fn replaces(self) -> bool {
        self.combine == OVERWRITE && self.alpha == DEFAULT
    }

    fn combined(self, there: Rgba, drawn: Rgba) -> Rgba {
        let (under, over) = (there[3], drawn[3]);
        // As the alpha of the two one over the other.
        let both = over + under * (1.0 - over);
        let each = |alpha: f32, of: &dyn Fn(f32, f32) -> f32| {
            let [red, green, blue] = [0, 1, 2].map(|n| of(there[n], drawn[n]));
            [red, green, blue, alpha]
        };
        match self.combine {
            BLEND_SOURCE_OVER => each(both, &|a, b| {
                if both > 0.0 {
                    (b * over + a * under * (1.0 - over)) / both
                } else {
                    b
                }
            }),
            OVERWRITE => drawn,
            ADD => each(under + over, &|a, b| a + b * over),
            MULTIPLY => each(under * over, &|a, b| a * b),
            ALPHA_BLEND => each(both, &|a, b| a + (b - a) * over),
            NORMAL_MAP_BLEND => {
                let blended = each(both, &|a, b| a + (b - a) * over);
                let way = [0, 1, 2].map(|n| blended[n] * 2.0 - 1.0);
                let long = way.iter().map(|n| n * n).sum::<f32>().sqrt();
                if long < 1e-6 {
                    return blended;
                }
                let [x, y, z] = way.map(|n| n / long / 2.0 + 0.5);
                [x, y, z, both]
            }
            SUBTRACT => each(under - over, &|a, b| a - b * over),
            // The rest go by how solid what is drawn is.
            blend => each(mode(blend, under, over), &|a, b| {
                a + (mode(blend, a, b) - a) * over
            }),
        }
    }
}

/// One channel of what is there and of what is drawn, by one of the later items.
fn mode(item: u32, there: f32, drawn: f32) -> f32 {
    let screen = |a: f32, b: f32| 1.0 - (1.0 - a) * (1.0 - b);
    let hard = |a: f32, b: f32| {
        if b <= 0.5 {
            a * 2.0 * b
        } else {
            screen(a, 2.0 * b - 1.0)
        }
    };
    match item {
        8 => there.min(drawn),
        9 => there.max(drawn),
        10 => screen(there, drawn),
        11 => hard(drawn, there),
        12 => {
            // As the W3C's compositing recommendation has it.
            if drawn <= 0.5 {
                there - (1.0 - 2.0 * drawn) * there * (1.0 - there)
            } else {
                let lit = if there <= 0.25 {
                    ((16.0 * there - 12.0) * there + 4.0) * there
                } else {
                    there.sqrt()
                };
                there + (2.0 * drawn - 1.0) * (lit - there)
            }
        }
        13 => hard(there, drawn),
        14 => (there - drawn).abs(),
        _ => drawn,
    }
}

/// Part of the way from one to the other, a clear one lending none of its colour.
fn mixed(from: Rgba, to: Rgba, share: f32) -> Rgba {
    let to = to.map(|n| n.clamp(0.0, 1.0));
    let weights = [from[3] * (1.0 - share), to[3] * share];
    let alpha = weights[0] + weights[1];
    if alpha <= 0.0 {
        return [to[0], to[1], to[2], 0.0];
    }
    let [red, green, blue] = [0, 1, 2].map(|n| (from[n] * weights[0] + to[n] * weights[1]) / alpha);
    [red, green, blue, alpha]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(combine: u32, alpha: u32, there: [u8; 4], drawn: Rgba, cover: f32) -> [u8; 4] {
        let mut pixel = there;
        Paint { combine, alpha }.put(&mut pixel, drawn, cover);
        pixel
    }

    #[test]
    fn each_way_of_combining_does_as_documented() {
        // A half of 102 is 51; 0.4 and 0.8 are 102 and 204.
        let (there, half) = ([102, 102, 102, 255], [0.8, 0.8, 0.8, 0.5]);
        let red = |combine| put(combine, DEFAULT, there, half, 1.0);
        assert_eq!(red(BLEND_SOURCE_OVER), [153, 153, 153, 255]);
        assert_eq!(red(OVERWRITE), [204, 204, 204, 128]);
        assert_eq!(red(ADD), [204, 204, 204, 255]);
        assert_eq!(red(MULTIPLY), [82, 82, 82, 128]);
        assert_eq!(red(ALPHA_BLEND), [153, 153, 153, 255]);
        assert_eq!(red(SUBTRACT), [0, 0, 0, 128]);
        assert_eq!(red(8)[0], 102, "Darken keeps the darker");
        assert_eq!(red(9)[0], 153, "Lighten is half way to the lighter");
        assert_eq!(red(10)[0], 163, "Screen");
        assert_eq!(
            red(11)[0],
            133,
            "Overlay darkens or lightens by what is there"
        );
        assert_eq!(red(13)[0], 148, "HardLight by what is drawn");
        assert_eq!(red(14)[0], 102, "Difference");
        // A drawn grey of a half leaves the colour as it is.
        assert_eq!(put(12, DEFAULT, there, [0.5, 0.5, 0.5, 1.0], 1.0)[0], 102);
    }

    #[test]
    fn a_clear_canvas_lends_its_colour_to_one_blend_and_not_the_other() {
        let (there, drawn) = ([0, 0, 0, 0], [1.0, 1.0, 1.0, 0.5]);
        assert_eq!(
            put(BLEND_SOURCE_OVER, DEFAULT, there, drawn, 1.0),
            [255, 255, 255, 128]
        );
        assert_eq!(
            put(ALPHA_BLEND, DEFAULT, there, drawn, 1.0),
            [128, 128, 128, 128]
        );
    }

    #[test]
    fn a_blend_of_normals_is_a_normal() {
        let blended = put(
            NORMAL_MAP_BLEND,
            DEFAULT,
            [255, 128, 128, 255],
            [0.5, 0.5, 1.0, 0.5],
            1.0,
        );
        let long: f32 = read(&blended)[..3]
            .iter()
            .map(|n| (n * 2.0 - 1.0).powi(2))
            .sum();
        assert!((long - 1.0).abs() < 0.03, "{blended:?}");
    }

    #[test]
    fn what_is_locked_stays() {
        let (there, drawn) = ([10, 20, 30, 40], [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(
            put(OVERWRITE, LOCK_CANVAS_ALPHA, there, drawn, 1.0),
            [255, 255, 255, 40]
        );
        assert_eq!(
            put(OVERWRITE, LOCK_CANVAS_COLOR, there, drawn, 1.0),
            [10, 20, 30, 255]
        );
    }

    #[test]
    fn a_soft_edge_over_nothing_keeps_the_colour_drawn() {
        let edge = put(OVERWRITE, DEFAULT, [0; 4], [1.0, 0.0, 0.0, 1.0], 0.25);
        assert_eq!(edge, [255, 0, 0, 64]);
    }
}
