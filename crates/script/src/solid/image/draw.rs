//! What a script draws on an image. The middle of the pixel at (x, y) is at (x, y) for a
//! circle and a line, so whole numbers name pixels, as the public reference has them;
//! an image that is turned or stretched is laid by its edges, with that middle half a
//! pixel further.

use placewright_core::picture::{Area, Canvas};

use super::paint::{read, Paint, Rgba};

/// An image to read, copied from where it is, as it may be drawn onto itself.
pub(super) struct Source {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

impl Source {
    pub(super) fn of(canvas: &Canvas) -> Source {
        Source {
            size: canvas.size(),
            rgba: canvas.rgba().clone(),
        }
    }

    pub(super) fn bytes(&self, x: usize, y: usize) -> &[u8] {
        let at = (y * self.size[0] as usize + x) * 4;
        self.rgba.get(at..at + 4).unwrap_or(&[0; 4])
    }

    /// The colour at a point, in pixels from the top left corner of the image: of the
    /// nearest pixel, or between the four nearest. `None` outside it.
    pub(super) fn at(&self, [x, y]: [f32; 2], nearest: bool) -> Option<Rgba> {
        let [width, height] = self.size.map(|side| side as f32);
        if !(x >= 0.0 && y >= 0.0 && x < width && y < height) {
            return None;
        }
        if nearest {
            return Some(read(self.bytes(x as usize, y as usize)));
        }
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (right_by, down_by) = (x - left, y - top);
        let column = |n: f32| n.clamp(0.0, width - 1.0) as usize;
        let row = |n: f32| n.clamp(0.0, height - 1.0) as usize;
        // Weighed by alpha, so what is clear lends none of its colour.
        let mut sum = [0.0f32; 4];
        for (dx, across) in [(0.0, 1.0 - right_by), (1.0, right_by)] {
            for (dy, down) in [(0.0, 1.0 - down_by), (1.0, down_by)] {
                let pixel = read(self.bytes(column(left + dx), row(top + dy)));
                let weight = across * down;
                for channel in 0..3 {
                    sum[channel] += pixel[channel] * pixel[3] * weight;
                }
                sum[3] += pixel[3] * weight;
            }
        }
        let alpha = sum[3];
        if alpha <= 0.0 {
            let own = read(self.bytes(column(x.round()), row(y.round())));
            return Some([own[0], own[1], own[2], 0.0]);
        }
        Some([sum[0] / alpha, sum[1] / alpha, sum[2] / alpha, alpha])
    }
}

/// The pixels of the canvas from one corner to another, both among them. `None` where
/// that is none.
fn within(canvas: &Canvas, low: [f64; 2], high: [f64; 2]) -> Option<Area> {
    let mut area = canvas.area();
    for axis in 0..2 {
        let most = f64::from(canvas.size()[axis]) - 1.0;
        let first = low[axis].max(0.0).floor();
        let last = high[axis].min(most).ceil();
        // False for what is not a number too.
        if !(first <= last && first <= most && last >= 0.0) {
            return None;
        }
        area.at[axis] = first as u32;
        area.size[axis] = last as u32 - first as u32 + 1;
    }
    Some(area)
}

/// Draws over the pixels of an area what `of` gives for each: a colour and how much of
/// the pixel it covers.
pub(super) fn over(
    canvas: &Canvas,
    area: Area,
    paint: Paint,
    mut of: impl FnMut(u32, u32) -> Option<(Rgba, f32)>,
) {
    let wide = canvas.size()[0] as usize;
    let [right, bottom] = area.end();
    canvas.change(&[area], |rgba| {
        for y in area.at[1]..bottom {
            for x in area.at[0]..right {
                if let Some((drawn, cover)) = of(x, y) {
                    let at = (y as usize * wide + x as usize) * 4;
                    paint.put(&mut rgba[at..at + 4], drawn, cover);
                }
            }
        }
    });
}

pub(super) fn circle(
    canvas: &Canvas,
    [x, y]: [f32; 2],
    radius: f32,
    color: Rgba,
    is_soft: bool,
    paint: Paint,
) {
    if radius < 0.0 {
        return;
    }
    let reach = f64::from(radius) + if is_soft { 0.5 } else { 0.0 };
    let (middle_x, middle_y) = (f64::from(x), f64::from(y));
    let low = [middle_x - reach, middle_y - reach];
    let high = [middle_x + reach, middle_y + reach];
    let Some(area) = within(canvas, low, high) else {
        return;
    };
    over(canvas, area, paint, |column, row| {
        let (dx, dy) = (f64::from(column) - middle_x, f64::from(row) - middle_y);
        let far = (dx * dx + dy * dy).sqrt();
        let cover = if is_soft {
            (reach - far).clamp(0.0, 1.0) as f32
        } else if far <= f64::from(radius) {
            1.0
        } else {
            0.0
        };
        Some((color, cover))
    });
}

/// How many pieces a line is told in, so that a long one across a large image does not
/// count as a change of all of it.
const PIECES: usize = 16;

pub(super) fn line(
    canvas: &Canvas,
    from: [f32; 2],
    to: [f32; 2],
    color: Rgba,
    is_soft: bool,
    paint: Paint,
) {
    let (mut from, mut to) = (from.map(f64::from), to.map(f64::from));
    if !from.iter().chain(&to).all(|n| n.is_finite()) {
        return;
    }
    let along = [0, 1].map(|axis| to[axis] - from[axis]);
    // The axis it goes further along, and the other.
    let main = usize::from(along[1].abs() > along[0].abs());
    let side = 1 - main;
    if from[main] > to[main] {
        std::mem::swap(&mut from, &mut to);
    }
    let along = [0, 1].map(|axis| to[axis] - from[axis]);
    let slope = if along[main] > 0.0 {
        along[side] / along[main]
    } else {
        0.0
    };
    let length = along[0] * along[0] + along[1] * along[1];
    let sides = canvas.size().map(f64::from);
    let (first, last) = if is_soft {
        (from[main].floor(), to[main].ceil())
    } else {
        (from[main].round(), to[main].round())
    };
    let (first, last) = (first.max(0.0), last.min(sides[main] - 1.0));
    if first > last {
        return;
    }
    let far = |at: [f64; 2]| {
        let off = [0, 1].map(|axis| at[axis] - from[axis]);
        let share = if length > 0.0 {
            ((off[0] * along[0] + off[1] * along[1]) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let [x, y] = [0, 1].map(|axis| off[axis] - along[axis] * share);
        (x * x + y * y).sqrt()
    };
    let mut areas: Vec<Area> = Vec::new();
    let mut spots = Vec::new();
    let (first, last) = (first as u32, last as u32);
    let piece = ((last - first) as usize / PIECES + 1) as u32;
    let mut piece_of: Option<u32> = None;
    for step in first..=last {
        let middle = from[side] + (f64::from(step) - from[main]) * slope;
        let (low, high) = if is_soft {
            // A pixel is touched whose middle is less than one from the line.
            (middle.floor() - 1.0, middle.ceil() + 1.0)
        } else {
            (middle.round(), middle.round())
        };
        let (low, high) = (low.max(0.0), high.min(sides[side] - 1.0));
        if low > high {
            continue;
        }
        for across in low as u32..=high as u32 {
            let mut at = [0u32; 2];
            at[main] = step;
            at[side] = across;
            let cover = if is_soft {
                (1.0 - far(at.map(f64::from))).clamp(0.0, 1.0) as f32
            } else {
                1.0
            };
            if cover <= 0.0 {
                continue;
            }
            spots.push((at, cover));
            let spot = Area { at, size: [1, 1] };
            let of = (step - first) / piece;
            match areas.last_mut().filter(|_| piece_of == Some(of)) {
                Some(area) => *area = area.with(&spot),
                None => areas.push(spot),
            }
            piece_of = Some(of);
        }
    }
    let wide = canvas.size()[0] as usize;
    canvas.change(&areas, |rgba| {
        for ([x, y], cover) in spots {
            let at = (y as usize * wide + x as usize) * 4;
            paint.put(&mut rgba[at..at + 4], color, cover);
        }
    });
}

/// Whole pixels from a corner. What is past the image is left out.
pub(super) fn rectangle(
    canvas: &Canvas,
    at: [i64; 2],
    size: [i64; 2],
    paint: Paint,
    mut of: impl FnMut(u32, u32) -> Rgba,
) {
    let low = at.map(|n| n as f64);
    let high = [0, 1].map(|axis| (at[axis] + size[axis] - 1) as f64);
    if size.iter().any(|side| *side < 1) {
        return;
    }
    if let Some(area) = within(canvas, low, high) {
        over(canvas, area, paint, |x, y| Some((of(x, y), 1.0)));
    }
}

/// An image as it is, its top left corner at a pixel.
pub(super) fn image(canvas: &Canvas, at: [i64; 2], source: &Source, paint: Paint) {
    let size = source.size.map(i64::from);
    let place = |x: u32, y: u32| {
        let column = (i64::from(x) - at[0]) as usize;
        source.bytes(column, (i64::from(y) - at[1]) as usize)
    };
    if paint.replaces() {
        let low = at.map(|n| n as f64);
        let high = [0, 1].map(|axis| (at[axis] + size[axis] - 1) as f64);
        let Some(area) = within(canvas, low, high) else {
            return;
        };
        let wide = canvas.size()[0] as usize;
        let row = area.size[0] as usize * 4;
        canvas.change(&[area], |rgba| {
            for y in area.at[1]..area.end()[1] {
                let to = (y as usize * wide + area.at[0] as usize) * 4;
                let from = (i64::from(y) - at[1]) as usize * source.size[0] as usize
                    + (i64::from(area.at[0]) - at[0]) as usize;
                rgba[to..to + row].copy_from_slice(&source.rgba[from * 4..from * 4 + row]);
            }
        });
        return;
    }
    rectangle(canvas, at, size, paint, |x, y| read(place(x, y)));
}

/// How an image is turned and stretched as it is drawn.
pub(super) struct Placed {
    /// Where on the canvas the pivot comes.
    pub position: [f32; 2],
    pub scale: [f32; 2],
    /// In degrees, clockwise.
    pub rotation: f32,
    /// In the image, in its pixels.
    pub pivot: [f32; 2],
    pub is_nearest: bool,
}

pub(super) fn transformed(canvas: &Canvas, source: &Source, placed: &Placed, paint: Paint) {
    let (sin, cos) = f64::from(placed.rotation).to_radians().sin_cos();
    let [scale, position, pivot] =
        [placed.scale, placed.position, placed.pivot].map(|pair| pair.map(f64::from));
    if scale.contains(&0.0) {
        return;
    }
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let [width, height] = source.size.map(f64::from);
    for corner in [[0.0, 0.0], [width, 0.0], [0.0, height], [width, height]] {
        let [x, y] = [0, 1].map(|axis| (corner[axis] - pivot[axis]) * scale[axis]);
        let at = [
            position[0] + x * cos - y * sin,
            position[1] + x * sin + y * cos,
        ];
        for axis in 0..2 {
            low[axis] = low[axis].min(at[axis]);
            high[axis] = high[axis].max(at[axis]);
        }
    }
    let Some(area) = within(canvas, low, high.map(|n| n - 0.5)) else {
        return;
    };
    over(canvas, area, paint, |x, y| {
        let dx = f64::from(x) + 0.5 - position[0];
        let dy = f64::from(y) + 0.5 - position[1];
        let at = [
            (dx * cos + dy * sin) / scale[0] + pivot[0],
            (dy * cos - dx * sin) / scale[1] + pivot[1],
        ];
        Some((source.at(at.map(|n| n as f32), placed.is_nearest)?, 1.0))
    });
}

#[cfg(test)]
mod tests {
    use super::super::paint::{ALPHA_BLEND, DEFAULT, OVERWRITE};
    use super::*;

    const RED: Rgba = [1.0, 0.0, 0.0, 1.0];
    const PLAIN: Paint = Paint {
        combine: OVERWRITE,
        alpha: DEFAULT,
    };

    fn blank(width: u32, height: u32) -> Canvas {
        let pixels = vec![0; (width * height * 4) as usize];
        Canvas::new([width, height], pixels).unwrap()
    }

    /// Each row's alpha, as `#` for solid, `+` for partly and `.` for clear.
    fn rows(canvas: &Canvas) -> Vec<String> {
        let wide = canvas.size()[0] as usize * 4;
        let sign = |pixel: &[u8]| match pixel[3] {
            0 => '.',
            255 => '#',
            _ => '+',
        };
        let rgba = canvas.rgba();
        let rows = rgba.chunks_exact(wide);
        rows.map(|row| row.chunks_exact(4).map(sign).collect())
            .collect()
    }

    /// What is told to have changed holds all that did.
    fn told_all(canvas: &Canvas) {
        let areas = canvas.since(1);
        let wide = canvas.size()[0] as usize;
        for (n, pixel) in canvas.rgba().chunks_exact(4).enumerate() {
            let (x, y) = ((n % wide) as u32, (n / wide) as u32);
            let holds = |area: &Area| {
                (area.at[0]..area.end()[0]).contains(&x) && (area.at[1]..area.end()[1]).contains(&y)
            };
            assert!(pixel == [0; 4] || areas.iter().any(holds), "{x} {y}");
        }
    }

    #[test]
    fn a_circle_has_a_hard_edge_or_a_soft_one() {
        let canvas = blank(5, 5);
        circle(&canvas, [2.0, 2.0], 2.0, RED, false, PLAIN);
        assert_eq!(rows(&canvas), ["..#..", ".###.", "#####", ".###.", "..#.."]);
        let soft = blank(5, 5);
        circle(&soft, [2.0, 2.0], 2.0, RED, true, PLAIN);
        assert_eq!(rows(&soft), [".+++.", "+###+", "+###+", "+###+", ".+++."]);
        // Most of it is outside.
        let part = blank(5, 5);
        circle(&part, [-1.0, 2.0], 2.0, RED, false, PLAIN);
        assert_eq!(rows(&part), [".....", "#....", "##...", "#....", "....."]);
        circle(&part, [f32::NAN, 2.0], 2.0, RED, false, PLAIN);
        circle(&part, [900.0, 2.0], 2.0, RED, false, PLAIN);
        told_all(&part);
    }

    #[test]
    fn a_line_is_one_pixel_thick() {
        for is_soft in [false, true] {
            let canvas = blank(5, 5);
            line(&canvas, [4.0, 1.0], [0.0, 1.0], RED, is_soft, PLAIN);
            assert_eq!(rows(&canvas), [".....", "#####", ".....", ".....", "....."]);
            told_all(&canvas);
        }
        let steep = blank(5, 5);
        line(&steep, [1.0, 0.0], [3.0, 4.0], RED, false, PLAIN);
        assert_eq!(rows(&steep), [".#...", "..#..", "..#..", "...#.", "...#."]);
        let dot = blank(3, 3);
        line(&dot, [1.0, 1.0], [1.0, 1.0], RED, true, PLAIN);
        assert_eq!(rows(&dot), ["...", ".#.", "..."]);
        // Far past the image at both ends, and all of it beside the image.
        let long = blank(200, 200);
        line(&long, [-1e9, -1e9], [1e9, 1e9], RED, true, PLAIN);
        told_all(&long);
        assert_eq!(long.rgba()[4 * 201 * 100 + 3], 255);
        let copied: u64 = long.since(1).iter().map(Area::pixels).sum();
        assert!(copied < 200 * 200 / 8, "{copied}");
        line(&dot, [9.0, 0.0], [9.0, 3.0], RED, true, PLAIN);
    }

    #[test]
    fn an_image_is_laid_where_it_is_put() {
        let source = Source {
            size: [2, 2],
            rgba: [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [0; 4]].concat(),
        };
        for combine in [OVERWRITE, ALPHA_BLEND] {
            let paint = Paint { combine, ..PLAIN };
            let canvas = blank(3, 3);
            image(&canvas, [2, 1], &source, paint);
            image(&canvas, [-1, -1], &source, paint);
            image(&canvas, [7, 7], &source, paint);
            assert_eq!(rows(&canvas), ["...", "..#", "..#"], "{combine}");
            assert_eq!(canvas.rgba()[4 * 8..4 * 8 + 3], [0, 0, 255]);
        }
    }

    #[test]
    fn a_turned_image_goes_clockwise_round_its_pivot() {
        let source = Source {
            size: [2, 1],
            rgba: [[255, 0, 0, 255], [0, 255, 0, 255]].concat(),
        };
        let mut placed = Placed {
            position: [2.0, 2.0],
            scale: [1.0, 1.0],
            rotation: 0.0,
            pivot: [1.0, 0.5],
            is_nearest: false,
        };
        // Where its middle is put is where it lay, a half pixel down.
        placed.position = [2.0, 1.5];
        let same = blank(4, 4);
        transformed(&same, &source, &placed, PLAIN);
        assert_eq!(rows(&same), ["....", ".##.", "....", "...."]);
        assert_eq!(same.rgba()[4 * 5..4 * 5 + 4], [255, 0, 0, 255]);

        placed.position = [1.5, 2.0];
        placed.rotation = 90.0;
        let turned = blank(4, 4);
        transformed(&turned, &source, &placed, PLAIN);
        assert_eq!(rows(&turned), ["....", ".#..", ".#..", "...."]);
        assert_eq!(turned.rgba()[4 * 5..4 * 5 + 2], [255, 0], "red is on top");

        placed.rotation = 0.0;
        placed.scale = [2.0, 4.0];
        placed.position = [2.0, 2.0];
        placed.is_nearest = true;
        let large = blank(4, 4);
        transformed(&large, &source, &placed, PLAIN);
        assert_eq!(rows(&large), ["####"; 4]);
        assert_eq!(large.rgba()[4..8], [255, 0, 0, 255]);
        assert_eq!(large.rgba()[8..12], [0, 255, 0, 255]);
    }
}
