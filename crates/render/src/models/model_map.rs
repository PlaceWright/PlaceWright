//! An image of a custom mesh's surface made ready for the device: held in as few bytes
//! as what it says needs, with each smaller copy of itself.

use crate::Image;

/// What an image of a mesh's surface says, which decides how it is held and made
/// smaller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MapKind {
    /// A colour whose alpha is how much of it shows over something else.
    Over,
    /// A colour whose alpha cuts out what is there to see.
    Cut,
    /// A colour whose alpha says something else, or nothing.
    Color,
    /// The way the surface is tipped: right in red, up in green.
    Normal,
    /// One number: how rough or how far metal, in red.
    Grey,
}

impl MapKind {
    pub(crate) fn format(self) -> wgpu::TextureFormat {
        match self {
            MapKind::Over | MapKind::Cut | MapKind::Color => wgpu::TextureFormat::Rgba8UnormSrgb,
            MapKind::Normal => wgpu::TextureFormat::Rg8Unorm,
            MapKind::Grey => wgpu::TextureFormat::R8Unorm,
        }
    }

    /// Bytes a pixel.
    pub(crate) fn bytes(self) -> usize {
        match self {
            MapKind::Over | MapKind::Cut | MapKind::Color => 4,
            MapKind::Normal => 2,
            MapKind::Grey => 1,
        }
    }

    /// The most pixels a side it is held at. A larger image is made smaller, so that a
    /// place full of large images fits a lesser machine's memory; what is rough or
    /// metal shows no detail as fine as the colour does.
    fn most_side(self) -> u32 {
        match self {
            MapKind::Grey => 512,
            _ => 1024,
        }
    }
}

/// An image of a mesh's surface ready for the device. Making one takes a while for a
/// large image, and may be done on any thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelMap {
    pub(crate) kind: MapKind,
    /// The width and height of each copy and its pixels, the largest first.
    pub(crate) levels: Vec<(u32, u32, Vec<u8>)>,
}

impl ModelMap {
    pub fn new(kind: MapKind, image: Image) -> ModelMap {
        let mut image = image;
        while image.width().max(image.height()) > kind.most_side() {
            let Some(half) = halved(kind, &image) else {
                break;
            };
            image = half;
        }
        let mut images = vec![image];
        while let Some(next) = images.last().and_then(|image| halved(kind, image)) {
            images.push(next);
        }
        if matches!(kind, MapKind::Over | MapKind::Cut) {
            fill_clear(&mut images);
        }
        if kind == MapKind::Cut {
            keep_cover(&mut images);
        }
        ModelMap {
            kind,
            levels: images
                .into_iter()
                .map(|image| {
                    let (width, height) = (image.width(), image.height());
                    let kept = kind.bytes();
                    let bytes = if kept == 4 {
                        image.into_rgba()
                    } else {
                        let pixels = image.rgba().chunks_exact(4);
                        pixels.flat_map(|pixel| &pixel[..kept]).copied().collect()
                    };
                    (width, height, bytes)
                })
                .collect(),
        }
    }
}

/// The image at half the size each way. Of a colour that shows by its alpha, a clear
/// pixel lends none; of all else, each pixel counts the same.
fn halved(kind: MapKind, image: &Image) -> Option<Image> {
    if matches!(kind, MapKind::Over | MapKind::Cut) {
        return image.halved();
    }
    let (width, height) = (image.width() as usize, image.height() as usize);
    if width == 1 && height == 1 {
        return None;
    }
    let (across, down) = ((width / 2).max(1), (height / 2).max(1));
    let from = image.rgba();
    let mut rgba = Vec::with_capacity(across * down * 4);
    for y in 0..down {
        let rows = [y * 2, (y * 2 + 1).min(height - 1)].map(|row| row * width);
        for x in 0..across {
            let columns = [x * 2, (x * 2 + 1).min(width - 1)];
            let places = [
                (rows[0] + columns[0]) * 4,
                (rows[0] + columns[1]) * 4,
                (rows[1] + columns[0]) * 4,
                (rows[1] + columns[1]) * 4,
            ];
            for channel in 0..4 {
                let sum: u32 = places.iter().map(|at| u32::from(from[at + channel])).sum();
                rgba.push(((sum + 2) / 4) as u8);
            }
        }
    }
    Image::new(across as u32, down as u32, rgba)
}

/// Gives each wholly clear pixel the colour of what is near it, which it lends to the
/// edge of what shows when the image is read between pixels.
fn fill_clear(images: &mut [Image]) {
    for level in (1..images.len()).rev() {
        let (larger, smaller) = images.split_at_mut(level);
        let (Some(larger), Some(smaller)) = (larger.last_mut(), smaller.first()) else {
            continue;
        };
        let (width, across) = (larger.width() as usize, smaller.width() as usize);
        let down = smaller.height() as usize;
        let from = smaller.rgba();
        for (at, pixel) in larger.rgba_mut().chunks_exact_mut(4).enumerate() {
            if pixel[3] == 0 {
                let (x, y) = (at % width / 2, at / width / 2);
                let near = (y.min(down - 1) * across + x.min(across - 1)) * 4;
                pixel[..3].copy_from_slice(&from[near..near + 3]);
            }
        }
    }
}

/// Scales the alpha of each smaller copy so that as much of it is over a half, and so
/// drawn, as of the image itself: leaves do not thin out with distance.
fn keep_cover(images: &mut [Image]) {
    let counts = |image: &Image| {
        let mut counts = [0usize; 256];
        for pixel in image.rgba().chunks_exact(4) {
            counts[usize::from(pixel[3])] += 1;
        }
        counts
    };
    let Some((first, rest)) = images.split_first_mut() else {
        return;
    };
    let pixels = |image: &Image| image.width() as usize * image.height() as usize;
    let covered: usize = counts(first)[128..].iter().sum();
    let share = covered as f64 / pixels(first) as f64;
    if covered == 0 || covered == pixels(first) {
        return;
    }
    for image in rest {
        let wanted = (share * pixels(image) as f64).round() as usize;
        // The alpha that as many pixels are at or over as should be drawn.
        let mut over = 0;
        let edge = counts(image)
            .iter()
            .enumerate()
            .rev()
            .find(|(_, count)| {
                over += **count;
                over >= wanted.max(1)
            })
            .map_or(128, |(alpha, _)| alpha.max(1));
        let scale = 128.0 / edge as f32;
        for pixel in image.rgba_mut().chunks_exact_mut(4) {
            pixel[3] = (f32::from(pixel[3]) * scale).round().min(255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_keeps_the_channels_it_needs_and_ends_at_one_pixel() {
        let image = Image::from_fn(4, 2, |x, y| [x as u8 * 10, y as u8 * 100, 7, 0]);
        let grey = ModelMap::new(MapKind::Grey, image.clone());
        let sizes: Vec<_> = grey.levels.iter().map(|(w, h, _)| (*w, *h)).collect();
        assert_eq!(sizes, [(4, 2), (2, 1), (1, 1)]);
        assert_eq!(grey.levels[0].2, [0, 10, 20, 30, 0, 10, 20, 30]);
        assert_eq!(grey.levels[1].2, [5, 25]);
        let normal = ModelMap::new(MapKind::Normal, image);
        assert_eq!(normal.levels[1].2, [5, 50, 25, 50]);
    }

    #[test]
    fn a_large_map_is_held_smaller() {
        let image = Image::from_fn(2048, 1024, |_, _| [9; 4]);
        let first = |kind| {
            let map = ModelMap::new(kind, image.clone());
            (map.levels[0].0, map.levels[0].1)
        };
        assert_eq!(first(MapKind::Color), (1024, 512));
        assert_eq!(first(MapKind::Grey), (512, 256));
    }

    #[test]
    fn thin_leaves_cover_as_much_when_small_and_clear_pixels_take_their_colour() {
        // Green lines one pixel wide, a quarter of the image, on clear black.
        let image = Image::from_fn(
            64,
            64,
            |x, _| {
                if x % 4 == 0 {
                    [0, 200, 0, 255]
                } else {
                    [0; 4]
                }
            },
        );
        let map = ModelMap::new(MapKind::Cut, image);
        for (width, height, pixels) in &map.levels[..5] {
            let shown = pixels.chunks_exact(4).filter(|p| p[3] >= 128).count();
            assert!(shown as u32 * 4 >= width * height, "{width} by {height}");
            assert!(pixels.chunks_exact(4).all(|p| p[1] == 200 && p[0] == 0));
        }
    }
}
