//! Another pitch at the same speed: the sound is taken apart into its frequencies a
//! stretch at a time, each is moved, and it is put together again.

use std::f32::consts::{PI, TAU};

use super::fft::{window, Fft};
use crate::mix::Window;

/// How many stretches lie over each other.
const OVER: usize = 4;

/// One channel.
struct Channel {
    heard: Vec<f32>,
    ready: Vec<f32>,
    /// The phase each frequency came in with, and how far it was turned.
    was: Vec<f32>,
    out: Vec<f32>,
}

pub(super) struct Shifter {
    fft: Fft,
    window: Vec<f32>,
    size: usize,
    channels: Vec<Channel>,
    /// How many samples of the next stretch have come.
    came: usize,
    values: Vec<[f32; 2]>,
    /// How loud each frequency is and which it is.
    found: Vec<[f32; 2]>,
    /// The frequencies, moved.
    made: Vec<[f32; 2]>,
}

fn near(phase: f32) -> f32 {
    phase - TAU * (phase / TAU).round()
}

impl Shifter {
    pub(super) fn new(of: Window) -> Shifter {
        let size = of.bins() * 2;
        Shifter {
            fft: Fft::new(size),
            window: window(size),
            size,
            channels: Vec::new(),
            came: 0,
            values: vec![[0.0; 2]; size],
            found: vec![[0.0; 2]; size / 2 + 1],
            made: vec![[0.0; 2]; size / 2 + 1],
        }
    }

    pub(super) fn is_of(&self, of: Window) -> bool {
        self.size == of.bins() * 2
    }

    /// Moves the pitch of one frame, a sample of each channel, by `factor`.
    pub(super) fn run(&mut self, frame: &mut [f32], factor: f32) {
        let size = self.size;
        self.channels.resize_with(frame.len(), || Channel {
            heard: vec![0.0; size],
            ready: vec![0.0; size],
            was: vec![0.0; size / 2 + 1],
            out: vec![0.0; size / 2 + 1],
        });
        let step = size / OVER;
        for (sample, channel) in frame.iter_mut().zip(&mut self.channels) {
            channel.heard[size - step + self.came] = *sample;
            *sample = channel.ready[self.came];
        }
        self.came += 1;
        if self.came == step {
            self.came = 0;
            for channel in 0..self.channels.len() {
                self.stretch(channel, factor);
            }
        }
    }

    fn stretch(&mut self, channel: usize, factor: f32) {
        let (size, step) = (self.size, self.size / OVER);
        let channel = &mut self.channels[channel];
        for ((value, x), by) in self.values.iter_mut().zip(&channel.heard).zip(&self.window) {
            *value = [x * by, 0.0];
        }
        self.fft.run(&mut self.values, false);
        let turn = TAU * step as f32 / size as f32;
        self.made.fill([0.0; 2]);
        for bin in 0..=size / 2 {
            let [a, b] = self.values[bin];
            let phase = b.atan2(a);
            let moved = near(phase - channel.was[bin] - bin as f32 * turn);
            channel.was[bin] = phase;
            // Which frequency it truly is, counted in bins.
            self.found[bin] = [a.hypot(b), bin as f32 + moved / turn];
        }
        // Each tone is a peak with a slope to each side, which moves as one, so that it
        // stays as sharp and as loud.
        self.made.fill([0.0; 2]);
        let loud = |at: usize| self.found.get(at).map_or(0.0, |found| found[0]);
        let peak = |at: usize| {
            loud(at) > 0.0
                && (1..=2)
                    .all(|by| (at < by || loud(at) >= loud(at - by)) && loud(at) > loud(at + by))
        };
        let mut start = 0;
        let mut next = (0..=size / 2).find(|at| peak(*at));
        while let Some(at) = next {
            next = (at + 1..=size / 2).find(|at| peak(*at));
            let end = next.map_or(size / 2 + 1, |next| (at + next).div_ceil(2));
            let by = self.found[at][1] * (factor - 1.0);
            let turned = near(channel.out[at] + by * turn);
            let (sin, cos) = turned.sin_cos();
            for bin in start..end {
                channel.out[bin] = turned;
                let to = bin as i64 + by.round() as i64;
                if let Some(made) = usize::try_from(to)
                    .ok()
                    .and_then(|to| self.made.get_mut(to))
                {
                    let [a, b] = self.values[bin];
                    made[0] += a * cos - b * sin;
                    made[1] += a * sin + b * cos;
                }
            }
            start = end;
        }
        self.values.fill([0.0; 2]);
        self.values[..=size / 2].copy_from_slice(&self.made);
        self.fft.run(&mut self.values, true);
        channel.ready.copy_within(step.., 0);
        channel.ready[size - step..].fill(0.0);
        // Twice, as half of the frequencies were left out; and the windows add up to 1.5.
        let by = 2.0 / (size as f32 * 1.5);
        for ((ready, [x, _]), window) in
            channel.ready.iter_mut().zip(&self.values).zip(&self.window)
        {
            *ready += x * window * by;
        }
        channel.heard.copy_within(step.., 0);
        debug_assert!(channel.out.iter().all(|phase| phase.abs() <= PI + 0.01));
    }
}
