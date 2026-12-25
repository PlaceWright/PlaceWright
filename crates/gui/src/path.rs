//! A `Path2D`: a curve through control points, each with a tangent on either side.
//!
//! Its points are the one value of the hidden property [`POINTS`], which files store and
//! which goes to clients as any other. How Roblox writes that value is not documented,
//! so one it wrote in another way than this module does has no points here.

use placewright_core::value::vector::{length, sub};
use placewright_core::value::{Rect, UDim, UDim2};
use placewright_core::{InstanceId, Reader, Value};

use crate::style::Colour;

/// The property that holds the points.
pub const POINTS: &str = "PropertiesSerialize";

/// The most points a path has: `GetMaxControlPoints`.
pub const MOST_POINTS: usize = 100;

/// The bytes of one point.
const BYTES: usize = 48;

/// How many straight pieces a stretch between two points is measured in.
const PIECES: usize = 32;

/// How far a drawn piece may be from the curve, in pixels.
const NEAR: f32 = 0.1;

/// A `Path2DControlPoint`. The tangents are from its position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControlPoint {
    pub position: UDim2,
    pub left: UDim2,
    pub right: UDim2,
}

/// The curve through control points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spline {
    pub points: Vec<ControlPoint>,
    /// Whether it goes back to its first point, which takes three.
    pub closed: bool,
}

/// How a `Path2D` looks.
#[derive(Clone, Debug, PartialEq)]
pub struct PathStyle {
    pub spline: Spline,
    pub colour: Colour,
    pub transparency: f32,
    pub thickness: f32,
}

/// A `UDim2` as numbers: the scale and the offset across, then down.
type Area = [f32; 4];

/// The four points a stretch bends by.
type Stretch = [Area; 4];

/// The points as [`POINTS`] holds them: how many, then for each its position, its left
/// and its right tangent, each as a `UDim2`'s four numbers.
pub fn write_points(points: &[ControlPoint]) -> Value {
    let mut out = Vec::with_capacity(4 + points.len() * BYTES);
    out.extend((points.len() as u32).to_le_bytes());
    for area in points.iter().flat_map(|p| [p.position, p.left, p.right]) {
        for side in [area.x, area.y] {
            out.extend(side.scale.to_le_bytes());
            out.extend(side.offset.to_le_bytes());
        }
    }
    Value::Bytes(out.into())
}

/// The points a value of [`POINTS`] holds. None if it is not one this module wrote.
pub fn read_points(value: &Value) -> Vec<ControlPoint> {
    let Value::Bytes(bytes) = value else {
        return Vec::new();
    };
    let Some((count, rest)) = bytes.split_first_chunk::<4>() else {
        return Vec::new();
    };
    let count = u32::from_le_bytes(*count) as usize;
    if count > MOST_POINTS || rest.len() != count * BYTES {
        return Vec::new();
    }
    let side = |bytes: &[u8]| {
        let word = |at: usize| bytes[at..at + 4].try_into().unwrap_or_default();
        UDim {
            scale: f32::from_le_bytes(word(0)),
            offset: i32::from_le_bytes(word(4)),
        }
    };
    let area = |bytes: &[u8]| UDim2 {
        x: side(&bytes[..8]),
        y: side(&bytes[8..]),
    };
    rest.chunks_exact(BYTES)
        .map(|point| ControlPoint {
            position: area(&point[..16]),
            left: area(&point[16..32]),
            right: area(&point[32..]),
        })
        .collect()
}

impl PathStyle {
    pub(crate) fn read(read: Reader<'_>) -> PathStyle {
        PathStyle {
            spline: Spline::of(read),
            colour: read.color("Color3", [0.0; 3]),
            transparency: read.number_or_infinite("Transparency", 0.0),
            thickness: read.number_or_infinite("Thickness", 1.0).clamp(0.0, 100.0),
        }
    }
}

impl Spline {
    /// The curve of a `Path2D`.
    pub fn read(model: &placewright_core::DataModel, id: InstanceId) -> Spline {
        Spline::of(model.read(id))
    }

    fn of(read: Reader<'_>) -> Spline {
        let points = read.value(POINTS).unwrap_or(Value::Nil);
        Spline {
            points: read_points(&points),
            closed: read.flag("Closed", false),
        }
    }

    /// The four points each stretch bends by.
    fn stretches(&self) -> Vec<Stretch> {
        let numbers = |area: UDim2| {
            let UDim2 { x, y } = area;
            [x.scale, x.offset as f32, y.scale, y.offset as f32]
        };
        let between = |a: &ControlPoint, b: &ControlPoint| {
            let ends = [a.position, b.position].map(numbers);
            let ways = [a.right, b.left].map(numbers);
            let bends = ways.map(|way| way != [0.0; 4]);
            let by = |end: usize, share: f32, to: Area| {
                [0, 1, 2, 3].map(|n| ends[end][n] + (to[n] - ends[end][n]) * share)
            };
            let handle = |end: usize| [0, 1, 2, 3].map(|n| ends[end][n] + ways[end][n]);
            // With one tangent it bends by three points and with none it is straight, as
            // evenly along as those are.
            let [first, second] = match bends {
                [true, true] => [handle(0), handle(1)],
                [false, false] => [by(0, 1.0 / 3.0, ends[1]), by(1, 1.0 / 3.0, ends[0])],
                [one, _] => {
                    let middle = handle(usize::from(!one));
                    [by(0, 2.0 / 3.0, middle), by(1, 2.0 / 3.0, middle)]
                }
            };
            [ends[0], first, second, ends[1]]
        };
        let mut found: Vec<Stretch> = self
            .points
            .windows(2)
            .map(|pair| between(&pair[0], &pair[1]))
            .collect();
        if let (true, [first, _, .., last]) = (self.closed, &self.points[..]) {
            if self.points.len() >= 3 {
                found.push(between(last, first));
            }
        }
        found
    }

    /// Which stretch a share of the way is in, and how far along that: each stretch is
    /// as much of the way as any other.
    fn within(&self, t: f32) -> Option<(Stretch, f32)> {
        let stretches = self.stretches();
        let along = t.clamp(0.0, 1.0) * stretches.len() as f32;
        let nth = (along as usize).min(stretches.len().checked_sub(1)?);
        Some((stretches[nth], along - nth as f32))
    }

    /// Where the curve is a share `t` of the way: `GetPositionOnCurve`. None with fewer
    /// than two points.
    pub fn position(&self, t: f32) -> Option<UDim2> {
        let (points, t) = self.within(t)?;
        let u = 1.0 - t;
        let shares = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let [xs, xo, ys, yo] =
            [0, 1, 2, 3].map(|part| (0..4).map(|n| points[n][part] * shares[n]).sum::<f32>());
        let side = |scale: f32, offset: f32| UDim {
            scale,
            offset: offset.round() as i32,
        };
        Some(UDim2 {
            x: side(xs, xo),
            y: side(ys, yo),
        })
    }

    /// The same in pixels of an area of this size, to a part of one.
    pub fn point(&self, t: f32, area: [f32; 2]) -> Option<[f32; 2]> {
        let (points, t) = self.within(t)?;
        let at = points.map(|point| pixels(point, area, 1.0));
        let u = 1.0 - t;
        let shares = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        Some([0, 1].map(|axis| (0..4).map(|n| at[n][axis] * shares[n]).sum()))
    }

    /// Which way it goes there, and how fast, in pixels of an area of this size:
    /// `GetTangentOnCurve`.
    pub fn tangent(&self, t: f32, area: [f32; 2]) -> Option<[f32; 2]> {
        let (points, t) = self.within(t)?;
        let at = points.map(|point| pixels(point, area, 1.0));
        let u = 1.0 - t;
        let mut way = [0.0; 2];
        for (n, share) in [3.0 * u * u, 6.0 * u * t, 3.0 * t * t].iter().enumerate() {
            let step = sub(at[n + 1], at[n]);
            way = [way[0] + step[0] * share, way[1] + step[1] * share];
        }
        Some(way)
    }

    /// The points between the straight pieces it is measured in, with the share of the
    /// way of each.
    fn measured(&self, area: [f32; 2]) -> Vec<(f32, [f32; 2])> {
        let count = self.stretches().len() * PIECES;
        (0..=count)
            .filter_map(|n| {
                let t = n as f32 / count.max(1) as f32;
                Some((t, self.point(t, area)?))
            })
            .collect()
    }

    /// How long it is in an area of this size: `GetLength`.
    pub fn length(&self, area: [f32; 2]) -> f32 {
        self.measured(area)
            .windows(2)
            .map(|pair| length(sub(pair[1].1, pair[0].1)))
            .sum()
    }

    /// The share of the way at a share of the length, for the two `ArcLength` methods.
    pub fn at_length(&self, share: f32, area: [f32; 2]) -> f32 {
        let mut left = self.length(area) * share.clamp(0.0, 1.0);
        for pair in self.measured(area).windows(2) {
            let piece = length(sub(pair[1].1, pair[0].1));
            if left <= piece {
                let part = if piece > 0.0 { left / piece } else { 0.0 };
                return pair[0].0 + (pair[1].0 - pair[0].0) * part;
            }
            left -= piece;
        }
        1.0
    }

    /// The box round it, drawn so thick: `GetBoundingRect`.
    pub fn bounds(&self, area: [f32; 2], thickness: f32) -> Rect {
        let points = self.measured(area);
        let Some((_, first)) = points.first() else {
            return Rect {
                min: [0.0; 2],
                max: [0.0; 2],
            };
        };
        let half = thickness / 2.0;
        let mut rect = Rect {
            min: *first,
            max: *first,
        };
        for (_, point) in &points {
            for axis in [0, 1] {
                rect.min[axis] = rect.min[axis].min(point[axis]);
                rect.max[axis] = rect.max[axis].max(point[axis]);
            }
        }
        Rect {
            min: rect.min.map(|n| n - half),
            max: rect.max.map(|n| n + half),
        }
    }

    /// The curve as a line through points, in pixels of an area of this size whose
    /// pixels are `scale` of its offsets.
    pub fn line(&self, area: [f32; 2], scale: f32) -> Vec<[f32; 2]> {
        let mut line = Vec::new();
        for points in self.stretches() {
            let [a, b, c, d] = points.map(|point| pixels(point, area, scale));
            // One that does not leave the line between its ends is that line.
            let off = |[x, y]: [f32; 2]| {
                let ([ax, ay], [dx, dy]) = (a, sub(d, a));
                let along = (x - ax) * dx + (y - ay) * dy;
                let within = (0.0..=dx * dx + dy * dy).contains(&along);
                within && ((x - ax) * dy - (y - ay) * dx).abs() <= NEAR * dx.hypot(dy)
            };
            let straight = off(b) && off(c);
            let bend = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
                (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1])
            };
            let bent = bend(a, b, c).max(bend(b, c, d)) * 0.75;
            let pieces = if straight {
                1
            } else {
                ((bent / NEAR).sqrt().ceil() as usize).clamp(1, 128)
            };
            if line.is_empty() {
                line.push(a);
            }
            for n in 1..=pieces {
                let t = n as f32 / pieces as f32;
                let u = 1.0 - t;
                line.push([0, 1].map(|axis| {
                    u * u * u * a[axis]
                        + 3.0 * u * u * t * b[axis]
                        + 3.0 * u * t * t * c[axis]
                        + t * t * t * d[axis]
                }));
            }
        }
        line.dedup();
        line
    }
}

/// An area in pixels of a room of this size whose pixels are `scale` of its offsets.
fn pixels([xs, xo, ys, yo]: Area, room: [f32; 2], scale: f32) -> [f32; 2] {
    [xs * room[0] + xo * scale, ys * room[1] + yo * scale]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> UDim2 {
        let side = |offset| UDim { scale: 0.0, offset };
        UDim2 {
            x: side(x),
            y: side(y),
        }
    }

    fn corner() -> Spline {
        let point = |x, y| ControlPoint {
            position: at(x, y),
            ..Default::default()
        };
        Spline {
            points: vec![point(0, 0), point(100, 0), point(100, 300)],
            closed: false,
        }
    }

    #[test]
    fn points_are_read_as_they_were_written() {
        let mut points = corner().points;
        points[1].left = UDim2 {
            x: UDim {
                scale: -0.25,
                offset: 3,
            },
            ..at(0, 7)
        };
        assert_eq!(read_points(&write_points(&points)), points);
        assert!(read_points(&Value::Bytes([1, 0, 0, 0, 9].into())).is_empty());
        assert_eq!(write_points(&[]), Value::Bytes([0; 4].into()));
    }

    #[test]
    fn it_is_measured_by_its_stretches_and_by_its_length() {
        let mut spline = corner();
        let area = [1000.0; 2];
        assert_eq!(spline.position(0.5), Some(at(100, 0)));
        assert!((spline.length(area) - 400.0).abs() < 1.0);
        let half = spline.at_length(0.5, area);
        let y = spline.position(half).unwrap().y.offset;
        assert!((y - 100).abs() <= 2, "{y}");
        let [x, y] = spline.tangent(half, area).unwrap();
        assert!(x.abs() < 1e-3 && y > 100.0);
        assert_eq!(spline.bounds(area, 4.0).max, [102.0, 302.0]);
        spline.closed = true;
        assert_eq!(spline.position(1.0), Some(at(0, 0)));
        assert_eq!(Spline::default().position(0.5), None);
    }

    #[test]
    fn it_bends_by_as_many_points_as_it_has_tangents() {
        let mut spline = corner();
        let area = [400.0; 2];
        spline.points.truncate(2);
        let near = |a: Option<[f32; 2]>, b: [f32; 2]| {
            let a = a.unwrap();
            assert!(length(sub(a, b)) < 0.01, "{a:?} {b:?}");
        };
        near(spline.point(0.1, area), [10.0, 0.0]);
        near(spline.tangent(0.0, area), [100.0, 0.0]);
        spline.points[0].right = at(0, 100);
        near(spline.point(0.3, area), [9.0, 42.0]);
        near(spline.tangent(0.3, area), [60.0, 80.0]);
        spline.points[0].right = at(50, 100);
        spline.points[1].left = at(-50, -100);
        near(spline.point(0.3, area), [34.2, 25.2]);
        near(spline.tangent(0.3, area), [87.0, -78.0]);
    }

    #[test]
    fn a_bend_is_drawn_in_as_many_pieces_as_it_takes() {
        let mut spline = corner();
        assert_eq!(spline.line([10.0; 2], 1.0).len(), 3);
        spline.points[0].right = at(0, 200);
        assert!(spline.line([10.0; 2], 1.0).len() > 20);
    }
}
