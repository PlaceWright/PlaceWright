//! The nearest point of a surface, found without looking at all of it.

use crate::edit::near::{apart, mixed, nearest};

type Vector = [f32; 3];

/// Triangles in boxes, each box in a larger one.
pub(super) struct Near {
    triangles: Vec<([u32; 3], [Vector; 3])>,
    rooms: Vec<Room>,
}

struct Room {
    low: Vector,
    high: Vector,
    /// Its triangles, for one that holds no rooms.
    first: usize,
    last: usize,
    /// Its two rooms, the second at this place and the first right after this one.
    second: Option<usize>,
}

/// How many triangles a room is not parted any more at.
const FEW: usize = 4;

impl Near {
    pub(super) fn new(points: &[Vector], triangles: &[[u32; 3]]) -> Near {
        let with_corners = |corners: &[u32; 3]| (*corners, corners.map(|n| points[n as usize]));
        let mut near = Near {
            triangles: triangles.iter().map(with_corners).collect(),
            rooms: Vec::new(),
        };
        if !near.triangles.is_empty() {
            near.part(0, near.triangles.len());
        }
        near
    }

    fn part(&mut self, first: usize, last: usize) {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for at in self.triangles[first..last].iter().flat_map(|(_, at)| at) {
            for axis in 0..3 {
                low[axis] = low[axis].min(at[axis]);
                high[axis] = high[axis].max(at[axis]);
            }
        }
        let here = self.rooms.len();
        self.rooms.push(Room {
            low,
            high,
            first,
            last,
            second: None,
        });
        if last - first <= FEW {
            return;
        }
        let long = |axis: usize| high[axis] - low[axis];
        let axis = (1..3).fold(
            0,
            |best, axis| {
                if long(axis) > long(best) {
                    axis
                } else {
                    best
                }
            },
        );
        let middle = |(_, at): &([u32; 3], [Vector; 3])| at[0][axis] + at[1][axis] + at[2][axis];
        let half = (last - first) / 2;
        self.triangles[first..last]
            .select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
        self.part(first, first + half);
        self.rooms[here].second = Some(self.rooms.len());
        self.part(first + half, last);
    }

    /// The corners of the triangle nearest to a point, and how much of its nearest point
    /// each is.
    pub(super) fn find(&self, point: Vector) -> Option<([u32; 3], [f32; 3])> {
        let off = |room: usize| {
            let Room { low, high, .. } = &self.rooms[room];
            apart(point, [0, 1, 2].map(|i| point[i].max(low[i]).min(high[i])))
        };
        let mut best = None;
        let mut least = f32::INFINITY;
        let mut todo = Vec::new();
        if !self.rooms.is_empty() {
            todo.push((0, off(0)));
        }
        while let Some((at, away)) = todo.pop() {
            if away >= least {
                continue;
            }
            let room = &self.rooms[at];
            if let Some(second) = room.second {
                let mut two = [(at + 1, off(at + 1)), (second, off(second))];
                // The nearer is looked in first.
                two.sort_by(|a, b| b.1.total_cmp(&a.1));
                todo.extend(two);
                continue;
            }
            for (corners, at) in &self.triangles[room.first..room.last] {
                let shares = nearest(*at, point);
                let far = apart(mixed(*at, shares), point);
                if far < least {
                    (least, best) = (far, Some((*corners, shares)));
                }
            }
        }
        best
    }
}
