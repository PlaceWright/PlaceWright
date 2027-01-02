//! The arithmetic of a chain: turning its joints so that its end reaches a goal.
//!
//! All of it is in one space, that of the part the chain hangs from, so that it is as
//! exact far from the world's origin as near it. Joints turn and never move, so every
//! bone keeps its length.

use placewright_core::value::vector::{
    add, along, angle_about, cross, direction, dot, length, scale, sub,
};
use placewright_core::value::CFrame;

use super::limit::Limit;

type Vector = [f32; 3];

/// How near to its goal an end is near enough, in studs.
const NEAR: f32 = 1e-4;

/// The most times a chain of many joints is gone over.
const ROUNDS: usize = 32;

/// The most times a chain with limits is, which comes near more slowly.
const LIMITED_ROUNDS: usize = 48;

/// Which way a bend goes that nothing else says, as what the chain hangs from sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Limb {
    /// The knee goes forwards.
    Leg,
    /// The elbow goes backwards.
    Arm,
    Other,
}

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
    /// The tip is to be at a point, turned as it will.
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
    pub(super) limb: Limb,
    /// How much a limb's own way to bend counts against the way it is bent, 0 to 1.
    pub(super) weight: f32,
}

/// A direction across an axis, if there is one.
fn across(v: Vector, axis: Vector) -> Option<Vector> {
    let flat = along(v, axis, -dot(v, axis));
    (length(flat) > 1e-4 * length(v)).then(|| direction(flat))?
}

/// Some direction across an axis: the first of these that is across it.
fn some_across(axis: Vector, tries: &[Vector]) -> Vector {
    let whole = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]];
    let found = tries.iter().chain(&whole).find_map(|one| {
        let flat = across(*one, axis)?;
        (dot(flat, *one).abs() > 0.05 * length(*one)).then_some(flat)
    });
    found.unwrap_or([0.0, 1.0, 0.0])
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
        Goal::Point(at) => {
            let bones = last.max(1);
            solver.reach(bones, at, is_limited);
        }
        Goal::Frame(goal) => {
            let mut at = goal.position;
            let tip = goal.point_to_world(task.tip.position);
            for _ in 0..4 {
                if last > 0 {
                    solver.reach(last, at, is_limited);
                }
                let own = &mut solver.nodes[last].frame;
                own.rotation = goal.rotation;
                if !solver.hold(last) {
                    break;
                }
                // It may not turn as it should: its tip at least is to be where it should.
                let turned = CFrame {
                    position: [0.0; 3],
                    ..solver.nodes[last].frame
                };
                let next = sub(tip, turned.point_to_world(task.tip.position));
                if length(sub(next, at)) < NEAR {
                    break;
                }
                at = next;
            }
        }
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
            Goal::Frame(_) => self.at(bones),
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

    /// Turns a joint back to where its limits let it be. Says whether it was past them.
    fn hold(&mut self, index: usize) -> bool {
        let Some(limit) = self.nodes[index].limit else {
            return false;
        };
        let seat = self.seat(index);
        let now = CFrame {
            position: [0.0; 3],
            ..seat.inverse() * self.nodes[index].frame
        };
        let kept = limit.keep(&now);
        if now.angle_to(&kept) < 1e-5 {
            return false;
        }
        let seat = CFrame {
            position: [0.0; 3],
            ..seat
        };
        let own = CFrame {
            position: [0.0; 3],
            ..self.nodes[index].frame
        };
        let back = seat * kept * own.inverse();
        self.turn(index, &back);
        true
    }

    /// Brings the end of so many bones to a point.
    fn reach(&mut self, bones: usize, to: Vector, is_limited: bool) {
        if is_limited {
            self.reach_within(bones, to);
            return;
        }
        let mut points: Vec<Vector> = (0..bones).map(|index| self.at(index)).collect();
        points.push(self.end(bones));
        let was = points.clone();
        match bones {
            1 => {}
            2 => self.bend_two(&mut points, to),
            _ => self.bend_many(&mut points, to),
        }
        if bones == 1 {
            let bone = length(sub(was[1], was[0]));
            if let Some(way) = direction(sub(to, was[0])) {
                points[1] = along(was[0], way, bone);
            }
        }
        self.fit(&was, &points);
        self.face_pole(bones);
    }

    /// Turns each bone from where it was to where it is to be, by the shortest way.
    fn fit(&mut self, was: &[Vector], now: &[Vector]) {
        let bones = was.len() - 1;
        // What the last bone carries past its end goes with it as it was.
        let carried = self.nodes[bones - 1].frame.inverse();
        for index in 0..bones {
            let turn = arc(
                sub(was[index + 1], was[index]),
                sub(now[index + 1], now[index]),
            );
            let node = &mut self.nodes[index].frame;
            *node = CFrame {
                position: now[index],
                ..turn * *node
            };
        }
        let holder = self.nodes[bones - 1].frame;
        for node in &mut self.nodes[bones..] {
            node.frame = holder * (carried * node.frame);
        }
    }

    /// The way a chain bends from the line between its ends that no limb or script says.
    fn back(&self) -> Vector {
        match self.task.limb {
            Limb::Leg => [0.0, 0.35, -1.0],
            Limb::Arm => [0.0, -0.3, 1.0],
            Limb::Other => [0.0, 0.0, 1.0],
        }
    }

    /// Where the joint between two bones goes: on the circle that both reach, on the side
    /// that it is now, as seen from the first. A knee goes forwards.
    fn bend_two(&self, points: &mut [Vector], to: Vector) {
        let [start, middle, end] = [points[0], points[1], points[2]];
        let (upper, lower) = (sub(middle, start), sub(end, middle));
        let (a, b) = (length(upper), length(lower));
        let whole = sub(to, start);
        let now = sub(end, start);
        let axis = direction(whole)
            .or(direction(now))
            .unwrap_or([0.0, -1.0, 0.0]);
        let far = length(whole).clamp((a - b).abs(), a + b).max(1e-6);
        let on = ((a * a - b * b + far * far) / (2.0 * far)).clamp(-a, a);
        let off = (a * a - on * on).max(0.0).sqrt();

        let hint = some_across(axis, &[self.back()]);
        let side = if self.task.limb == Limb::Leg {
            // How it is bent now, carried along as the line between its ends turns.
            let bent = direction(now)
                .and_then(|line| {
                    let flat = along(upper, line, -dot(upper, line));
                    (length(flat) > 0.01 * a).then_some((line, flat))
                })
                .map(|(line, flat)| arc(line, axis).vector_to_world(flat))
                .and_then(direction);
            let share = self.task.weight;
            let mixed = bent.map(|bent| add(scale(bent, 1.0 - share), scale(hint, share)));
            mixed.and_then(|mixed| across(mixed, axis)).unwrap_or(hint)
        } else {
            across(upper, axis).unwrap_or(hint)
        };
        points[1] = add(along(start, axis, on), scale(side, off));
        points[2] = along(start, axis, far);
    }

    /// Brings the last of many points to another, each as far from the next as it was:
    /// forwards and backwards along them in turn, which is the FABRIK method.
    fn bend_many(&self, points: &mut [Vector], to: Vector) {
        let start = points[0];
        let bones: Vec<f32> = points
            .windows(2)
            .map(|two| length(sub(two[1], two[0])))
            .collect();
        let whole = sub(to, start);
        if length(whole) >= bones.iter().sum() {
            let Some(way) = direction(whole) else {
                return;
            };
            for (index, bone) in bones.iter().enumerate() {
                points[index + 1] = along(points[index], way, *bone);
            }
            return;
        }
        // Points in one line with the goal would stay in it.
        let axis = direction(whole)
            .or_else(|| direction(sub(points[points.len() - 1], start)))
            .unwrap_or([0.0, 1.0, 0.0]);
        let is_straight = points.iter().zip(&bones).all(|(point, bone)| {
            across(sub(*point, start), axis)
                .is_none_or(|flat| dot(flat, sub(*point, start)) < 0.01 * bone)
        });
        if is_straight {
            let pole = self.task.pole.map(|pole| sub(pole, start));
            let tries: Vec<Vector> = pole.into_iter().chain([self.back()]).collect();
            let side = some_across(axis, &tries);
            let last = points.len() - 1;
            for (index, point) in points.iter_mut().enumerate().take(last).skip(1) {
                *point = along(*point, side, bones[index] * 0.2);
            }
        }
        // `from` at so far from `next`, the way `point` is.
        let drawn = |next: Vector, point: Vector, bone: f32| {
            let way = direction(sub(point, next)).unwrap_or(axis);
            along(next, way, bone)
        };
        let last = points.len() - 1;
        for _ in 0..ROUNDS {
            points[last] = to;
            for index in (0..last).rev() {
                points[index] = drawn(points[index + 1], points[index], bones[index]);
            }
            points[0] = start;
            for index in 1..=last {
                points[index] = drawn(points[index - 1], points[index], bones[index - 1]);
            }
            if length(sub(points[last], to)) < NEAR {
                break;
            }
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

    /// Brings the end of so many bones near a point, with no joint past its limits.
    fn reach_within(&mut self, bones: usize, to: Vector) {
        if bones == 2
            && self.nodes[1]
                .limit
                .is_some_and(|limit| limit.axle().is_some())
        {
            for index in 0..bones {
                self.hold(index);
            }
            self.fold(to);
            let start = self.at(0);
            let turn = arc(sub(self.end(bones), start), sub(to, start));
            self.turn(0, &turn);
        } else {
            self.reach(bones, to, false);
            for index in 1..bones {
                self.hold(index);
            }
        }
        self.face_pole(bones);
        self.hold(0);
        let mut before = f32::INFINITY;
        for round in 0..LIMITED_ROUNDS {
            let off = length(sub(self.end(bones), to));
            // It is there, or comes no nearer.
            if off < NEAR || (round > 8 && off > before * 0.999) {
                break;
            }
            before = off;
            for index in (0..bones).rev() {
                let at = self.at(index);
                let turn = arc(sub(self.end(bones), at), sub(to, at));
                self.turn(index, &turn);
                self.hold(index);
            }
        }
    }

    /// Turns the second of two joints about the axis it may bend about until the end is as
    /// far from the first as a point is, or as near to that as its limits let it.
    fn fold(&mut self, to: Vector) {
        let Some(axle) = self.nodes[1].limit.and_then(|limit| limit.axle()) else {
            return;
        };
        let axle = self.seat(1).vector_to_world(axle);
        let arm = sub(self.at(1), self.at(0));
        let bone = sub(self.end(2), self.at(1));
        let goal = length(sub(to, self.at(0)));
        let flat = |v: Vector| along(v, axle, -dot(v, axle));
        // How far the end is from the start goes by `a cos + b sin` of the turn.
        let a = dot(flat(arm), flat(bone));
        let b = dot(arm, cross(axle, bone));
        let most = a.hypot(b);
        if most < 1e-6 {
            return;
        }
        let along_axle = dot(arm, axle) * dot(bone, axle);
        let wanted = (goal * goal - dot(arm, arm) - dot(bone, bone)) / 2.0 - along_axle;
        let middle = b.atan2(a);
        let half = (wanted / most).clamp(-1.0, 1.0).acos();
        let way = if self.task.limb == Limb::Leg {
            -1.0
        } else {
            1.0
        };
        let held = self.nodes[1].frame;
        let rest: Vec<CFrame> = self.nodes[1..].iter().map(|node| node.frame).collect();
        let mut best: Option<(f32, f32, CFrame)> = None;
        for turn in [middle + way * half, middle - way * half] {
            let turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI;
            self.turn(1, &CFrame::from_axis_angle(axle, f64::from(turn)));
            self.hold(1);
            let off = (length(sub(self.end(2), self.at(0))) - goal).abs();
            let (now, before) = (self.nodes[1].frame, held);
            let moved = now.angle_to(&before) as f32;
            let is_better = best.is_none_or(|(least, by, _)| {
                off < least - 1e-3 || (off < least + 1e-3 && moved < by - 1e-3)
            });
            if is_better {
                best = Some((off, moved, now * before.inverse()));
            }
            for (node, frame) in self.nodes[1..].iter_mut().zip(&rest) {
                node.frame = *frame;
            }
        }
        if let Some((_, _, turn)) = best {
            let turn = CFrame {
                position: [0.0; 3],
                ..turn
            };
            self.turn(1, &turn);
        }
    }

    /// Turns every joint by an equal share until the tip looks at a point.
    fn look(&mut self, at: Vector, is_limited: bool) {
        let count = self.nodes.len();
        for index in 0..count {
            self.hold(index);
        }
        for round in 0..ROUNDS {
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
