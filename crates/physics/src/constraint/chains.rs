//! The pulls that hold ropes, rods and ball sockets together, worked out all at once.
//!
//! The engine settles joints one after another, a few times in each step, so the first
//! link of a long chain never feels the weight at its end and the chain comes apart.
//! Here every pull in a chain is an unknown of one set of equations: after the step no
//! joint's ends are to move apart. The answer is given to the engine as forces, and its
//! own joints then have only what is left to do: contacts, motors and limits.

use std::collections::{BTreeMap, VecDeque};

use rapier3d::math::{AngularInertia, Vector};
use rapier3d::prelude::{GenericJoint, JointAxesMask, RigidBody, RigidBodyHandle, RigidBodySet};

/// How fast, in studs a second, the ends of a slack rope may part past what it allows
/// before it is taken up.
const PARTING: f32 = 1.0e-3;

/// How far past a rope's length, in studs, the engine's own limit stands. Two that both
/// held the rope would work against each other; the engine's is for what is left alone
/// here.
pub(crate) const BEYOND: f32 = 0.5;

/// How far short of its length, in studs, a rope may be and still be counted as taut.
const NEARLY_TAUT: f32 = 0.005;

/// The most a length may turn in a step, in radians, and still keep all its speed.
const SMALL_TURN: f32 = 0.05;

/// The shortest a length may be, in studs, and still have a direction.
const SHORTEST: f32 = 1.0e-3;

/// How many times slack ropes are left out and the rest worked out again.
const MOST_ROUNDS: usize = 16;

/// The most numbers one chain's equations may take. One tangled worse is left to the
/// engine.
const MOST_NUMBERS: usize = 1 << 18;

/// What is added to each equation's own share, so that joints that say the same thing
/// twice still have an answer.
const EASE: f64 = 1.0e-9;

/// A body's name in the engine, in an order that does not change.
type Key = (u32, u32);

/// A moving body with joints on it.
struct Held {
    handle: RigidBodyHandle,
    /// One over its mass.
    lightness: f32,
    /// What it turns by for a turning blow.
    yields: AngularInertia,
    /// How it moves with nothing holding it, straight and turning.
    free: [Vector; 2],
}

/// One direction two bodies may not part along.
struct Row {
    /// Which of the moving bodies are its ends; `None` for one that stands still.
    bodies: [Option<usize>; 2],
    way: Vector,
    /// From each body's centre of mass to where it is held.
    arms: [Vector; 2],
    /// How a pull of one on it moves each: straight and turning.
    moved: [[Vector; 2]; 2],
    /// How fast they part along it with nothing holding them.
    free: f32,
    /// How far they have come apart along it.
    apart: f32,
    /// How fast they part along it because it turns, by the end of the step.
    swing: f32,
    /// Whether it only ever pulls.
    slackens: bool,
}

impl Row {
    /// How fast its ends are to part after the step, or how far they are to go.
    fn wanted(&self, time: Time) -> f32 {
        match time {
            Time::Before { .. } => -self.swing,
            Time::Apart => -self.apart,
            Time::After => 0.0,
        }
    }
}

/// A force and a turn about the centre of mass, for one body.
pub(crate) type Pull = (RigidBodyHandle, Vector, Vector);

/// What the rows are worked out for.
#[derive(Clone, Copy)]
enum Time {
    /// The step to come, `dt` seconds long: no joint's ends are to be parting after it.
    Before { gravity: Vector, dt: f32 },
    /// Where the step left the bodies: no joint is to be apart. The bodies are moved
    /// without being given any speed, which would go on moving them.
    Apart,
    /// How the step left them moving: no joint's ends are to be parting.
    After,
}

impl Time {
    /// How long the pulls work for. After the step they are blows.
    fn span(self) -> f32 {
        match self {
            Time::Before { dt, .. } => dt,
            Time::Apart | Time::After => 1.0,
        }
    }
}

/// The forces the joints pull their bodies with in the next step, `dt` seconds long.
/// `bodies` already have the step's other forces.
pub(crate) fn pulls<'a>(
    bodies: &RigidBodySet,
    joints: impl Iterator<Item = ([RigidBodyHandle; 2], &'a GenericJoint)>,
    gravity: Vector,
    dt: f32,
) -> Vec<Pull> {
    all(bodies, joints, Time::Before { gravity, dt })
}

/// The shifts and turns that leave no joint apart after a step: each as a blow whose
/// speed is the way to go.
pub(crate) fn mend<'a>(
    bodies: &RigidBodySet,
    joints: impl Iterator<Item = ([RigidBodyHandle; 2], &'a GenericJoint)>,
) -> Vec<Pull> {
    all(bodies, joints, Time::Apart)
}

/// The blows that leave no joint's ends parting after a step.
pub(crate) fn settle<'a>(
    bodies: &RigidBodySet,
    joints: impl Iterator<Item = ([RigidBodyHandle; 2], &'a GenericJoint)>,
) -> Vec<Pull> {
    all(bodies, joints, Time::After)
}

fn all<'a>(
    bodies: &RigidBodySet,
    joints: impl Iterator<Item = ([RigidBodyHandle; 2], &'a GenericJoint)>,
    time: Time,
) -> Vec<Pull> {
    let mut held = Vec::new();
    let mut rows = Vec::new();
    let mut names = BTreeMap::new();
    for (ends, joint) in joints {
        add_rows(bodies, ends, joint, time, &mut names, &mut held, &mut rows);
    }
    let mut sums = vec![[Vector::ZERO; 2]; held.len()];
    let mut on = vec![Vec::new(); held.len()];
    for chain in chains(held.len(), &rows) {
        let chain: Vec<&Row> = chain.into_iter().map(|at| &rows[at]).collect();
        for (row, pull) in solve(&chain, time, &mut on) {
            let force = row.way * pull;
            for (side, force) in [force, -force].into_iter().enumerate() {
                if let Some(body) = row.bodies[side] {
                    sums[body][0] += force;
                    sums[body][1] += row.arms[side].cross(force);
                }
            }
        }
    }
    let pulls = held
        .iter()
        .zip(sums)
        .map(|(held, [force, turn])| (held.handle, force, turn));
    pulls
        .filter(|(_, force, turn)| force.is_finite() && turn.is_finite())
        .collect()
}

fn moves(body: &RigidBody) -> bool {
    body.is_dynamic()
}

/// The rows of one joint: three for one that holds a point, one for one that holds a
/// length, none for any other or for one that is slack or asleep.
fn add_rows(
    bodies: &RigidBodySet,
    ends: [RigidBodyHandle; 2],
    joint: &GenericJoint,
    time: Time,
    names: &mut BTreeMap<Key, usize>,
    held: &mut Vec<Held>,
    rows: &mut Vec<Row>,
) {
    let locked = joint.locked_axes;
    let points = locked == JointAxesMask::LIN_AXES;
    let length = (joint.motor_axes & JointAxesMask::LIN_AXES).is_empty()
        && (locked == JointAxesMask::LIN_X
            || locked.is_empty() && joint.limit_axes == JointAxesMask::LIN_X);
    if !(points || length) {
        return;
    }
    let (Some(one), Some(two)) = (bodies.get(ends[0]), bodies.get(ends[1])) else {
        return;
    };
    if ![one, two]
        .iter()
        .any(|body| moves(body) && !body.is_sleeping())
    {
        return;
    }
    let first = *one.position() * joint.local_frame1;
    let point = (*two.position() * joint.local_frame2).translation;
    let apart = point - first.translation;
    // Both are held where the second is, or a pull would turn the two of them.
    let arms = [point - one.center_of_mass(), point - two.center_of_mass()];
    let speed =
        two.linvel() + two.angvel().cross(arms[1]) - one.linvel() - one.angvel().cross(arms[0]);
    let mut row = |way: Vector, apart, swing, slackens| {
        let ends = [(ends[0], one), (ends[1], two)].map(|(handle, body)| {
            moves(body).then(|| {
                *names.entry(handle.into_raw_parts()).or_insert_with(|| {
                    held.push(Held::new(handle, body, time));
                    held.len() - 1
                })
            })
        });
        let mut row = Row {
            bodies: ends,
            way,
            arms,
            moved: [[Vector::ZERO; 2]; 2],
            free: 0.0,
            apart,
            swing,
            slackens,
        };
        for (side, sign) in [(0, 1.0), (1, -1.0)] {
            let still = [one, two][side];
            let [linear, angular] = match ends[side].map(|at| &held[at]) {
                Some(body) => {
                    row.moved[side] = [
                        way * (sign * body.lightness),
                        body.yields * arms[side].cross(way * sign),
                    ];
                    body.free
                }
                None if matches!(time, Time::Apart) => [Vector::ZERO; 2],
                None => [still.linvel(), still.angvel()],
            };
            row.free -= sign * way.dot(linear + angular.cross(arms[side]));
        }
        rows.push(row);
    };
    if points {
        for way in [Vector::X, Vector::Y, Vector::Z] {
            row(way, apart.dot(way), 0.0, false);
        }
        return;
    }
    // A length: along the line between its ends, which turns as they go round.
    let long = apart.length();
    if long < SHORTEST {
        return;
    }
    let way = apart / long;
    let along = speed.dot(way);
    let across = speed - way * along;
    let span = time.span();
    // Aimed a little inward, the pull turns its motion without slowing it. One that
    // turns too far in a step for that is left to slow down.
    let turned = across.length() * span / long;
    let swing = if turned < SMALL_TURN {
        across.length() * turned / 2.0
    } else {
        0.0
    };
    if !locked.is_empty() {
        // Its first frame stands at the end of the length.
        let way = first.rotation * Vector::X;
        row(way, apart.dot(way), 0.0, false);
        return;
    }
    let past = long - (joint.limits[0].max - BEYOND);
    let more = match time {
        Time::Before { dt, .. } => along.max(0.0) * dt,
        Time::Apart | Time::After => 0.0,
    };
    if past + more > -NEARLY_TAUT {
        row(way, past, swing, true);
    }
}

impl Held {
    fn new(handle: RigidBodyHandle, body: &RigidBody, time: Time) -> Held {
        let mass = body.mass_properties();
        let lightness = mass.local_mprops.inv_mass;
        let yields = mass.effective_world_inv_inertia;
        let free = match time {
            Time::Before { gravity, dt } => [
                body.linvel()
                    + (gravity * body.gravity_scale() + body.user_force() * lightness) * dt,
                body.angvel() + mass.effective_world_inv_inertia * body.user_torque() * dt,
            ],
            Time::Apart => [Vector::ZERO; 2],
            Time::After => [body.linvel(), body.angvel()],
        };
        Held {
            handle,
            lightness,
            yields,
            free,
        }
    }
}

/// The rows that share moving bodies, each lot in an order that keeps neighbours near
/// each other. `bodies` is how many bodies there are.
fn chains(bodies: usize, rows: &[Row]) -> Vec<Vec<usize>> {
    let mut on: Vec<Vec<usize>> = vec![Vec::new(); bodies];
    for (at, row) in rows.iter().enumerate() {
        for body in row.bodies.into_iter().flatten() {
            on[body].push(at);
        }
    }
    // Starting from the ends keeps the equations of a chain narrow.
    let mut starts: Vec<usize> = (0..bodies).collect();
    starts.sort_by_key(|body| on[*body].len());
    let mut seen = vec![false; bodies];
    let mut taken = vec![false; rows.len()];
    let mut all = Vec::new();
    for start in starts {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let mut chain = Vec::new();
        let mut todo = VecDeque::from([start]);
        while let Some(body) = todo.pop_front() {
            for at in &on[body] {
                if std::mem::replace(&mut taken[*at], true) {
                    continue;
                }
                chain.push(*at);
                for body in rows[*at].bodies.into_iter().flatten() {
                    if !std::mem::replace(&mut seen[body], true) {
                        todo.push_back(body);
                    }
                }
            }
        }
        all.push(chain);
    }
    all
}

/// The pull of each row of a chain that has one. Which ropes are slack is found by
/// trying: one that would push is let go, and one let go whose ends then part too fast
/// is taken up again. `on` is room to work in: an empty list for each body.
fn solve<'a>(chain: &[&'a Row], time: Time, on: &mut [Vec<usize>]) -> Vec<(&'a Row, f32)> {
    let mut taut = vec![true; chain.len()];
    for round in 0..=MOST_ROUNDS {
        let kept: Vec<&Row> = chain
            .iter()
            .zip(&taut)
            .filter(|(_, taut)| **taut)
            .map(|(row, _)| *row)
            .collect();
        let pulls = balance(&kept, time, on);
        for body in kept.iter().flat_map(|row| row.bodies).flatten() {
            on[body].clear();
        }
        let Some(pulls) = pulls else {
            return Vec::new();
        };
        let mut found: Vec<(&Row, f32)> = kept.into_iter().zip(pulls).collect();
        let mut changed = false;
        if round < MOST_ROUNDS / 2 && found.len() < chain.len() {
            changed = take_up(chain, &mut taut, &found, time);
        }
        let mut pulls = found.iter();
        for (row, taut) in chain.iter().zip(&mut taut) {
            // One just taken up has no pull yet.
            let Some((_, pull)) = pulls
                .as_slice()
                .first()
                .filter(|(held, _)| std::ptr::eq(*held, *row))
            else {
                continue;
            };
            pulls.next();
            if row.slackens && *pull < 0.0 {
                *taut = false;
                changed = true;
            }
        }
        // In the last round whatever would push is left out, which is close enough.
        if !changed || round == MOST_ROUNDS {
            found.retain(|(row, pull)| !row.slackens || *pull >= 0.0);
            return found;
        }
    }
    Vec::new()
}

/// Takes up each slack rope whose ends part too fast, given the pulls of the others.
/// Says whether there was one.
fn take_up(chain: &[&Row], taut: &mut [bool], found: &[(&Row, f32)], time: Time) -> bool {
    let mut moved: BTreeMap<usize, [Vector; 2]> = BTreeMap::new();
    for (row, pull) in found {
        for (side, body) in row.bodies.iter().enumerate() {
            if let Some(body) = body {
                let sum = moved.entry(*body).or_insert([Vector::ZERO; 2]);
                let blow = *pull * time.span();
                sum[0] += row.moved[side][0] * blow;
                sum[1] += row.moved[side][1] * blow;
            }
        }
    }
    let mut changed = false;
    for (row, taut) in chain.iter().zip(taut) {
        if *taut {
            continue;
        }
        let mut speed = row.free;
        for (side, sign) in [(0, -1.0), (1, 1.0)] {
            if let Some([linear, angular]) = row.bodies[side].and_then(|body| moved.get(&body)) {
                speed += sign * row.way.dot(*linear + angular.cross(row.arms[side]));
            }
        }
        if speed > row.wanted(time) + PARTING {
            *taut = true;
            changed = true;
        }
    }
    changed
}

/// The pulls after which no row's ends move apart, or `None` if there are too many
/// numbers to it. Leaves in `on` which rows are on each body.
fn balance(chain: &[&Row], time: Time, on: &mut [Vec<usize>]) -> Option<Vec<f32>> {
    for (at, row) in chain.iter().enumerate() {
        for body in row.bodies.into_iter().flatten() {
            on[body].push(at);
        }
    }
    // Only a band under the diagonal is not zero: row `at` starts at column `from[at]`,
    // and its numbers at `starts[at]` of them all.
    let mut from = Vec::with_capacity(chain.len());
    let mut starts = Vec::with_capacity(chain.len());
    let mut numbers = 0;
    for (at, row) in chain.iter().enumerate() {
        let bodies = row.bodies.into_iter().flatten();
        let first = bodies.fold(at, |first, body| first.min(on[body][0]));
        from.push(first);
        starts.push(numbers);
        numbers += at - first + 1;
    }
    if numbers > MOST_NUMBERS {
        return None;
    }
    let mut band = vec![0.0f64; numbers];
    let mut answer: Vec<f64> = Vec::with_capacity(chain.len());
    for (at, row) in chain.iter().enumerate() {
        let (before, line) = band.split_at_mut(starts[at]);
        let line = &mut line[..=at - from[at]];
        for (side, sign) in [(0, 1.0), (1, -1.0)] {
            let Some(body) = row.bodies[side] else {
                continue;
            };
            let way = row.way * sign;
            let turn = row.arms[side].cross(way);
            for other in on[body].iter().take_while(|other| **other <= at) {
                let theirs = chain[*other];
                for (bodies, [linear, angular]) in theirs.bodies.iter().zip(&theirs.moved) {
                    if *bodies == Some(body) {
                        let share = way.dot(*linear) + turn.dot(*angular);
                        line[*other - from[at]] += f64::from(share);
                    }
                }
            }
        }
        let mut left = f64::from((row.free - row.wanted(time)) / time.span());
        // Cholesky's method, a row at a time, with the first half of the answer.
        for column in from[at]..at {
            let theirs = &before[starts[column]..=starts[column] + column - from[column]];
            let start = from[at].max(from[column]);
            let mine = &line[start - from[at]..column - from[at]];
            let done: f64 = mine
                .iter()
                .zip(&theirs[start - from[column]..])
                .map(|(mine, theirs)| mine * theirs)
                .sum();
            let value = (line[column - from[at]] - done) / theirs[column - from[column]];
            line[column - from[at]] = value;
            left -= value * answer[column];
        }
        let (own, done) = line.split_last_mut()?;
        let done: f64 = done.iter().map(|n| n * n).sum();
        *own = (*own * (1.0 + EASE) - done).max(1.0e-12).sqrt();
        answer.push(left / *own);
    }
    for at in (0..chain.len()).rev() {
        let line = &band[starts[at]..=starts[at] + at - from[at]];
        answer[at] /= line[at - from[at]];
        let value = answer[at];
        for (column, number) in (from[at]..at).zip(line) {
            answer[column] -= number * value;
        }
    }
    Some(answer.into_iter().map(|pull| pull as f32).collect())
}
