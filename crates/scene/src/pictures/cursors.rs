//! Mouse pointers, drawn in code.
//!
//! Each is our own drawing under our own content name, for a script to give to
//! `UserInputService.MouseIcon`.

use placewright_render::Image;

/// The pointer shown while mouse lock is on.
pub const MOUSE_LOCK: &str = "placewright://cursors/mouse-lock";

/// The usual pointer.
pub const ARROW: &str = "placewright://cursors/arrow";

/// The pointer over something that can be clicked or dragged.
pub const HAND: &str = "placewright://cursors/hand";

/// Every pointer, drawn this many times its usual size: its content name, its image, and
/// the pixel that is the point.
pub fn all(scale: f32) -> Vec<(&'static str, Image, [u32; 2])> {
    let [arrow_at, middle, tip] =
        [ARROW_POINT, MIDDLE, HAND_POINT].map(|point| Grid::new(point, scale));
    vec![
        (ARROW, arrow(&arrow_at), [arrow_at.point; 2]),
        (MOUSE_LOCK, mouse_lock(&middle), [middle.point; 2]),
        (HAND, hand(&tip), [tip.point; 2]),
    ]
}

/// How large the images are at their usual size, in pixels, and how far across and down
/// their points are.
const MOUSE_LOCK_SIZE: u32 = 32;
const MIDDLE: f32 = MOUSE_LOCK_SIZE as f32 / 2.0;
const ARROW_SIZE: u32 = 24;
const ARROW_POINT: f32 = 2.0;
const HAND_SIZE: u32 = 30;
const HAND_POINT: f32 = 9.0;
/// How wide the dark edge round a shape is, in pixels.
const EDGE: f32 = 1.0;
const INK: [f32; 3] = [20.0, 21.0, 24.0];

/// Where an image's pixels are in a drawing made at the usual size.
struct Grid {
    scale: f32,
    /// The pixel the drawing's point falls on, exactly, whatever the scale.
    point: u32,
    /// How far the drawing is moved for that, in pixels.
    moved: f32,
}

impl Grid {
    fn new(point: f32, scale: f32) -> Grid {
        let whole = (point * scale).round();
        Grid {
            scale,
            point: whole as u32,
            moved: whole - point * scale,
        }
    }
}

/// A white shape edged in dark, so it shows on any ground. `inside` says how far
/// inside the shape a point is, in the drawing's pixels as `size` is; outside it is below zero.
fn paint(size: u32, grid: &Grid, inside: impl Fn(f32, f32) -> f32) -> Image {
    let scale = grid.scale;
    let size = (size as f32 * scale + grid.moved).ceil() as u32;
    // How much of a pixel a shape covers, from how far inside it the centre is.
    let cover = |inside: f32| (inside + 0.5).clamp(0.0, 1.0);
    Image::from_fn(size, size, |x, y| {
        let [x, y] = [x, y].map(|n| (n as f32 + 0.5 - grid.moved) / scale);
        let inside = inside(x, y) * scale;
        let white = cover(inside);
        let alpha = cover(inside + EDGE * scale);
        if alpha <= 0.0 {
            return [0, 0, 0, 0];
        }
        let mix = white / alpha;
        let channel = |ink: f32| (ink + (255.0 - ink) * mix).round() as u8;
        [
            channel(INK[0]),
            channel(INK[1]),
            channel(INK[2]),
            (alpha * 255.0).round() as u8,
        ]
    })
}

/// A ring with a dot at its centre.
fn mouse_lock(grid: &Grid) -> Image {
    const RING: f32 = 9.0;
    const RING_HALF_WIDTH: f32 = 1.25;
    const DOT: f32 = 1.75;
    paint(MOUSE_LOCK_SIZE, grid, |x, y| {
        let from_middle = ((x - MIDDLE).powi(2) + (y - MIDDLE).powi(2)).sqrt();
        // The nearer of the ring and the dot.
        (RING_HALF_WIDTH - (from_middle - RING).abs()).max(DOT - from_middle)
    })
}

/// An arrow pointing up and to the left, its tip at the image's top left.
fn arrow(grid: &Grid) -> Image {
    // The outline, clockwise from the tip: head, then the tail to the lower right.
    const OUTLINE: [[f32; 2]; 7] = [
        [2.0, 2.0],
        [2.0, 18.0],
        [6.0, 14.2],
        [9.2, 21.0],
        [11.8, 19.8],
        [8.7, 13.2],
        [14.0, 13.2],
    ];
    paint(ARROW_SIZE, grid, |x, y| {
        let mut nearest = f32::MAX;
        let mut within = false;
        for (index, a) in OUTLINE.iter().enumerate() {
            let b = OUTLINE[(index + 1) % OUTLINE.len()];
            let along = [b[0] - a[0], b[1] - a[1]];
            let to = [x - a[0], y - a[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            let part = ((to[0] * along[0] + to[1] * along[1]) / length).clamp(0.0, 1.0);
            let off = [to[0] - along[0] * part, to[1] - along[1] * part];
            nearest = nearest.min((off[0] * off[0] + off[1] * off[1]).sqrt());
            // A line to the right of the point crosses this side.
            if (a[1] > y) != (b[1] > y) && x < a[0] + along[0] * (y - a[1]) / along[1] {
                within = !within;
            }
        }
        if within {
            nearest
        } else {
            -nearest
        }
    })
}

/// A hand with its first finger up, the tip of it the point.
fn hand(grid: &Grid) -> Image {
    // Each finger from its tip to its root, with half its width; then the palm.
    const FINGERS: [([f32; 2], [f32; 2], f32); 5] = [
        ([9.0, 9.5], [9.0, 20.0], 1.9),
        ([12.9, 14.6], [12.9, 20.0], 1.9),
        ([16.7, 15.6], [16.7, 20.0], 1.9),
        ([20.3, 17.0], [20.3, 21.0], 1.8),
        ([4.6, 18.4], [9.0, 23.5], 1.9),
    ];
    paint(HAND_SIZE, grid, |x, y| {
        let palm = [(x - 14.6).abs() - 4.6, (y - 22.0).abs() - 2.6];
        let out = palm.map(|n| n.max(0.0));
        let off = (out[0] * out[0] + out[1] * out[1]).sqrt() + palm[0].max(palm[1]).min(0.0);
        FINGERS.iter().fold(3.0 - off, |inside, (tip, root, half)| {
            let along = [root[0] - tip[0], root[1] - tip[1]];
            let to = [x - tip[0], y - tip[1]];
            let square = along[0] * along[0] + along[1] * along[1];
            let part = ((to[0] * along[0] + to[1] * along[1]) / square).clamp(0.0, 1.0);
            let off = [to[0] - along[0] * part, to[1] - along[1] * part];
            inside.max(half - (off[0] * off[0] + off[1] * off[1]).sqrt())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_lock_pointer_is_a_white_ring_and_dot_on_clear() {
        let image = mouse_lock(&Grid::new(MIDDLE, 1.0));
        let middle = MOUSE_LOCK_SIZE / 2;
        assert_eq!(image.pixel(0, 0)[3], 0);
        assert_eq!(image.pixel(middle, middle), [255, 255, 255, 255]);
        // Clear between the dot and the ring, white on the ring.
        assert_eq!(image.pixel(middle + 5, middle)[3], 0);
        assert_eq!(image.pixel(middle + 9, middle), [255, 255, 255, 255]);
        // The same turned a quarter and mirrored.
        for (x, y) in [(3, 16), (9, 9), (20, 25)] {
            assert_eq!(image.pixel(x, y), image.pixel(y, x));
            assert_eq!(image.pixel(x, y), image.pixel(MOUSE_LOCK_SIZE - 1 - x, y));
        }
    }

    #[test]
    fn the_arrow_is_white_inside_and_clear_outside() {
        let image = arrow(&Grid::new(ARROW_POINT, 1.0));
        assert_eq!(image.pixel(4, 8), [255, 255, 255, 255]);
        assert_eq!(image.pixel(9, 17), [255, 255, 255, 255]);
        assert_eq!(image.pixel(16, 4)[3], 0);
        assert_eq!(image.pixel(3, 22)[3], 0);
        // Dark at the edge, by the tip.
        let tip = image.pixel(1, 4);
        assert!(tip[3] > 200 && tip[0] < 60, "{tip:?}");
    }

    #[test]
    fn every_pointer_has_its_point_inside_it() {
        for (name, image, hot) in [0.5, 1.0, 1.25, 1.75, 8.0].into_iter().flat_map(all) {
            assert!(name.starts_with("placewright://cursors/"));
            assert!(hot[0] < image.width() && hot[1] < image.height());
        }
    }

    #[test]
    fn a_pointer_is_drawn_larger_and_not_stretched() {
        for scale in [1.25_f32, 1.75, 2.0, 3.0] {
            let usual = all(1.0);
            for ((_, small, _), (name, large, hot)) in usual.iter().zip(all(scale)) {
                let solid = |image: &Image| {
                    let pixels = image.rgba().chunks_exact(4);
                    pixels.map(|pixel| f32::from(pixel[3]) / 255.0).sum::<f32>()
                };
                let grown = solid(&large) / solid(small) / (scale * scale);
                assert!((grown - 1.0).abs() < 0.05, "{name} at {scale}: {grown}");
                // As sharp: few of its pixels are neither clear nor solid.
                let partly = large.rgba().chunks_exact(4);
                let partly = partly.filter(|pixel| !matches!(pixel[3], 0 | 255)).count() as f32;
                let was = small.rgba().chunks_exact(4);
                let was = was.filter(|pixel| !matches!(pixel[3], 0 | 255)).count() as f32;
                assert!(
                    partly < was * scale * 1.4,
                    "{name} at {scale}: {partly} of {was}"
                );
                assert!(large.pixel(hot[0], hot[1])[3] > 200, "{name} at {scale}");
            }
        }
    }
}
