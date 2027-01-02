//! Glyphs as coverage: an outline filled, or grown outwards for a stroke.

use ab_glyph_rasterizer::{point, Rasterizer};
use skrifa::font::glyph::outline::PathElement;

use crate::families::FontRef;

/// How far a made-up italic leans: the tangent of 12 degrees.
const SLANT: f32 = 0.2126;

/// How much thicker a made-up bold is, as a share of the em.
const BOLD: f32 = 1.0 / 24.0;

/// The parts of a pixel's width a glyph is drawn at.
pub(crate) const STEPS: f32 = 4.0;

/// The largest em drawn, in pixels. A larger glyph is drawn at this size.
const MAX_EM: f32 = 2048.0;

/// How many times its width a stroke's pointed corner may reach. A sharper one is cut
/// off, as a bevelled one is.
const MITRE_LIMIT: f32 = 4.0;

/// How a stroke round a letter turns its corners.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StrokeJoin {
    #[default]
    Round,
    Bevel,
    Mitre,
}

/// One picture of a glyph: what a cache of pictures is keyed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub(crate) file: FontRef,
    pub(crate) glyph: u16,
    pub(crate) weight: u16,
    pub(crate) width: u16,
    pub(crate) slant: bool,
    pub(crate) bold: bool,
    /// The em, in 64ths of a pixel.
    pub(crate) em: u32,
    /// How far right of a whole pixel it is drawn, in quarters of one.
    pub(crate) step: u8,
    /// How far it is grown, in quarters of a pixel; 0 for the letter itself.
    pub(crate) stroke: u16,
    pub(crate) join: StrokeJoin,
    /// The standard deviation of its blur, in quarters of a pixel.
    pub(crate) blur: u16,
}

impl GlyphKey {
    /// Whether it is the box that stands for a character no font has.
    pub fn is_missing(self) -> bool {
        self.glyph == 0 && self.file != FontRef::Drawn
    }

    /// The same glyph grown outwards by `width` pixels, to the nearest quarter, to be
    /// drawn beneath it. A width that rounds to nothing gives the glyph itself.
    pub fn stroked(self, width: f32) -> GlyphKey {
        GlyphKey {
            stroke: (width * 4.0).round().clamp(0.0, 1024.0) as u16,
            ..self
        }
    }

    /// The same glyph with the corners of what it is grown by turned so.
    pub fn joined(self, join: StrokeJoin) -> GlyphKey {
        let join = if self.stroke == 0 {
            StrokeJoin::Round
        } else {
            join
        };
        GlyphKey { join, ..self }
    }

    /// The same glyph blurred, `deep` pixels being the standard deviation.
    pub fn blurred(self, deep: f32) -> GlyphKey {
        GlyphKey {
            blur: (deep * 4.0).round().clamp(0.0, 400.0) as u16,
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
    let mut segments = flatten(path, units, key);
    segments.retain(|[a, b]| a != b);
    // A made-up bold is the letter grown, its corners as sharp as they were.
    let thicker = thicker(key);
    let join = if key.stroke == 0 && key.bold {
        StrokeJoin::Mitre
    } else {
        key.join
    };
    let grown = f32::from(key.stroke) / 4.0 + thicker;
    let reach = if grown == 0.0 { 0.0 } else { grown + 0.5 };
    let turns = match join {
        StrokeJoin::Round => Vec::new(),
        join => turns(&segments, grown, join),
    };
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for point in segments
        .iter()
        .flatten()
        .chain(turns.iter().map(|t| &t.tip))
    {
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
    let turns: Vec<Turn> = turns
        .into_iter()
        .map(|turn| Turn {
            at: [turn.at[0] - left, turn.at[1] - top],
            ..turn
        })
        .collect();

    let mut fill = Rasterizer::new(width, height);
    for [a, b] in &segments {
        fill.draw_line(point(a[0], a[1]), point(b[0], b[1]));
    }
    let mut coverage = vec![0.0f32; width * height];
    fill.for_each_pixel(|at, covered| coverage[at] = covered);
    if grown != 0.0 {
        let turned = join != StrokeJoin::Round;
        grow(
            &segments,
            turned.then_some(&turns[..]),
            grown,
            [width, height],
            &mut coverage,
        );
    }
    let (mut left, mut top, mut width, mut height) = (left, top, width, height);
    if key.blur != 0 {
        let deep = f32::from(key.blur) / 4.0;
        let pad;
        (coverage, pad) = blur(&coverage, [width, height], deep);
        left -= pad as f32;
        top -= pad as f32;
        width += pad * 2;
        height += pad * 2;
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

/// A picture made elsewhere, blurred by so many quarters of a pixel.
pub(crate) fn blurred(image: GlyphImage, quarters: u16) -> GlyphImage {
    if quarters == 0 || image.width == 0 || image.height == 0 {
        return image;
    }
    let coverage: Vec<f32> = image
        .coverage
        .iter()
        .map(|covered| f32::from(*covered) / 255.0)
        .collect();
    let sides = [image.width as usize, image.height as usize];
    let (coverage, pad) = blur(&coverage, sides, f32::from(quarters) / 4.0);
    GlyphImage {
        left: image.left - pad as i32,
        top: image.top - pad as i32,
        width: image.width + pad as u32 * 2,
        height: image.height + pad as u32 * 2,
        coverage: coverage
            .iter()
            .map(|covered| (covered.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
    }
}

/// Spreads coverage by a bell curve, over a picture so many pixels larger all round.
fn blur(coverage: &[f32], [width, height]: [usize; 2], deep: f32) -> (Vec<f32>, usize) {
    let pad = (deep * 3.0).ceil() as usize;
    let bell: Vec<f32> = (0..=pad)
        .map(|n| (-0.5 * (n as f32 / deep).powi(2)).exp())
        .collect();
    let whole = bell[0] + 2.0 * bell[1..].iter().sum::<f32>();
    let [wide, tall] = [width + pad * 2, height + pad * 2];
    let mut across = vec![0.0; wide * height];
    for (line, from) in across
        .chunks_exact_mut(wide)
        .zip(coverage.chunks_exact(width))
    {
        for (at, covered) in from
            .iter()
            .enumerate()
            .filter(|(_, covered)| **covered > 0.0)
        {
            for (n, to) in line[at..=at + pad * 2].iter_mut().enumerate() {
                *to += covered * bell[n.abs_diff(pad)] / whole;
            }
        }
    }
    let mut out = vec![0.0; wide * tall];
    for (row, from) in across.chunks_exact(wide).enumerate() {
        for n in 0..=pad * 2 {
            let share = bell[n.abs_diff(pad)] / whole;
            let to = &mut out[(row + n) * wide..(row + n + 1) * wide];
            for (to, from) in to.iter_mut().zip(from) {
                *to += from * share;
            }
        }
    }
    (out, pad)
}

/// A corner of an outline, and what fills the wedge outside it.
#[derive(Clone, Copy, Debug)]
struct Turn {
    at: [f32; 2],
    /// The way the outline comes to it and goes on, each one long.
    ways: [[f32; 2]; 2],
    /// Away from both sides, each one long, and between those.
    normals: [[f32; 2]; 2],
    middle: [f32; 2],
    /// The cosine of half the angle it turns by.
    half: f32,
    pointed: bool,
    /// The farthest point of it.
    tip: [f32; 2],
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

/// The corners of the closed outlines the segments make.
fn turns(segments: &[[[f32; 2]; 2]], grown: f32, join: StrokeJoin) -> Vec<Turn> {
    let way = |[a, b]: [[f32; 2]; 2]| {
        let long = (b[0] - a[0]).hypot(b[1] - a[1]);
        [(b[0] - a[0]) / long, (b[1] - a[1]) / long]
    };
    let mut found = Vec::new();
    let mut first = 0;
    for (n, segment) in segments.iter().enumerate() {
        let next = segments.get(n + 1).filter(|next| next[0] == segment[1]);
        let next = match next {
            Some(next) => *next,
            // The end of one outline, which comes back to its start.
            None => {
                let start = segments[first];
                first = n + 1;
                if start[0] != segment[1] {
                    continue;
                }
                start
            }
        };
        let (from, to) = (way(*segment), way(next));
        let cross = from[0] * to[1] - from[1] * to[0];
        if cross.abs() < 1e-4 && dot(from, to) > 0.0 {
            continue;
        }
        // Outside is the side it turns away from.
        let side = if cross > 0.0 { 1.0 } else { -1.0 };
        let normals = [from, to].map(|[x, y]| [y * side, -x * side]);
        let sum = [normals[0][0] + normals[1][0], normals[0][1] + normals[1][1]];
        let long = sum[0].hypot(sum[1]);
        let half = long / 2.0;
        let middle = if long > 1e-4 {
            sum.map(|n| n / long)
        } else {
            from
        };
        let pointed = join == StrokeJoin::Mitre && half * MITRE_LIMIT >= 1.0;
        let reach = if pointed { grown / half } else { grown };
        let at = segment[1];
        found.push(Turn {
            at,
            ways: [from, to],
            normals,
            middle,
            half,
            pointed,
            tip: [at[0] + middle[0] * reach, at[1] + middle[1] * reach],
        });
    }
    found
}

impl Turn {
    /// How far a point is from the corner, as its stroke counts it: `grown` at the edge
    /// of the stroke. None if a side is nearer than the corner is.
    fn distance(&self, point: [f32; 2], grown: f32) -> Option<f32> {
        let from = [point[0] - self.at[0], point[1] - self.at[1]];
        if dot(from, self.ways[0]) < 0.0 || dot(from, self.ways[1]) > 0.0 {
            return None;
        }
        let away = if self.pointed {
            dot(from, self.normals[0]).max(dot(from, self.normals[1]))
        } else {
            dot(from, self.middle) + grown * (1.0 - self.half)
        };
        Some(away.max(0.0))
    }
}

/// Raises each pixel's coverage to that of the shape grown by `grown` pixels, from how
/// far the pixel's centre is from the outline. Its corners are round unless `turns` says
/// how they are turned.
fn grow(
    segments: &[[[f32; 2]; 2]],
    turns: Option<&[Turn]>,
    grown: f32,
    [width, height]: [usize; 2],
    coverage: &mut [f32],
) {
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
                    (from[0] * along[0] + from[1] * along[1]) / length
                } else {
                    0.0
                };
                if turns.is_some() && !(-1e-4..=1.0001).contains(&at) {
                    continue;
                }
                let at = at.clamp(0.0, 1.0);
                let off = [from[0] - along[0] * at, from[1] - along[1] * at];
                let distance = off[0] * off[0] + off[1] * off[1];
                let near = &mut nearest[row * width + column];
                *near = near.min(distance);
            }
        }
    }
    for turn in turns.unwrap_or_default() {
        let around = |at: f32, most: usize| {
            let reach = reach.max(grown / turn.half.max(1.0 / MITRE_LIMIT) + 0.5);
            cells(at - reach, at + reach, most)
        };
        for row in around(turn.at[1], height) {
            for column in around(turn.at[0], width) {
                let centre = [column as f32 + 0.5, row as f32 + 0.5];
                if let Some(distance) = turn.distance(centre, grown) {
                    let near = &mut nearest[row * width + column];
                    *near = near.min(distance * distance);
                }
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

/// How far a made-up bold grows a letter on every side, in pixels.
fn thicker(key: &GlyphKey) -> f32 {
    if key.bold {
        key.em as f32 / 64.0 * BOLD / 2.0
    } else {
        0.0
    }
}

/// The outline as straight lines in pixels, y down. A made-up bold is moved so that it
/// grows up and to the right alone, and stands where the letter did.
fn flatten(path: &[PathElement], units: f32, key: &GlyphKey) -> Vec<[[f32; 2]; 2]> {
    let scale = key.em as f32 / 64.0 / units;
    let slant = if key.slant { SLANT } else { 0.0 };
    let raise = thicker(key);
    let shift = f32::from(key.step) / STEPS + raise;
    let place = |x: f32, y: f32| [(x + y * slant) * scale + shift, -y * scale - raise];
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
            bold: false,
            em: 4 * 64,
            step: 0,
            stroke: 0,
            join: StrokeJoin::Round,
            blur: 0,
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
    fn a_stroke_turns_its_corners_as_its_join_says() {
        let ink = |join| {
            let image = square(key().stroked(2.0).joined(join));
            image.coverage.iter().map(|c| f32::from(*c)).sum::<f32>() / 255.0
        };
        // A square of 4 grown by 2: its sides, and four corners of 2 by 2.
        let sides = 16.0 + 4.0 * 8.0;
        assert!((ink(StrokeJoin::Mitre) - (sides + 16.0)).abs() < 0.5);
        assert!((ink(StrokeJoin::Bevel) - (sides + 8.0)).abs() < 0.8);
        let round = std::f32::consts::PI * 4.0;
        assert!((ink(StrokeJoin::Round) - (sides + round)).abs() < 0.8);
        assert_eq!(key().joined(StrokeJoin::Mitre), key());
    }

    #[test]
    fn a_blurred_letter_is_as_dark_in_all() {
        let image = square(key().blurred(1.5));
        assert_eq!((image.left, image.top, image.width), (-5, -9, 14));
        let all: f32 = image.coverage.iter().map(|c| f32::from(*c)).sum();
        assert!((all / 255.0 - 16.0).abs() < 0.3, "{all}");
        let middle = image.coverage[(image.width * 6 + 6) as usize];
        assert!(middle > 100 && middle < 220, "{middle}");
    }

    #[test]
    fn a_made_up_bold_grows_up_and_to_the_right() {
        let key = GlyphKey {
            bold: true,
            em: 48 * 64,
            ..key()
        };
        let image = square(key);
        let at = |x: i32, y: i32| {
            let [x, y] = [x - image.left, y - image.top];
            let inside = x >= 0 && y >= 0 && x < image.width as i32 && y < image.height as i32;
            inside.then(|| image.coverage[(y * image.width as i32 + x) as usize])
        };
        // 48 pixels each way become 50.
        assert_eq!((at(0, -1), at(49, -50)), (Some(255), Some(255)));
        for (x, y) in [(-1, -1), (50, -1), (0, 0), (0, -51)] {
            assert_eq!(at(x, y).unwrap_or(0), 0, "{x} {y}");
        }
    }

    #[test]
    fn a_thin_stroke_covers_part_of_the_pixels_beside_the_letter() {
        let image = square(key().stroked(0.5));
        let beside = image.coverage[(image.width * 2) as usize];
        assert!((126..=129).contains(&beside), "{beside}");
        assert_eq!(key().stroked(0.1), key());
    }
}
