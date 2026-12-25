//! The images on the default character, drawn in code: its face and the marks of its
//! clothes.
//!
//! Each is our own drawing under our own content name, which the default rig's
//! decals name. Every one is clear where it draws nothing, so the part's own colour
//! shows through.

use placewright_render::Image;

/// The face, on the front of the head.
pub const FACE: &str = "placewright://avatar/face";
/// The front of the shirt: a neckline and a band across the chest.
pub const SHIRT_FRONT: &str = "placewright://avatar/shirt-front";
/// The back of the shirt: a collar and the band.
pub const SHIRT_BACK: &str = "placewright://avatar/shirt-back";
/// A side of the shirt: the band alone.
pub const SHIRT_SIDE: &str = "placewright://avatar/shirt-side";
/// One side of a sleeve: the band, and a cuff at its end.
pub const SLEEVE: &str = "placewright://avatar/sleeve";
/// The belt with its buckle, on the front of the hips.
pub const BELT_FRONT: &str = "placewright://avatar/belt-front";
/// The belt, on the other sides of the hips.
pub const BELT: &str = "placewright://avatar/belt";
/// One side of a shoe: its sole.
pub const SHOE: &str = "placewright://avatar/shoe";

/// Every image of the default character, with its content name.
pub fn all() -> Vec<(&'static str, Image)> {
    vec![
        (FACE, face()),
        (SHIRT_FRONT, shirt_front()),
        (SHIRT_BACK, shirt_back()),
        (SHIRT_SIDE, shirt_side()),
        (SLEEVE, sleeve()),
        (BELT_FRONT, belt(true)),
        (BELT, belt(false)),
        (SHOE, shoe()),
    ]
}

/// Pixels along a side of every image.
const SIZE: u32 = 256;

/// The skin's colour, as the rig file has it: what shows in the shirt's neckline.
const SKIN: [u8; 3] = [234, 178, 136];
pub(super) const INK: [u8; 3] = [44, 36, 38];
pub(super) const WHITE: [u8; 3] = [255, 255, 255];
pub(super) const BROW: [u8; 3] = [78, 52, 38];
pub(super) const MOUTH: [u8; 3] = [96, 38, 44];
pub(super) const TONGUE: [u8; 3] = [226, 110, 112];
const BLUSH: [u8; 3] = [236, 128, 118];
/// The shirt's band, its darker trim, and the belt, buckle and sole.
const BAND: [u8; 3] = [240, 236, 220];
const TRIM: [u8; 3] = [22, 92, 102];
const LEATHER: [u8; 3] = [62, 44, 34];
const BRASS: [u8; 3] = [222, 178, 78];
const SOLE: [u8; 3] = [232, 228, 216];

/// Where the shirt's band lies on the chest, from the top of the face to its bottom
/// as 0 to 1, and where the same band lies on a sleeve, whose top is a little lower
/// than the chest's and which is shorter.
const CHEST_BAND: [f32; 2] = [0.40, 0.54];
const SLEEVE_BAND: [f32; 2] = [0.507, 0.699];

/// A picture being painted: straight colour and coverage for each pixel.
pub(super) struct Canvas {
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    pub(super) fn clear() -> Canvas {
        Canvas {
            pixels: vec![[0.0; 4]; (SIZE * SIZE) as usize],
        }
    }

    /// Paints a shape over what is there. `inside` says how far inside the shape a
    /// point is, where the picture is 1 across and 1 down and its top left is 0, 0;
    /// outside the shape it is below zero. `strength` is how solid the paint is.
    pub(super) fn paint(
        &mut self,
        color: [u8; 3],
        strength: f32,
        inside: impl Fn(f32, f32) -> f32,
    ) {
        let size = SIZE as f32;
        for (index, pixel) in self.pixels.iter_mut().enumerate() {
            let x = (index as u32 % SIZE) as f32 + 0.5;
            let y = (index as u32 / SIZE) as f32 + 0.5;
            // How much of the pixel the shape covers, from how far inside its centre is.
            let cover = (inside(x / size, y / size) * size + 0.5).clamp(0.0, 1.0) * strength;
            if cover <= 0.0 {
                continue;
            }
            let under = pixel[3] * (1.0 - cover);
            let alpha = cover + under;
            for channel in 0..3 {
                let paint = f32::from(color[channel]);
                pixel[channel] = (paint * cover + pixel[channel] * under) / alpha;
            }
            pixel[3] = alpha;
        }
    }

    pub(super) fn image(&self) -> Image {
        Image::from_fn(SIZE, SIZE, |x, y| {
            let [r, g, b, a] = self.pixels[(y * SIZE + x) as usize];
            [
                r.round() as u8,
                g.round() as u8,
                b.round() as u8,
                (a * 255.0).round() as u8,
            ]
        })
    }
}

/// How far inside a disc a point is.
pub(super) fn disc(x: f32, y: f32, middle: [f32; 2], radius: f32) -> f32 {
    radius - (x - middle[0]).hypot(y - middle[1])
}

/// How far inside an oval a point is, near enough for a soft edge.
pub(super) fn oval(x: f32, y: f32, middle: [f32; 2], radii: [f32; 2]) -> f32 {
    let (dx, dy) = ((x - middle[0]) / radii[0], (y - middle[1]) / radii[1]);
    (1.0 - dx.hypot(dy)) * radii[0].min(radii[1])
}

/// How far inside a line with round ends a point is.
pub(super) fn stroke(x: f32, y: f32, from: [f32; 2], to: [f32; 2], half_width: f32) -> f32 {
    let (ax, ay) = (to[0] - from[0], to[1] - from[1]);
    let along = ((x - from[0]) * ax + (y - from[1]) * ay) / (ax * ax + ay * ay);
    let along = along.clamp(0.0, 1.0);
    half_width - (x - from[0] - ax * along).hypot(y - from[1] - ay * along)
}

/// How far inside a band right across the picture a point is.
fn band(y: f32, [top, bottom]: [f32; 2]) -> f32 {
    (y - top).min(bottom - y)
}

/// How far inside a box with rounded corners a point is.
pub(super) fn rounded(x: f32, y: f32, middle: [f32; 2], half: [f32; 2], corner: f32) -> f32 {
    let dx = (x - middle[0]).abs() - (half[0] - corner);
    let dy = (y - middle[1]).abs() - (half[1] - corner);
    corner - dx.max(0.0).hypot(dy.max(0.0)) - dx.max(dy).min(0.0)
}

/// The face: two round eyes under short brows and an open smile.
pub fn face() -> Image {
    let mut canvas = Canvas::clear();
    for side in [-1.0, 1.0] {
        let at = |x: f32, y: f32| [0.5 + side * x, y];
        canvas.paint(BLUSH, 0.3, |x, y| disc(x, y, at(0.25, 0.66), 0.05));
        canvas.paint(BROW, 1.0, |x, y| {
            stroke(x, y, at(0.2, 0.395), at(0.105, 0.38), 0.013)
        });
        canvas.paint(INK, 1.0, |x, y| oval(x, y, at(0.15, 0.51), [0.043, 0.052]));
        canvas.paint(WHITE, 1.0, |x, y| {
            disc(x, y, [0.5 + side * 0.15 - 0.014, 0.49], 0.014)
        });
    }
    // The mouth: the lower half of a disc, with teeth along its top and a tongue.
    let mouth = |x: f32, y: f32| disc(x, y, [0.5, 0.665], 0.115).min(y - 0.665);
    canvas.paint(MOUTH, 1.0, mouth);
    canvas.paint(WHITE, 1.0, |x, y| mouth(x, y).min(0.692 - y));
    canvas.paint(TONGUE, 1.0, |x, y| {
        mouth(x, y).min(disc(x, y, [0.5, 0.8], 0.07))
    });
    canvas.image()
}

/// The band across a shirt's chest, with a thin line of trim under it.
fn chest_band(canvas: &mut Canvas) {
    canvas.paint(BAND, 1.0, |_, y| band(y, CHEST_BAND));
    let under = CHEST_BAND[1] + 0.03;
    canvas.paint(BAND, 1.0, |_, y| band(y, [under, under + 0.025]));
}

/// The front of the shirt.
pub fn shirt_front() -> Image {
    let mut canvas = Canvas::clear();
    chest_band(&mut canvas);
    // A round neckline: the trim, and the skin inside it.
    canvas.paint(TRIM, 1.0, |x, y| oval(x, y, [0.5, 0.0], [0.2, 0.17]));
    canvas.paint(SKIN, 1.0, |x, y| oval(x, y, [0.5, 0.0], [0.165, 0.135]));
    canvas.image()
}

/// The back of the shirt.
pub fn shirt_back() -> Image {
    let mut canvas = Canvas::clear();
    chest_band(&mut canvas);
    canvas.paint(TRIM, 1.0, |x, y| oval(x, y, [0.5, 0.0], [0.2, 0.075]));
    canvas.paint(SKIN, 1.0, |x, y| oval(x, y, [0.5, 0.0], [0.165, 0.04]));
    canvas.image()
}

/// A side of the shirt.
pub fn shirt_side() -> Image {
    let mut canvas = Canvas::clear();
    chest_band(&mut canvas);
    canvas.image()
}

/// One side of a sleeve. The band is level with the chest's when the arm hangs.
pub fn sleeve() -> Image {
    let mut canvas = Canvas::clear();
    canvas.paint(BAND, 1.0, |_, y| band(y, SLEEVE_BAND));
    canvas.paint(TRIM, 1.0, |_, y| band(y, [0.9, 1.1]));
    canvas.image()
}

/// The belt on one side of the hips, with or without the buckle.
pub fn belt(buckle: bool) -> Image {
    let mut canvas = Canvas::clear();
    canvas.paint(LEATHER, 1.0, |_, y| band(y, [-0.1, 0.55]));
    if buckle {
        // The face is five times as wide as it is tall, so the buckle is drawn narrow.
        let outer = |x: f32, y: f32| rounded(x, y, [0.5, 0.275], [0.052, 0.24], 0.02);
        canvas.paint(BRASS, 1.0, outer);
        canvas.paint(LEATHER, 1.0, |x, y| {
            rounded(x, y, [0.5, 0.275], [0.03, 0.13], 0.01)
        });
    }
    canvas.image()
}

/// One side of a shoe: a pale sole under it.
pub fn shoe() -> Image {
    let mut canvas = Canvas::clear();
    canvas.paint(SOLE, 1.0, |_, y| band(y, [0.66, 1.1]));
    canvas.image()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_image_is_square_and_named_as_ours() {
        let all = all();
        assert_eq!(all.len(), 8);
        for (name, image) in &all {
            assert!(name.starts_with("placewright://avatar/"), "{name}");
            assert_eq!((image.width(), image.height()), (SIZE, SIZE), "{name}");
        }
    }

    #[test]
    fn the_face_is_clear_but_for_its_features_and_the_same_shape_on_both_sides() {
        let face = face();
        // The corners, the middle of the brow line and the forehead hold nothing.
        for (x, y) in [(0, 0), (255, 255), (128, 100), (128, 40), (20, 128)] {
            assert_eq!(face.pixel(x, y)[3], 0, "{x} {y}");
        }
        // An eye is dark and solid; the mouth is solid.
        assert_eq!(face.pixel(90, 135), [44, 36, 38, 255]);
        assert_eq!(face.pixel(128, 185)[3], 255);
        for y in 0..SIZE {
            for x in 0..SIZE / 2 {
                let (left, right) = (face.pixel(x, y)[3], face.pixel(SIZE - 1 - x, y)[3]);
                assert_eq!(left, right, "{x} {y}");
            }
        }
    }

    #[test]
    fn the_band_runs_edge_to_edge_at_one_height_on_every_side_of_the_shirt() {
        let row = ((CHEST_BAND[0] + CHEST_BAND[1]) / 2.0 * SIZE as f32) as u32;
        for image in [shirt_front(), shirt_back(), shirt_side()] {
            for x in [0, 100, 255] {
                assert_eq!(image.pixel(x, row), [240, 236, 220, 255]);
            }
            assert_eq!(image.pixel(10, 240)[3], 0);
        }
        // The neckline shows skin at the top of the front.
        let [r, g, b] = SKIN;
        assert_eq!(shirt_front().pixel(128, 4), [r, g, b, 255]);
    }

    #[test]
    fn only_the_front_of_the_belt_has_a_buckle() {
        assert_eq!(belt(true).pixel(118, 70), [222, 178, 78, 255]);
        assert_eq!(belt(false).pixel(118, 70), [62, 44, 34, 255]);
        assert_eq!(belt(false).pixel(128, 200)[3], 0);
    }
}
