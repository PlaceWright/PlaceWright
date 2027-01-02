//! The arithmetic of a chain: turning its joints so that its end reaches a goal.
//!
//! All of it is in one space, that of the part the chain hangs from, so that it is as
//! exact far from the world's origin as near it. Joints turn and never move, so every
//! bone keeps its length.

use placewright_core::value::vector::{add, along, angle_about, direction, dot, length, sub};
use placewright_core::value::CFrame;

use super::limit::Limit;

type Vector = [f32; 3];

/// How near to its goal an end is near enough, in studs.
const NEAR: f32 = 1e-3;

/// The most times a chain is gone over, from its end to its start and back.
const ROUNDS: usize = 10;

/// The most times a look is shared out over a chain with limits.
const LOOKS: usize = 32;

/// One joint of a chain and what it carries.
#[derive(Clone, Copy, Debug)]
pub(super) struct Node {
    /// Where the joint is, turned as what it carries is.
    pub(super) frame: CFrame,
    /// The joint at no `Transform`, seen from the joint before, or from what the chain
    /// hangs from.
    pub(super) seat: CFrame,
    pub(super) limit: Option<Limit>,
}

/// What the end of a chain is to do.
#[derive(Clone, Copy, Debug)]
pub(super) enum Goal {
    /// The last joint is to be at a frame.
    Frame(CFrame),
    /// The last joint is to be at a point, turned on the one before as it is now.
    Place(Vector),
    /// The tip of a chain of one joint is to be at a point.
    Point(Vector),
    /// The tip is to look at a point.
    Look(Vector),
}

/// What is asked of a chain.
#[derive(Clone, Copy, Debug)]
pub(super) struct Task {
    pub(super) goal: Goal,
    /// What is to reach the goal, seen from the last joint.
    pub(super) tip: CFrame,
    /// Where the chain is to bend towards.
    pub(super) pole: Option<Vector>,
}

/// A direction across an axis, if there is one.
fn across(v: Vector, axis: Vector) -> Option<Vector> {
    let flat = along(v, axis, -dot(v, axis));
    (length(flat) > 1e-4 * length(v)).then(|| direction(flat))?
}

/// The shortest turn from one direction to another; none if either has no length.
fn arc(from: Vector, to: Vector) -> CFrame {
    match (direction(from), direction(to)) {
        (Some(from), Some(to)) => CFrame::between_directions(from, to),
        _ => CFrame::IDENTITY,
    }
}

/// A chain that is being solved.
pub(super) struct Solver<'a> {
    nodes: &'a mut [Node],
    task: Task,
}

/// Turns the joints of a chain for a task. A goal out of reach has the chain point at it.
pub(super) fn solve(nodes: &mut [Node], task: Task) {
    let Some(last) = nodes.len().checked_sub(1) else {
        return;
    };
    let mut solver = Solver { nodes, task };
    let is_limited = solver.nodes.iter().any(|node| node.limit.is_some());
    match task.goal {
        Goal::Look(at) => solver.look(at, is_limited),
        // What the last joint carries goes as the joint before has it, and alone it turns
        // itself.
        Goal::Place(at) | Goal::Point(at) => solver.reach(last.max(1), at, is_limited),
        Goal::Frame(goal) => {
            if last > 0 {
                solver.reach(last, goal.position, is_limited);
            }
            solver.nodes[last].frame.rotation = goal.rotation;
        }
    }
    if is_limited {
        solver.hold(last);
    }
}

impl Solver<'_> {
    fn at(&self, index: usize) -> Vector {
        self.nodes[index].frame.position
    }

    fn tip(&self) -> CFrame {
        self.nodes[self.nodes.len() - 1].frame * self.task.tip
    }

    /// The end of the last of so many bones: the joint there, or past the last one the tip.
    fn end(&self, bones: usize) -> Vector {
        match self.task.goal {
            Goal::Frame(_) | Goal::Place(_) => self.at(bones),
            _ => self.tip().position,
        }
    }

    /// Turns a joint and all it carries about where it is.
    fn turn(&mut self, index: usize, turn: &CFrame) {
        let about = self.at(index);
        for node in &mut self.nodes[index..] {
            let arm = turn.vector_to_world(sub(node.frame.position, about));
            let position = add(about, arm);
            node.frame = CFrame {
                position,
                ..*turn * node.frame
            };
        }
        // What turns many times is kept a rotation.
        for node in &mut self.nodes[index..] {
            node.frame = node.frame.kept_rigid();
        }
    }

    /// The joint at no `Transform`, as the joints before it are now.
    fn seat(&self, index: usize) -> CFrame {
        match index.checked_sub(1) {
            Some(before) => self.nodes[before].frame * self.nodes[index].seat,
            None => self.nodes[index].seat,
        }
    }

    /// The turn that brings a joint back to where its limits let it be, if it is past them.
    fn past(&self, index: usize) -> Option<CFrame> {
        let limit = self.nodes[index].limit?;
        let seat = self.seat(index).with_position([0.0; 3]);
        let own = self.nodes[index].frame.with_position([0.0; 3]);
        let now = seat.inverse() * own;
        let kept = limit.keep(&now);
        (now.angle_to(&kept) >= 1e-5).then(|| seat * kept * own.inverse())
    }

    /// Turns a joint and all it carries back to where its limits let it be.
    fn hold(&mut self, index: usize) {
        if let Some(back) = self.past(index) {
            self.turn(index, &back);
        }
    }

    /// Brings the end of so many bones to a point: from the end to the start and back in
    /// turn, which is the FABRIK method, each bone turned by the shortest way each time. So
    /// a joint bends to the side it is on, and a chain in one line with its goal stays in
    /// it. With limits the whole chain is turned to face the point first.
    fn reach(&mut self, bones: usize, to: Vector, is_limited: bool) {
        // What the last bone carries past its end goes with it as it was.
        let holder = self.nodes[bones - 1].frame.inverse();
        let carried: Vec<CFrame> = (self.nodes[bones..].iter())
            .map(|node| holder * node.frame)
            .collect();
        let start = self.at(0);
        if is_limited {
            self.bend_a_little(bones);
            let turn = arc(sub(self.end(bones), start), sub(to, start));
            self.turn(0, &turn);
        }
        // Each bone, as the joint it turns about sees it.
        let arms: Vec<Vector> = (0..bones)
            .map(|index| {
                let end = if index + 1 == bones {
                    self.end(bones)
                } else {
                    self.at(index + 1)
                };
                self.nodes[index].frame.point_to_object(end)
            })
            .collect();
        let mut points: Vec<Vector> = (0..bones).map(|index| self.at(index)).collect();
        points.push(self.end(bones));
        for _ in 0..ROUNDS {
            points[bones] = to;
            for index in (0..bones).rev() {
                self.face(index, arms[index], points[index], points[index + 1]);
                if is_limited {
                    self.hold_from(index, bones);
                }
                let arm = self.nodes[index].frame.vector_to_world(arms[index]);
                points[index] = sub(points[index + 1], arm);
            }
            points[0] = start;
            for index in 0..bones {
                self.face(index, arms[index], points[index], points[index + 1]);
                if is_limited {
                    self.hold_alone(index);
                }
                let arm = self.nodes[index].frame.vector_to_world(arms[index]);
                points[index + 1] = add(points[index], arm);
            }
            if length(sub(points[bones], to)) <= NEAR {
                break;
            }
        }
        for (node, point) in self.nodes.iter_mut().zip(&points).take(bones) {
            node.frame.position = *point;
            node.frame = node.frame.kept_rigid();
        }
        let holder = self.nodes[bones - 1].frame;
        for (node, carried) in self.nodes[bones..].iter_mut().zip(carried) {
            node.frame = holder * carried;
        }
        self.face_pole(bones);
        if is_limited {
            // Once more, a joint at a time from the last, for what the limits left.
            for index in (0..bones).rev() {
                let at = self.at(index);
                let turn = arc(sub(self.end(bones), at), sub(to, at));
                self.turn(index, &turn);
                self.hold(index);
            }
        }
    }

    /// Bends a chain that is in one line, which would stay so, to where its limits let it.
    fn bend_a_little(&mut self, bones: usize) {
        let (start, end) = (self.at(0), self.end(bones));
        let is_straight = (1..bones).all(|index| {
            let arm = sub(self.at(index), start);
            direction(sub(end, start))
                .map(|line| (along(arm, line, -dot(arm, line)), length(arm)))
                .is_none_or(|(off, whole)| length(off) < 1e-3 * whole)
        });
        if !is_straight {
            return;
        }
        for index in 1..bones {
            let Some(limit) = self.nodes[index].limit else {
                continue;
            };
            let seat = self.seat(index).with_position([0.0; 3]);
            let own = self.nodes[index].frame.with_position([0.0; 3]);
            let bent = limit.bent(&(seat.inverse() * own));
            self.turn(index, &(seat * bent * own.inverse()));
        }
    }

    /// Turns a bone by the shortest way to point from one place to another.
    fn face(&mut self, index: usize, arm: Vector, from: Vector, to: Vector) {
        let frame = &mut self.nodes[index].frame;
        let turn = arc(frame.vector_to_world(arm), sub(to, from));
        *frame = CFrame {
            position: [0.0; 3],
            ..turn * *frame
        }
        .kept_rigid();
    }

    /// The turn of the part after a joint that the joint after it lets it have, if that says.
    /// Of the last bone that is how the goal has what it carries.
    fn hold_from(&mut self, index: usize, bones: usize) {
        let Some(Node {
            frame,
            seat,
            limit: Some(limit),
        }) = self.nodes.get(index + 1).copied()
        else {
            return;
        };
        let after = match self.task.goal {
            Goal::Frame(goal) if index + 1 == bones => goal,
            _ if index + 1 == bones => return,
            _ => frame,
        };
        let only_turned = |frame: CFrame| frame.with_position([0.0; 3]);
        let (after, seat) = (only_turned(after), only_turned(seat));
        let now = only_turned(self.nodes[index].frame);
        let kept = limit.keep(&((now * seat).inverse() * after));
        self.nodes[index].frame = after * (seat * kept).inverse();
    }

    /// Turns a joint back to where its limits let it be, and nothing after it.
    fn hold_alone(&mut self, index: usize) {
        if let Some(back) = self.past(index) {
            let frame = &mut self.nodes[index].frame;
            *frame = back * frame.with_position([0.0; 3]);
        }
    }

    /// Turns the whole chain about the line between its ends until it bends to the pole.
    fn face_pole(&mut self, bones: usize) {
        let Some(pole) = self.task.pole else {
            return;
        };
        let start = self.at(0);
        let Some(axis) = direction(sub(self.end(bones), start)) else {
            return;
        };
        let off = |index: usize| {
            let arm = sub(self.at(index), start);
            along(arm, axis, -dot(arm, axis))
        };
        let furthest = (1..bones)
            .map(off)
            .max_by(|a, b| length(*a).total_cmp(&length(*b)));
        let Some(bend) = furthest.filter(|bend| length(*bend) > NEAR) else {
            return;
        };
        let Some(wanted) = across(sub(pole, start), axis) else {
            return;
        };
        let angle = angle_about(axis, bend, wanted);
        self.turn(0, &CFrame::from_axis_angle(axis, f64::from(angle)));
    }

    /// Turns every joint by an equal share until the tip looks at a point.
    fn look(&mut self, at: Vector, is_limited: bool) {
        let count = self.nodes.len();
        for index in 0..count {
            self.hold(index);
        }
        for round in 0..LOOKS {
            let tip = self.tip();
            let off = arc(tip.look_vector(), sub(at, tip.position))
                .to_axis_angle()
                .1;
            if round > 0 && off < 1e-5 {
                break;
            }
            // Once shared out, what is left is for the last joint, unless it may not.
            let first = if round == 0 || is_limited {
                0
            } else {
                count - 1
            };
            for index in first..count {
                let tip = self.tip();
                let turn = arc(tip.look_vector(), sub(at, tip.position));
                let (axis, angle) = turn.to_axis_angle();
                let share = angle / (count - index) as f64;
                self.turn(index, &CFrame::from_axis_angle(axis, share));
                self.hold(index);
            }
        }
    }
}
