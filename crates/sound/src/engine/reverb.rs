//! The echoes of a room: a few early ones, and eight lines that feed each other until
//! they have died away.

use super::delay::Delay;
use super::filter::{Biquad, OnePole, Section};
use crate::mix::{Reverb, Shape};

/// How long each line is in a room at full density, in seconds. No two share a divisor to
/// speak of.
const LINES: [f32; 8] = [
    0.0297, 0.0341, 0.0371, 0.0411, 0.0437, 0.0493, 0.0531, 0.0587,
];
/// When each early echo is heard, as a part of the time between the first and the rest,
/// and how loud on each side.
const EARLY: [(f32, [f32; 2]); 6] = [
    (0.0, [0.42, 0.30]),
    (0.19, [0.24, 0.38]),
    (0.37, [0.31, -0.20]),
    (0.58, [-0.17, 0.27]),
    (0.79, [0.20, 0.15]),
    (1.0, [0.12, -0.19]),
];
/// The short lines that blur a sound before it goes round, in seconds.
const BLURS: [f32; 4] = [0.0047, 0.0036, 0.0127, 0.0093];
/// The longest the first echo and the rest can wait together, in seconds.
const LONGEST_WAIT: f32 = 0.5;

struct Line {
    delay: Delay,
    length: usize,
    /// How much of a sound is left once it has gone through, and how much of what was the
    /// filter keeps.
    left: f32,
    keeps: f32,
    dull: OnePole,
}

pub(super) struct Room {
    set: Reverb,
    rate: f32,
    wait: Delay,
    early: [usize; 6],
    late: usize,
    cut: OnePole,
    cut_keeps: f32,
    blurs: Vec<(Delay, usize)>,
    blur: f32,
    lines: Vec<Line>,
    shelf: Section,
    shelves: [Biquad; 2],
    loud: f32,
}

/// How much of what was a filter keeps so that a frequency comes out `by` as loud.
fn keeps_for(by: f32, frequency: f32, rate: f32) -> f32 {
    let by = by.clamp(0.001, 0.9999);
    let cos = (std::f32::consts::TAU * (frequency / rate).min(0.49)).cos();
    let (square, whole) = (by * by, 1.0 - by * by);
    let half = 1.0 - square * cos;
    ((half - (half * half - whole * whole).max(0.0).sqrt()) / whole).clamp(0.0, 0.999)
}

impl Room {
    pub(super) fn new(rate: f32, set: Reverb) -> Room {
        let samples = |seconds: f32| (seconds * rate) as usize;
        let mut room = Room {
            set,
            rate,
            wait: Delay::new(samples(LONGEST_WAIT)),
            early: [0; 6],
            late: 0,
            cut: OnePole::default(),
            cut_keeps: 0.0,
            blurs: BLURS
                .iter()
                .map(|seconds| (Delay::new(samples(*seconds)), samples(*seconds)))
                .collect(),
            blur: 0.0,
            lines: LINES
                .iter()
                .map(|seconds| Line {
                    delay: Delay::new(samples(seconds * 2.0)),
                    length: 0,
                    left: 0.0,
                    keeps: 0.0,
                    dull: OnePole::default(),
                })
                .collect(),
            shelf: Section::PLAIN,
            shelves: [Biquad::default(); 2],
            loud: 0.0,
        };
        room.arrange();
        room
    }

    pub(super) fn set(&mut self, set: Reverb) {
        if set != self.set {
            self.set = set;
            self.arrange();
        }
    }

    fn arrange(&mut self) {
        let Room { set, rate, .. } = *self;
        let samples = |seconds: f32| (seconds.max(0.0) * rate) as usize;
        let decay = set.decay.clamp(0.05, 30.0);
        for (at, (part, _)) in self.early.iter_mut().zip(EARLY) {
            *at = samples(set.early + (set.late + 0.012) * part);
        }
        self.late = samples(set.early + set.late);
        self.cut_keeps = match set.high_cut {
            cut if cut >= 20_000.0 => 0.0,
            cut => OnePole::keeps(rate, cut),
        };
        self.blur = 0.7 * set.diffusion.clamp(0.0, 1.0);
        // Fewer echoes a second in a room of less density: its lines are longer.
        let longer = 2.0 - set.density.clamp(0.0, 1.0);
        let mut power = 0.0;
        for (line, seconds) in self.lines.iter_mut().zip(LINES) {
            let seconds = seconds * longer;
            line.length = samples(seconds).max(1);
            line.left = 10f32.powf(-3.0 * seconds / decay);
            let high = 10f32.powf(-3.0 * seconds / (decay * set.decay_ratio.clamp(0.05, 1.0)));
            line.keeps = keeps_for(high / line.left, set.reference, rate);
            power += line.left * line.left / LINES.len() as f32;
        }
        self.shelf = Section::of(Shape::LowShelf, rate, set.low_shelf, set.low_gain, 0.707);
        // As loud for a steady sound however long it takes to die away.
        self.loud = 0.8 * (1.0 - power).max(0.001).sqrt();
    }

    /// What is heard on each side of one sample going in, before its own loudness.
    pub(super) fn run(&mut self, x: f32) -> [f32; 2] {
        self.wait.push(self.cut.run(self.cut_keeps, x));
        let mut out = [0.0; 2];
        for (at, (_, loud)) in self.early.iter().zip(EARLY) {
            let echo = self.wait.read(*at);
            out[0] += echo * loud[0];
            out[1] += echo * loud[1];
        }
        let mut into = self.wait.read(self.late);
        for (delay, length) in &mut self.blurs {
            let was = delay.read(length.saturating_sub(1));
            let through = into - self.blur * was;
            delay.push(through);
            into = was + self.blur * through;
        }
        let mut ends = [0.0; 8];
        for (end, line) in ends.iter_mut().zip(&mut self.lines) {
            let came = line.delay.read(line.length - 1);
            *end = line.dull.run(line.keeps, came) * line.left;
        }
        for (i, end) in ends.iter().enumerate() {
            let loud = self.loud * if i % 4 < 2 { 1.0 } else { -1.0 };
            out[i % 2] += end * loud;
        }
        // Each line gives to all of them, and none of it is lost on the way.
        let mut half = 1;
        while half < 8 {
            for i in (0..8).filter(|i| i & half == 0) {
                let (a, b) = (ends[i], ends[i + half]);
                ends[i] = a + b;
                ends[i + half] = a - b;
            }
            half *= 2;
        }
        for (end, line) in ends.iter().zip(&mut self.lines) {
            line.delay.push(end * 0.353_553_4 + into);
        }
        [0, 1].map(|side| self.shelves[side].run(&self.shelf, out[side]))
    }

    /// Whether it is still to be heard this many samples after the last sound went in.
    pub(super) fn rings_for(&self) -> usize {
        ((self.set.decay * 1.5 + LONGEST_WAIT) * self.rate) as usize
    }
}
