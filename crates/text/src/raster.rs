//! Glyphs as coverage: an outline filled, or grown outwards for a stroke.

use ab_glyph_rasterizer::{point, Rasterizer};
use skrifa::font::glyph::outline::PathElement;

use crate::families::FontRef;

/// How far a made-up italic leans: the tangent of 12 degrees.
const SLANT: f32 = 0.2126;

/// The parts of a pixel's width a glyph is drawn at.
pub(crate) const STEPS: f32 = 4.0;

/// The largest em drawn, in pixels. A larger glyph is drawn at this size.
const MAX_EM: f32 = 2048.0;

/// One picture of a glyph: what a cache of pictures is keyed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub(crate) file: FontRef,
    pub(crate) glyph: u16,
    pub(crate) weight: u16,
    pub(crate) width: u16,
    pub(crate) slant: bool,
    /// The em, in 64ths of a pixel.
    pub(crate) em: u32,
    /// How far right of a whole pixel it is drawn, in quarters of one.
    pub(crate) step: u8,
    /// How far it is grown, in quarters of a pixel; 0 for the letter itself.
    pub(crate) stroke: u16,
}

impl GlyphKey {
    /// The same glyph grown outwards by `width` pixels, to the nearest quarter, to be
    /// drawn beneath it. A width that rounds to nothing gives the glyph itself.
    pub fn stroked(self, width: f32) -> GlyphKey {
        GlyphKey {
            stroke: (width * 4.0).round().clamp(0.0, 1024.0) as u16,
            ..self
        }
    }

    /// The same glyph drawn `by` times as large, its pen `x` pixels to the right of
    /// where it is laid out from. Also gives the whole pixel its pen is then at. What it
    /// is grown by stays as it is.
    pub fn scaled(self, by: f32, x: f32) -> (GlyphKey, f32) {
        let quarters = ((x + f32::from(self.step) / STEPS) * by * STEPS).round();
        let whole = (quarters / STEPS).floor();
        let key = GlyphKey {
            em: (self.em as f32 * by).round() as u32,
            step: (quarters - whole * STEPS) as u8,
            ..self
        };
        (key, whole)
    }

    pub(crate) fn em_of(pixels: f32) -> u32 {
        (pixels.clamp(0.0, MAX_EM) * 64.0).round() as u32
    }
}

/// A glyph's coverage: how much of each pixel it covers, a row at a time from the top,
/// 0 for none and 255 for all, with no gamma applied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphImage {
    /// The picture's left column, in pixels right of the pen.
    pub left: i32,
    /// The picture's top row, in pixels below the pen: above the baseline is negative.
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub coverage: Vec<u8>,
}

/// Draws an outline whose points are in font units, `units` to the em, y up.
pub(crate) fn draw(path: &[PathElement], units: f32, key: &GlyphKey) -> GlyphImage {
    let segments = flatten(path, units, key);
    let grown = f32::from(key.stroke) / 4.0;
    let reach = if key.stroke == 0 { 0.0 } else { grown + 0.5 };
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for point in segments.iter().flatten() {
        for axis in 0..2 {
            low[axis] = low[axis].min(point[axis]);
            high[axis] = high[axis].max(point[axis]);
        }
    }
    if segments.is_empty() {
        return GlyphImage::default();
    }
    let left = (low[0] - reach).floor();
    let top = (low[1] - reach).floor();
    let width = ((high[0] + reach).ceil() - left).max(1.0) as usize;
    let height = ((high[1] + reach).ceil() - top).max(1.0) as usize;
    let segments: Vec<[[f32; 2]; 2]> = segments
        .iter()
        .map(|segment| segment.map(|[x, y]| [x - left, y - top]))
        .collect();

    let mut fill = Rasterizer::new(width, height);
    for [a, b] in &segments {
        fill.draw_line(point(a[0], a[1]), point(b[0], b[1]));
    }
    let mut coverage = vec![0.0f32; width * height];
    fill.for_each_pixel(|at, covered| coverage[at] = covered);
    if key.stroke != 0 {
        grow(&segments, grown, width, height, &mut coverage);
    }
    GlyphImage {
        left: left as i32,
        top: top as i32,
        width: width as u32,
        height: height as u32,
        coverage: coverage
            .iter()
            .map(|covered| (covered.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
    }
}

/// Raises each pixel's coverage to that of the shape grown by `grown` pixels, from how
/// far the pixel's centre is from the outline.
fn grow(segments: &[[[f32; 2]; 2]], grown: f32, width: usize, height: usize, coverage: &mut [f32]) {
    let reach = grown + 0.5;
    let mut nearest = vec![reach * reach; width * height];
    // How many times the outline winds around each centre: each crossing is noted at the
    // first centre right of it and summed along the row.
    let mut winding = vec![0i32; width * height];
    for [a, b] in segments {
        let rows = cells(a[1].min(b[1]) - reach, a[1].max(b[1]) + reach, height);
        let columns = cells(a[0].min(b[0]) - reach, a[0].max(b[0]) + reach, width);
        let along = [b[0] - a[0], b[1] - a[1]];
        let length = along[0] * along[0] + along[1] * along[1];
        for row in rows {
            let y = row as f32 + 0.5;
            if (a[1] <= y) != (b[1] <= y) {
                let x = a[0] + along[0] * (y - a[1]) / along[1];
                let column = (x - 0.5).ceil().max(0.0) as usize;
                if column < width {
                    winding[row * width + column] += if a[1] <= y { 1 } else { -1 };
                }
            }
            for column in columns.clone() {
                let from = [column as f32 + 0.5 - a[0], y - a[1]];
                let at = if length > 0.0 {
                    ((from[0] * along[0] + from[1] * along[1]) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let off = [from[0] - along[0] * at, from[1] - along[1] * at];
                let distance = off[0] * off[0] + off[1] * off[1];
                let near = &mut nearest[row * width + column];
                *near = near.min(distance);
            }
        }
    }
    for row in 0..height {
        let mut inside = 0;
        for at in row * width..(row + 1) * width {
            inside += winding[at];
            let distance = nearest[at].sqrt();
            let grown = if inside != 0 {
                reach + distance
            } else {
                reach - distance
            };
            coverage[at] = coverage[at].max(grown);
        }
    }
}

/// The cells whose centres are between two places along an axis.
fn cells(from: f32, to: f32, count: usize) -> std::ops::Range<usize> {
    let first = (from - 0.5).ceil().max(0.0) as usize;
    let last = ((to - 0.5).floor() + 1.0).max(0.0) as usize;
    first..last.min(count)
}

/// The outline as straight lines in pixels, y down.
fn flatten(path: &[PathElement], units: f32, key: &GlyphKey) -> Vec<[[f32; 2]; 2]> {
    let scale = key.em as f32 / 64.0 / units;
    let slant = if key.slant { SLANT } else { 0.0 };
    let shift = f32::from(key.step) / STEPS;
    let place = |x: f32, y: f32| [(x + y * slant) * scale + shift, -y * scale];
    let mut lines: Vec<[[f32; 2]; 2]> = Vec::with_capacity(path.len() * 4);
    let mut start = [0.0; 2];
    let mut pen = [0.0; 2];
    for element in path {
        match *element {
            PathElement::MoveTo { x, y } => {
                start = place(x, y);
                pen = start;
            }
            PathElement::LineTo { x, y } => {
                let to = place(x, y);
                lines.push([pen, to]);
                pen = to;
            }
            PathElement::QuadTo { cx0, cy0, x, y } => {
                let (control, to) = (place(cx0, cy0), place(x, y));
                let from = pen;
                let bend = bend(from, control, to);
                let steps = pieces(bend * 0.25);
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let next = [0, 1].map(|i| {
                        let a = from[i] + (control[i] - from[i]) * t;
                        let b = control[i] + (to[i] - control[i]) * t;
                        a + (b - a) * t
                    });
                    lines.push([pen, next]);
                    pen = next;
                }
            }
            PathElement::CurveTo {
                cx0,
                cy0,
                cx1,
                cy1,
                x,
                y,
            } => {
                let (first, second, to) = (place(cx0, cy0), place(cx1, cy1), place(x, y));
                let from = pen;
                let steps = pieces(bend(from, first, second).max(bend(first, second, to)) * 0.75);
                for step in 1..=steps {
                    let t = step as f32 / steps as f32;
                    let u = 1.0 - t;
                    let next = [0, 1].map(|i| {
                        u * u * u * from[i]
                            + 3.0 * u * u * t * first[i]
                            + 3.0 * u * t * t * second[i]
                            + t * t * t * to[i]
                    });
                    lines.push([pen, next]);
                    pen = next;
                }
            }
            PathElement::Close => {
                if pen != start {
                    lines.push([pen, start]);
                }
                pen = start;
            }
        }
    }
    lines
}

/// How far a curve's middle control point is from straight.
fn bend(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
}

/// The straight pieces that keep a curve bent so far within a twentieth of a pixel.
fn pieces(bend: f32) -> u32 {
    ((bend / 0.05).sqrt().ceil() as u32).clamp(1, 64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(key: GlyphKey) -> GlyphImage {
        let at = |x: f32, y: f32| PathElement::LineTo { x, y };
        draw(
            &[
                PathElement::MoveTo { x: 0.0, y: 0.0 },
                at(0.0, 1.0),
                at(1.0, 1.0),
                at(1.0, 0.0),
                PathElement::Close,
            ],
            1.0,
            &key,
        )
    }

    fn key() -> GlyphKey {
        GlyphKey {
            file: FontRef::Ours(crate::families::File::Arimo),
            glyph: 0,
            weight: 400,
            width: 100,
            slant: false,
            em: 4 * 64,
            step: 0,
            stroke: 0,
        }
    }

    #[test]
    fn a_square_covers_its_pixels_and_no_others() {
        let image = square(key());
        assert_eq!((image.left, image.top), (0, -4));
        assert_eq!((image.width, image.height), (4, 4));
        assert!(image.coverage.iter().all(|covered| *covered == 255));
        let image = square(GlyphKey { step: 1, ..key() });
        assert_eq!(image.width, 5);
        assert_eq!(&image.coverage[..5], [191, 255, 255, 255, 64]);
    }

    #[test]
    fn a_stroke_grows_every_side_by_its_width_with_round_corners() {
        let image = square(key().stroked(1.0));
        assert_eq!((image.left, image.top), (-2, -6));
        let at = |x: i32, y: i32| {
            image.coverage[((y - image.top) * image.width as i32 + x - image.left) as usize]
        };
        for along in 0..4 {
            for (x, y) in [(-1, -1 - along), (4, -1 - along), (along, 0), (along, -5)] {
                assert_eq!(at(x, y), 255, "{x} {y}");
            }
        }
        assert_eq!(at(-2, -2), 0);
        let corner = at(-1, -5);
        assert!(corner > 150 && corner < 255, "{corner}");
        assert_eq!(at(1, -2), 255);
    }

    #[test]
    fn a_thin_stroke_covers_part_of_the_pixels_beside_the_letter() {
        let image = square(key().stroked(0.5));
        let beside = image.coverage[(image.width * 2) as usize];
        assert!((126..=129).contains(&beside), "{beside}");
        assert_eq!(key().stroked(0.1), key());
    }
}
