//! Pixels crossing the renderer interface, in or out.

/// A picture: rows from the top, four bytes a pixel (red, green, blue, alpha), colour
/// in sRGB, alpha straight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Image {
    /// Wraps pixels. `None` if either side is zero or the byte count does not fit.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let bytes = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        (width > 0 && height > 0 && rgba.len() == bytes).then_some(Image {
            width,
            height,
            rgba,
        })
    }

    /// Builds a picture by asking for each pixel, given its column and row.
    pub fn from_fn(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&pixel(x, y));
            }
        }
        Image {
            width,
            height,
            rgba,
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub(crate) fn rgba_mut(&mut self) -> &mut [u8] {
        &mut self.rgba
    }

    pub(crate) fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// The pixel at a column and row.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[at],
            self.rgba[at + 1],
            self.rgba[at + 2],
            self.rgba[at + 3],
        ]
    }

    /// The picture drawn at another size, each pixel the mean of the four source pixels
    /// round its centre, weighed by nearness. It tiles: a pixel by an edge reads the
    /// far edge too.
    pub(crate) fn resized(&self, width: u32, height: u32) -> Image {
        let read = |x: i64, y: i64| {
            let x = x.rem_euclid(i64::from(self.width)) as u32;
            let y = y.rem_euclid(i64::from(self.height)) as u32;
            self.pixel(x, y).map(f32::from)
        };
        Image::from_fn(width, height, |x, y| {
            let u = (x as f32 + 0.5) * self.width as f32 / width as f32 - 0.5;
            let v = (y as f32 + 0.5) * self.height as f32 / height as f32 - 0.5;
            let (x0, y0) = (u.floor(), v.floor());
            let (fx, fy) = (u - x0, v - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let a = read(x0, y0);
            let b = read(x0 + 1, y0);
            let c = read(x0, y0 + 1);
            let d = read(x0 + 1, y0 + 1);
            std::array::from_fn(|i| {
                let top = a[i] + (b[i] - a[i]) * fx;
                let bottom = c[i] + (d[i] - c[i]) * fx;
                (top + (bottom - top) * fy).round().clamp(0.0, 255.0) as u8
            })
        })
    }

    /// The picture with each wholly clear pixel given the mean colour of those beside
    /// it that are not, so reading between the two does not darken or tint an edge.
    /// `None` where it has no such pixel to change.
    pub(crate) fn bled(&self) -> Option<Image> {
        if !self.rgba.chunks_exact(4).any(|pixel| pixel[3] == 0) {
            return None;
        }
        let view = self.view();
        Some(Image::from_fn(self.width, self.height, |x, y| {
            view.bled(x, y)
        }))
    }

    /// The picture and each smaller copy of it, down to a single pixel.
    pub(crate) fn levels(&self) -> Vec<Image> {
        let mut levels = vec![self.clone()];
        while let Some(next) = levels.last().and_then(Image::halved) {
            levels.push(next);
        }
        levels
    }

    /// The picture at half the size each way, each pixel the mean of the four it
    /// covers. Colour is weighted by alpha, so a clear pixel lends none of its colour.
    /// `None` once the picture is a single pixel.
    pub(crate) fn halved(&self) -> Option<Image> {
        if self.width == 1 && self.height == 1 {
            return None;
        }
        let width = (self.width / 2).max(1);
        let height = (self.height / 2).max(1);
        let view = self.view();
        Some(Image::from_fn(width, height, |x, y| {
            view.of_four(x, y, true)
        }))
    }

    pub(crate) fn view(&self) -> Pixels<'_> {
        Pixels {
            size: [self.width, self.height],
            rgba: &self.rgba,
        }
    }
}

/// Pixels to read, wherever they are kept: rows from the top, four bytes each.
#[derive(Clone, Copy)]
pub(crate) struct Pixels<'a> {
    pub(crate) size: [u32; 2],
    pub(crate) rgba: &'a [u8],
}

impl Pixels<'_> {
    pub(crate) fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let at = (y as usize * self.size[0] as usize + x as usize) * 4;
        match self.rgba.get(at..at + 4) {
            Some(&[red, green, blue, alpha]) => [red, green, blue, alpha],
            _ => [0; 4],
        }
    }

    /// The pixel of the copy half this size each way: the mean of the four it covers.
    /// `by_alpha` weighs colour so, and a clear pixel then lends none.
    pub(crate) fn of_four(&self, x: u32, y: u32, by_alpha: bool) -> [u8; 4] {
        let columns = [x * 2, (x * 2 + 1).min(self.size[0] - 1)];
        let rows = [y * 2, (y * 2 + 1).min(self.size[1] - 1)];
        let (mut plain, mut weighed) = ([0u32; 4], [0u32; 3]);
        for row in rows {
            for column in columns {
                let source = self.at(column, row).map(u32::from);
                for channel in 0..4 {
                    plain[channel] += source[channel];
                }
                for channel in 0..3 {
                    weighed[channel] += source[channel] * source[3];
                }
            }
        }
        let alpha = plain[3];
        if by_alpha && alpha == 0 {
            return plain.map(|sum| (sum / 4) as u8);
        }
        if by_alpha {
            let [red, green, blue] = weighed.map(|sum| ((sum + alpha / 2) / alpha) as u8);
            return [red, green, blue, ((alpha + 2) / 4) as u8];
        }
        plain.map(|sum| ((sum + 2) / 4) as u8)
    }

    /// The pixel, or for a wholly clear one the mean colour of those beside it that are
    /// not, as clear.
    pub(crate) fn bled(&self, x: u32, y: u32) -> [u8; 4] {
        let own = self.at(x, y);
        if own[3] != 0 {
            return own;
        }
        let (mut sum, mut weight) = ([0u32; 3], 0u32);
        for near_y in y.saturating_sub(1)..=(y + 1).min(self.size[1] - 1) {
            for near_x in x.saturating_sub(1)..=(x + 1).min(self.size[0] - 1) {
                let near = self.at(near_x, near_y);
                let alpha = u32::from(near[3]);
                for (sum, colour) in sum.iter_mut().zip(near) {
                    *sum += u32::from(colour) * alpha;
                }
                weight += alpha;
            }
        }
        if weight == 0 {
            return own;
        }
        let [red, green, blue] = sum.map(|sum| ((sum + weight / 2) / weight) as u8);
        [red, green, blue, 0]
    }
}

#[cfg(test)]
mod tests {
    use super::Image;

    #[test]
    fn the_byte_count_must_fit() {
        assert!(Image::new(2, 2, vec![0; 16]).is_some());
        assert!(Image::new(2, 2, vec![0; 15]).is_none());
        assert!(Image::new(0, 2, vec![]).is_none());
    }

    #[test]
    fn halving_takes_the_mean_and_ends_at_one_pixel() {
        let image = Image::from_fn(2, 2, |x, _| if x == 0 { [200; 4] } else { [100; 4] });
        let half = image.halved().unwrap();
        assert_eq!((half.width(), half.height()), (1, 1));
        // Weighted by alpha: (200 * 200 + 100 * 100) / 300.
        assert_eq!(half.pixel(0, 0), [167, 167, 167, 150]);
        assert!(half.halved().is_none());
    }

    #[test]
    fn a_clear_pixel_takes_the_colour_beside_it() {
        let image = Image::from_fn(3, 1, |x, _| match x {
            0 => [200, 100, 0, 255],
            _ => [0; 4],
        });
        let bled = image.bled().unwrap();
        assert_eq!(bled.pixel(0, 0), [200, 100, 0, 255]);
        assert_eq!(bled.pixel(1, 0), [200, 100, 0, 0]);
        assert_eq!(bled.pixel(2, 0), [0; 4], "nothing beside it has a colour");
        assert!(Image::from_fn(2, 2, |_, _| [9; 4]).bled().is_none());
    }

    #[test]
    fn a_clear_pixel_lends_no_colour() {
        let image = Image::from_fn(2, 1, |x, _| {
            if x == 0 {
                [255, 255, 255, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        assert_eq!(image.halved().unwrap().pixel(0, 0), [255, 255, 255, 128]);
    }
}
