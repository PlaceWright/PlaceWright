//! The frequencies in a stretch of sound, and back.

use std::f32::consts::TAU;

/// A Fourier transform of one length, a power of two.
pub(super) struct Fft {
    turns: Vec<[f32; 2]>,
    order: Vec<u32>,
}

impl Fft {
    pub(super) fn new(length: usize) -> Fft {
        let bits = length.trailing_zeros();
        Fft {
            turns: (0..length / 2)
                .map(|i| {
                    let (sin, cos) = (-TAU * i as f32 / length as f32).sin_cos();
                    [cos, sin]
                })
                .collect(),
            order: (0..length as u32)
                .map(|i| i.reverse_bits() >> (32 - bits))
                .collect(),
        }
    }

    /// Transforms `values`, complex numbers, in place. `back` goes the other way, and
    /// leaves them the length times too large.
    pub(super) fn run(&self, values: &mut [[f32; 2]], back: bool) {
        let length = values.len();
        for (i, &j) in self.order.iter().enumerate() {
            if i < j as usize {
                values.swap(i, j as usize);
            }
        }
        let mut half = 1;
        while half < length {
            let step = length / (2 * half);
            for start in (0..length).step_by(2 * half) {
                for i in 0..half {
                    let [cos, sin] = self.turns[i * step];
                    let sin = if back { -sin } else { sin };
                    let [a, b] = values[start + i + half];
                    let turned = [a * cos - b * sin, a * sin + b * cos];
                    let [c, d] = values[start + i];
                    values[start + i] = [c + turned[0], d + turned[1]];
                    values[start + i + half] = [c - turned[0], d - turned[1]];
                }
            }
            half *= 2;
        }
    }
}

/// How much of each sample a stretch of sound is looked at with, so that its ends do not
/// sound.
pub(super) fn window(length: usize) -> Vec<f32> {
    (0..length)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / length as f32).cos())
        .collect()
}
