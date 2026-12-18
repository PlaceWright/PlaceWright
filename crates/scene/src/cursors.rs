//! Mouse pointers, drawn in code.
//!
//! Each is our own drawing under our own content name, for a script to give to
//! `UserInputService.MouseIcon`.

use placewright_render::Image;

/// The pointer shown while mouse lock is on.
pub const MOUSE_LOCK: &str = "placewright://cursors/mouse-lock";

/// The usual pointer.
pub const ARROW: &str = "placewright://cursors/arrow";

/// Every pointer: its content name, its image, and the pixel that is the point.
pub fn all() -> Vec<(&'static str, Image, [u32; 2])> {
    let middle = MOUSE_LOCK_SIZE / 2;
    vec![
        (ARROW, arrow(), [2, 2]),
        (MOUSE_LOCK, mouse_lock(), [middle, middle]),
    ]
}

const MOUSE_LOCK_SIZE: u32 = 32;
const ARROW_SIZE: u32 = 24;
/// How wide the dark edge round a shape is, in pixels.
const EDGE: f32 = 1.0;
const INK: [f32; 3] = [20.0, 21.0, 24.0];

/// A white shape edged in dark, so it shows on any ground. `inside` says how far
/// inside the shape a point is, in pixels; outside it is below zero.
fn paint(size: u32, inside: impl Fn(f32, f32) -> f32) -> Image {
    // How much of a pixel a shape covers, from how far inside it the centre is.
    let cover = |inside: f32| (inside + 0.5).clamp(0.0, 1.0);
    Image::from_fn(size, size, |x, y| {
        let inside = inside(x as f32 + 0.5, y as f32 + 0.5);
        let white = cover(inside);
        let alpha = cover(inside + EDGE);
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
pub fn mouse_lock() -> Image {
    const RING: f32 = 9.0;
    const RING_HALF_WIDTH: f32 = 1.25;
    const DOT: f32 = 1.75;
    let middle = MOUSE_LOCK_SIZE as f32 / 2.0;
    paint(MOUSE_LOCK_SIZE, |x, y| {
        let from_middle = ((x - middle).powi(2) + (y - middle).powi(2)).sqrt();
        // The nearer of the ring and the dot.
        (RING_HALF_WIDTH - (from_middle - RING).abs()).max(DOT - from_middle)
    })
}

/// An arrow pointing up and to the left, its tip at the image's top left.
pub fn arrow() -> Image {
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
    paint(ARROW_SIZE, |x, y| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_lock_pointer_is_a_white_ring_and_dot_on_clear() {
        let image = mouse_lock();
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
        let image = arrow();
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
        for (name, image, hot) in all() {
            assert!(name.starts_with("placewright://cursors/"));
            assert!(hot[0] < image.width() && hot[1] < image.height());
        }
    }
}
