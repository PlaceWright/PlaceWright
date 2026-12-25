//! What a search found: the points to walk to, and what to look at to know that the way
//! between them is still open.

use std::rc::Rc;

/// How a search ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is a way.
    Found,
    /// There is none, or it is too far to find.
    None,
}

/// What to do to get to a waypoint from the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Walk, swim or climb.
    Walk,
    /// Jump, or let oneself fall.
    Jump,
    /// What the game does at one of its own links.
    Custom,
}

/// One point to walk to.
#[derive(Clone, Debug, PartialEq)]
pub struct Waypoint {
    /// Where, on the ground.
    pub position: [f32; 3],
    /// How to get there.
    pub action: Action,
    /// The label of the floor, or of what leads there.
    pub label: Rc<str>,
}

/// The way from one waypoint to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leg {
    /// The cells it crosses and the height in each.
    pub(crate) cells: Vec<([i32; 2], f32)>,
    /// Whether it is a jump from the first to the last.
    pub(crate) jumps: bool,
}

impl Leg {
    /// Whether something between two corners along the ground can be in its way, for an
    /// agent of a radius.
    pub fn is_near(&self, low: [f32; 2], high: [f32; 2], radius: f32) -> bool {
        // A cell's own width, and what a jump is looked at around it.
        let by = radius + 1.5;
        self.cells.iter().any(|(cell, _)| {
            (0..2).all(|n| {
                let at = cell[n] as f32 + 0.5;
                at + by >= low[n] && at - by <= high[n]
            })
        }) || self.jumps && self.spans(low, high, by)
    }

    fn spans(&self, low: [f32; 2], high: [f32; 2], by: f32) -> bool {
        let (Some((from, _)), Some((to, _))) = (self.cells.first(), self.cells.last()) else {
            return false;
        };
        (0..2).all(|n| {
            let ends = [from[n].min(to[n]) as f32, from[n].max(to[n]) as f32 + 1.0];
            ends[1] + by >= low[n] && ends[0] - by <= high[n]
        })
    }
}

/// A way that was found, or that none was.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Whether there is a way.
    pub outcome: Outcome,
    /// The points, from the start to the end. Empty if there is no way.
    pub points: Vec<Waypoint>,
    /// The way to each point after the first from the one before it.
    pub legs: Vec<Leg>,
}

impl Found {
    /// That there is no way.
    pub fn nothing() -> Found {
        Found {
            outcome: Outcome::None,
            points: Vec::new(),
            legs: Vec::new(),
        }
    }

    /// Ends the path where it has gone so far, in studs. Whether it was longer.
    pub fn cut(&mut self, far: f32) -> bool {
        let mut gone = 0.0;
        for n in 1..self.points.len() {
            let [a, b] = [n - 1, n].map(|n| self.points[n].position);
            let long = (0..3).map(|k| (b[k] - a[k]).powi(2)).sum::<f32>().sqrt();
            gone += long;
            if gone > far {
                self.points.truncate(n);
                self.legs.truncate(n - 1);
                return true;
            }
        }
        false
    }
}
