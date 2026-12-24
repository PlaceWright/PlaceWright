//! Corners that are at one point, and the corners that lie along the sides of faces.

use std::collections::HashMap;

use super::{dot, sides, sub, Face, Point, ON};

/// Corners within this of one another are one.
const NEAR: f64 = ON * 4.0;

/// Numbers points, those at one place alike.
#[derive(Default)]
pub(super) struct Weld {
    /// The points in each cell of a grid, by number.
    cells: HashMap<[i64; 3], Vec<usize>>,
    pub(super) places: Vec<Point>,
}

impl Weld {
    /// The cells of the grid within reach of a point: mostly the one it is in.
    fn near(at: Point) -> impl Iterator<Item = [i64; 3]> {
        const CELL: f64 = NEAR * 16.0;
        let from = at.map(|n| ((n - NEAR) / CELL).floor() as i64);
        let to = at.map(|n| ((n + NEAR) / CELL).floor() as i64);
        (from[0]..=to[0]).flat_map(move |x| {
            (from[1]..=to[1]).flat_map(move |y| (from[2]..=to[2]).map(move |z| [x, y, z]))
        })
    }

    pub(super) fn number(&mut self, at: Point) -> usize {
        for cell in Weld::near(at) {
            for number in self.cells.get(&cell).into_iter().flatten() {
                let off = sub(self.places[*number], at);
                if dot(off, off) <= NEAR * NEAR {
                    return *number;
                }
            }
        }
        let number = self.places.len();
        self.places.push(at);
        for cell in Weld::near(at) {
            self.cells.entry(cell).or_default().push(number);
        }
        number
    }
}

/// Every corner of a solid, to put in the sides of the faces they lie along: a face
/// beside one that was cut has corners along its side it does not know of, and the two
/// would part by a hair where they meet.
pub(super) struct Seams {
    /// By where they are along X.
    corners: Vec<Point>,
}

impl Seams {
    pub(super) fn of(faces: &[Face]) -> Seams {
        let mut weld = Weld::default();
        for at in faces.iter().flat_map(|face| &face.corners) {
            weld.number(*at);
        }
        let mut corners = weld.places;
        corners.sort_by(|a, b| {
            let by = |n: usize| a[n].total_cmp(&b[n]);
            by(0).then(by(1)).then(by(2))
        });
        Seams { corners }
    }

    pub(super) fn along(&self, corners: &[Point]) -> Vec<Point> {
        let mut out = Vec::with_capacity(corners.len());
        for (a, b) in sides(corners) {
            out.push(a);
            let way = sub(b, a);
            let long = dot(way, way).sqrt();
            if long < ON {
                continue;
            }
            let near = ON * 4.0;
            let (low, high) = (a[0].min(b[0]) - near, a[0].max(b[0]) + near);
            let from = self.corners.partition_point(|at| at[0] < low);
            let mut found: Vec<(f64, Point)> = Vec::new();
            for at in &self.corners[from..] {
                if at[0] > high {
                    break;
                }
                let to = sub(*at, a);
                let share = dot(to, way) / long;
                if share > near && share < long - near && dot(to, to) - share * share < near * near
                {
                    found.push((share, *at));
                }
            }
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            out.extend(found.into_iter().map(|(_, at)| at));
        }
        out
    }
}
