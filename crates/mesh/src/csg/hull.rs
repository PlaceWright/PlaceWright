//! The convex hull of points, and a solid drawn through a row of places.

use std::collections::HashSet;

use super::seams::Weld;
use super::{cross, dot, sub, Join, Plane, Point, Solid};

/// The most corners of a solid a sweep follows, or each step would have so many faces
/// that joining them takes seconds.
const MOST_SWEPT: usize = 128;

fn over(points: &[Point], face: &[usize; 3], at: Point) -> f64 {
    let [a, b, c] = face.map(|n| points[n]);
    let normal = cross(sub(b, a), sub(c, a));
    dot(normal, sub(at, a)) / dot(normal, normal).sqrt().max(f64::MIN_POSITIVE)
}

/// Four points that are far from being in one plane, to begin a hull with.
fn begin(points: &[Point], near: f64) -> Option<[usize; 4]> {
    let far = |how: &dyn Fn(Point) -> f64| {
        let all = 0..points.len();
        all.max_by(|a, b| how(points[*a]).total_cmp(&how(points[*b])))
    };
    let a = far(&|at| -at[0])?;
    let square = |v: Point| dot(v, v);
    let b = far(&|at| square(sub(at, points[a])))?;
    let way = sub(points[b], points[a]);
    let c = far(&|at| square(cross(way, sub(at, points[a]))))?;
    let up = cross(way, sub(points[c], points[a]));
    let d = far(&|at| dot(up, sub(at, points[a])).abs())?;
    let high = over(points, &[a, b, c], points[d]);
    if square(up).sqrt() <= near * square(way).sqrt() || high.abs() <= near {
        return None;
    }
    // The first three turn so that the fourth is behind them.
    Some(if high > 0.0 {
        [a, c, b, d]
    } else {
        [a, b, c, d]
    })
}

impl Solid {
    /// The least solid with no hollow that holds some points, or `None` if they are all
    /// in one plane.
    pub fn hull_of(points: impl IntoIterator<Item = Point>, color: [u8; 3]) -> Option<Solid> {
        let mut weld = Weld::default();
        for at in points {
            if at.iter().all(|n| n.is_finite()) {
                weld.number(at);
            }
        }
        let points = weld.places;
        let reach = points
            .iter()
            .flatten()
            .fold(0.0_f64, |most, n| most.max(n.abs()));
        let near = 1e-9 * reach.max(1.0);
        let [a, b, c, d] = begin(&points, near * 1e3)?;
        let mut faces = vec![[a, b, c], [a, d, b], [b, d, c], [c, d, a]];
        for (number, at) in points.iter().enumerate() {
            if [a, b, c, d].contains(&number) {
                continue;
            }
            let (seen, mut kept): (Vec<[usize; 3]>, Vec<[usize; 3]>) = faces
                .iter()
                .partition(|face| over(&points, face, *at) > near);
            if seen.is_empty() {
                continue;
            }
            let edges: HashSet<[usize; 2]> = seen
                .iter()
                .flat_map(|[a, b, c]| [[*a, *b], [*b, *c], [*c, *a]])
                .collect();
            let rim = edges.iter().filter(|[a, b]| !edges.contains(&[*b, *a]));
            kept.extend(rim.map(|[a, b]| [*a, *b, number]));
            faces = kept;
        }
        let corners = faces
            .into_iter()
            .map(|face| face.map(|n| points[n]).to_vec());
        Some(Solid::of_faces(corners, color))
    }

    /// The solid drawn through a row of places, each a turn and a position: the hulls of
    /// it at each two neighbours, joined. At one place it is its hull there. `None` if
    /// there are none, or too many for a mesh.
    pub fn swept(&self, through: &[([[f32; 3]; 3], [f32; 3])]) -> Option<Solid> {
        let color = self.faces.first()?.color;
        let hull = Solid::hull_of(self.corners(), color)?;
        let corners = thinned(hull.corners());
        let placed: Vec<Vec<Point>> = through
            .iter()
            .map(|(turn, to)| {
                let place = |at: &Point| -> Point {
                    std::array::from_fn(|row| {
                        dot(turn[row].map(f64::from), *at) + f64::from(to[row])
                    })
                };
                corners.iter().map(place).collect()
            })
            .collect();
        if let [only] = &placed[..] {
            return Solid::hull_of(only.iter().copied(), color);
        }
        let mut hulls = Vec::new();
        for pair in placed.windows(2) {
            hulls.push(Solid::hull_of(pair.concat(), color)?);
        }
        if hulls.is_empty() {
            return None;
        }
        Some(Solid::all(hulls, Join::Union)?.merged())
    }

    pub(super) fn corners(&self) -> Vec<Point> {
        let all = self.faces.iter().flat_map(|face| &face.corners);
        all.copied().collect()
    }

    /// The part of a solid with no hollow that is behind a plane.
    pub(super) fn behind(&self, plane: &Plane) -> Solid {
        let mut faces = Vec::new();
        let mut rim: Vec<Point> = Vec::new();
        for face in &self.faces {
            let kept = match face.about(plane) {
                super::Side::Front => continue,
                super::Side::Back => face.clone(),
                super::Side::On if dot(face.plane.normal, plane.normal) > 0.0 => {
                    return self.clone();
                }
                super::Side::On => continue,
                super::Side::Across(_, None) => continue,
                super::Side::Across(_, Some(behind)) => behind,
            };
            let on = kept.corners.iter();
            rim.extend(on.filter(|at| plane.over(**at).abs() <= super::ON));
            faces.push(kept);
        }
        // The cut is closed by the corners along it, in the order they lie round it.
        let mut weld = Weld::default();
        for at in rim {
            weld.number(at);
        }
        let count = weld.places.len();
        if count >= 3 && !faces.is_empty() {
            let sum = |axis: usize| weld.places.iter().map(|at| at[axis]).sum::<f64>();
            let middle = [0, 1, 2].map(|axis| sum(axis) / count as f64);
            let right = sub(weld.places[0], middle);
            let up = cross(plane.normal, right);
            let turn = |at: &Point| {
                let way = sub(*at, middle);
                dot(way, up).atan2(dot(way, right))
            };
            weld.places.sort_by(|a, b| turn(a).total_cmp(&turn(b)));
            let color = self.faces[0].color;
            faces.extend(super::Face::new(weld.places, color));
        }
        Solid { faces }
    }
}

/// So many corners at most, those furthest along directions spread evenly.
fn thinned(corners: Vec<Point>) -> Vec<Point> {
    let mut weld = Weld::default();
    for at in corners {
        weld.number(at);
    }
    let corners = weld.places;
    if corners.len() <= MOST_SWEPT {
        return corners;
    }
    let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    let mut kept: Vec<usize> = Vec::new();
    let axes = (0..6).map(|n| {
        let mut way = [0.0; 3];
        way[n / 2] = if n % 2 == 0 { 1.0 } else { -1.0 };
        way
    });
    let around = (0..MOST_SWEPT - 6).map(|n| {
        let y = 1.0 - 2.0 * (n as f64 + 0.5) / (MOST_SWEPT - 6) as f64;
        let (sin, cos) = (golden * n as f64).sin_cos();
        let across = (1.0 - y * y).sqrt();
        [cos * across, y, sin * across]
    });
    for way in axes.chain(around) {
        let furthest = (0..corners.len())
            .max_by(|a, b| dot(corners[*a], way).total_cmp(&dot(corners[*b], way)));
        kept.extend(furthest.filter(|n| !kept.contains(n)));
    }
    kept.into_iter().map(|n| corners[n]).collect()
}
