//! The display's scale: how many of its pixels a pixel of the game's is.

use placewright_script::Runtime;

/// How many of the picture's pixels one of the game's is, across and down. The game
/// counts in pixels of its own, as on Roblox, where a display set to show things larger
/// shows an interface larger too: `ViewportSize`, the pointer, fingers and every GUI are
/// in them. The picture is in the display's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Display {
    scale: f32,
}

impl Default for Display {
    fn default() -> Self {
        Display { scale: 1.0 }
    }
}

impl Display {
    /// One of this scale, kept to what a display can have.
    pub fn new(scale: f64) -> Display {
        let scale = if scale.is_finite() { scale } else { 1.0 };
        Display {
            scale: scale.clamp(0.5, 8.0) as f32,
        }
    }

    pub fn scale(self) -> f32 {
        self.scale
    }

    /// A place in the picture, or a way across it, in the game's pixels.
    pub fn to_game(self, at: [f32; 2]) -> [f32; 2] {
        at.map(|n| n / self.scale)
    }

    /// A place of the game's in the picture's pixels.
    pub fn to_picture(self, at: [f32; 2]) -> [f32; 2] {
        at.map(|n| n * self.scale)
    }

    /// The size of a picture in the game's pixels: whole ones, that cover it.
    pub fn viewport(self, [width, height]: [u32; 2]) -> [f32; 2] {
        // What rounding alone adds is not a pixel more.
        [width, height].map(|n| (n as f32 / self.scale - 1e-3).ceil().max(1.0))
    }

    /// Tells a game the size of the picture it is drawn into, and this scale.
    pub fn tell(self, runtime: &Runtime, size: [u32; 2]) {
        runtime.set_display_scale(self.scale);
        runtime.set_viewport_size(self.viewport(size));
    }
}

#[cfg(test)]
mod tests {
    use super::Display;

    #[test]
    fn the_viewport_is_in_whole_pixels_that_cover_the_picture() {
        assert_eq!(Display::default().viewport([1280, 720]), [1280.0, 720.0]);
        let large = Display::new(1.75);
        assert_eq!(large.viewport([2560, 1600]), [1463.0, 915.0]);
        assert_eq!(large.viewport([2240, 1260]), [1280.0, 720.0]);
        assert_eq!(large.to_game([175.0, 350.0]), [100.0, 200.0]);
        assert_eq!(large.to_picture([100.0, 200.0]), [175.0, 350.0]);
        assert_eq!(Display::new(f64::NAN), Display::default());
    }
}
