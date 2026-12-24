//! Makes points to walk to of the nodes a search found: the way is pulled straight where
//! that costs no more, and points are set along it.

use std::rc::Rc;

use crate::found::{Action, Found, Leg, Outcome, Waypoint};
use crate::graph::{centre, WAYS};
use crate::search::{At, How, Search, Stop, With};
use crate::{CLIMB, JUMP};

/// How near to the end of a straight way no point is set before it, in studs.
const NEAR_END: f32 = 0.5;

/// The nearest together points are set, in studs.
const CLOSEST: f32 = 0.25;

/// A straight way: what it costs, and each node it crosses with the share of the way at
/// which it comes to it.
struct Line {
    cost: f32,
    nodes: Vec<(f32, At)>,
}

/// The points and legs so far.
#[derive(Default)]
struct Path {
    points: Vec<Waypoint>,
    legs: Vec<Leg>,
}

impl Path {
    fn add(&mut self, position: [f32; 3], action: Action, label: Rc<str>, leg: Leg) {
        self.points.push(Waypoint {
            position,
            action,
            label,
        });
        self.legs.push(leg);
    }
}

impl Search {
    /// The way to the goal, which the search has come to.
    pub(crate) fn found(&mut self, with: &mut With<'_>, goal: At) -> Found {
        let stops = self.way_to(goal);
        let mut path = Path::default();
        let first = stops[0].at;
        path.points.push(Waypoint {
            position: self.position(&stops, 0),
            action: Action::Walk,
            label: self.label(with, first),
        });
        let mut at = 0;
        while at + 1 < stops.len() {
            let how = stops[at + 1].how;
            if how != How::Walked {
                self.lead(&mut path, &stops, at, how);
                at += 1;
                continue;
            }
            let run = stops[at + 1..].iter();
            let last = at + run.take_while(|stop| stop.how == How::Walked).count();
            while at < last {
                at = self.straight(with, &mut path, &stops, at, last);
            }
        }
        if stops.len() == 1 {
            let label = self.label(with, first);
            let leg = self.leg(&[first]);
            let goal = self.request.goal;
            let position = [goal[0], self.height(first), goal[2]];
            path.add(position, Action::Walk, label, leg);
        }
        Found {
            outcome: Outcome::Found,
            points: path.points,
            legs: path.legs,
        }
    }

    /// Where a stop is walked to: the middle of its cell, but for the two ends.
    fn position(&self, stops: &[Stop], n: usize) -> [f32; 3] {
        let at = stops[n].at;
        let cell = self.cell(at);
        let mut middle = centre(cell);
        let holds = |point: [f32; 3]| [0, 2].map(|n| point[n].floor() as i32) == cell;
        let (start, goal) = (self.request.start, self.request.goal);
        if n == 0 {
            middle = [start[0], start[2]];
        } else if n + 1 == stops.len() && holds(goal) {
            middle = [goal[0], goal[2]];
        }
        [middle[0], self.height(at), middle[1]]
    }

    fn label(&self, with: &With<'_>, at: At) -> Rc<str> {
        let area = self.places[at.place()].graph.floor(at.node()).area;
        self.request.costs.label(with.world.areas.get(area))
    }

    fn leg(&self, nodes: &[At]) -> Leg {
        Leg {
            cells: nodes
                .iter()
                .map(|at| (self.cell(*at), self.height(*at)))
                .collect(),
            jumps: false,
        }
    }

    /// Adds a jump, a climb or one of the game's own links.
    fn lead(&self, path: &mut Path, stops: &[Stop], at: usize, how: How) {
        let ends = [stops[at].at, stops[at + 1].at];
        let position = self.position(stops, at + 1);
        let mut leg = self.leg(&ends);
        match how {
            How::Jumped | How::Walked => {
                leg.jumps = true;
                path.add(position, Action::Jump, JUMP.into(), leg);
            }
            How::Linked(link) => {
                let label = Rc::clone(&self.request.links[link as usize].label);
                path.add(position, Action::Custom, label, leg);
            }
            How::Climbed(climb) => {
                let [x, z] = self.request.climbs[climb as usize].middle;
                let (from, to) = (self.height(ends[0]), position[1]);
                let label: Rc<str> = CLIMB.into();
                let long = (to - from).abs();
                for up in self.along(long) {
                    let y = from + (to - from).signum() * up;
                    path.add([x, y, z], Action::Walk, label.clone(), Leg::default());
                }
                path.add([x, to, z], Action::Walk, label.clone(), Leg::default());
                path.add(position, Action::Walk, label, leg);
            }
        }
    }

    /// Where points are set on a way so long.
    fn along(&self, long: f32) -> impl Iterator<Item = f32> {
        let spacing = self.request.spacing.max(CLOSEST);
        (1..)
            .map(move |n| n as f32 * spacing)
            .take_while(move |far| *far < long - NEAR_END)
    }

    /// Goes from one stop as far straight on as costs no more than the way that was
    /// found, and gives where that is.
    fn straight(
        &mut self,
        with: &mut With<'_>,
        path: &mut Path,
        stops: &[Stop],
        from: usize,
        last: usize,
    ) -> usize {
        let mut best = from + 1;
        let mut line = Line {
            cost: 0.0,
            nodes: vec![(0.0, stops[from].at), (0.5, stops[best].at)],
        };
        // Twice as far each time, and then half as much more or less.
        let mut more = 1;
        let mut growing = true;
        while more > 0 {
            let to = (best + more).min(last);
            let reached = (to > best)
                .then(|| self.line(with, stops[from].at, stops[to].at))
                .flatten()
                .filter(|line| {
                    let cost = stops[to].cost - stops[from].cost;
                    line.cost <= cost * 1.0005 + 0.01
                });
            match reached {
                Some(reached) => {
                    (best, line) = (to, reached);
                    more = if growing { more * 2 } else { more / 2 };
                }
                None => {
                    growing = false;
                    more /= 2;
                }
            }
        }
        let ends = [from, best].map(|n| self.position(stops, n));
        let long = (ends[1][0] - ends[0][0]).hypot(ends[1][2] - ends[0][2]);
        let mut next = 0;
        let mut set = |to: f32, line: &Line, search: &Search| {
            let mut nodes = Vec::new();
            while next < line.nodes.len() && line.nodes[next].0 <= to {
                nodes.push(line.nodes[next].1);
                next += 1;
            }
            // The next leg begins in the cell this one ends in.
            next = next.saturating_sub(1);
            (nodes.last().copied(), search.leg(&nodes))
        };
        for far in self.along(long) {
            let share = far / long;
            let (at, leg) = set(share, &line, self);
            let at = at.unwrap_or(stops[from].at);
            let place = |n: usize| ends[0][n] + (ends[1][n] - ends[0][n]) * share;
            let position = [place(0), self.height(at), place(2)];
            path.add(position, Action::Walk, self.label(with, at), leg);
        }
        let (_, leg) = set(1.0, &line, self);
        let label = self.label(with, stops[best].at);
        path.add(ends[1], Action::Walk, label, leg);
        best
    }

    /// The straight way between the middles of two cells; none if it cannot be walked.
    fn line(&mut self, with: &mut With<'_>, from: At, to: At) -> Option<Line> {
        let (start, end) = (self.cell(from), self.cell(to));
        let way = [end[0] - start[0], end[1] - start[1]];
        let count = way.map(|n| i64::from(n.abs()));
        let step = way.map(i32::signum);
        let long = (way[0] as f32).hypot(way[1] as f32);
        let mut gone = [0i64; 2];
        let mut at = from;
        let mut line = Line {
            cost: 0.0,
            nodes: vec![(0.0, from)],
        };
        let mut since = 0.0;
        while gone != count {
            // Which side of the cell the line leaves by: the one it comes to first.
            let first = (1 + 2 * gone[0]) * count[1] - (1 + 2 * gone[1]) * count[0];
            let (x, z) = (first <= 0 && count[0] > 0, first >= 0 && count[1] > 0);
            let axis = usize::from(!x);
            let share = (2 * gone[axis] + 1) as f32 / (2 * count[axis]) as f32;
            let taken = [i32::from(x) * step[0], i32::from(z) * step[1]];
            gone = [gone[0] + i64::from(x), gone[1] + i64::from(z)];
            line.cost += (share - since) * long * self.cost_of(with.world, at);
            since = share;
            let way = WAYS.iter().position(|way| *way == taken)?;
            at = self.walked(with, at, way)?;
            if !self.cost_of(with.world, at).is_finite() {
                return None;
            }
            line.nodes.push((share, at));
        }
        line.cost += (1.0 - since) * long * self.cost_of(with.world, at);
        (at == to).then_some(line)
    }
}
