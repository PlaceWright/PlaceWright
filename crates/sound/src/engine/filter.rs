//! Filters: the shapes of `AudioFilter`, and what the other effects are made of.

use std::f32::consts::{FRAC_1_SQRT_2, PI, TAU};

use crate::mix::Shape;

/// One filter of two poles, as five numbers. The well-known formulas of the "Audio EQ
/// Cookbook" give them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Section {
    b: [f32; 3],
    a: [f32; 2],
}

impl Section {
    pub(super) const PLAIN: Section = Section {
        b: [1.0, 0.0, 0.0],
        a: [0.0, 0.0],
    };

    pub(super) fn with(b: [f32; 3], a: [f32; 2]) -> Section {
        Section { b, a }
    }

    /// A filter of one shape. A steeper one is several of these.
    pub(super) fn of(shape: Shape, rate: f32, frequency: f32, gain: f32, q: f32) -> Section {
        let w = TAU * frequency.clamp(1.0, rate * 0.49) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q.max(0.01));
        let amp = 10f32.powf(gain / 40.0);
        let by = |b: [f32; 3], a: [f32; 3]| Section {
            b: b.map(|n| n / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
        };
        let poles = [1.0 + alpha, -2.0 * cos, 1.0 - alpha];
        match shape {
            Shape::Peak => by(
                [1.0 + alpha * amp, -2.0 * cos, 1.0 - alpha * amp],
                [1.0 + alpha / amp, -2.0 * cos, 1.0 - alpha / amp],
            ),
            Shape::LowShelf | Shape::HighShelf => {
                // The slope is the steepest that does not overshoot.
                let slope = 2.0 * amp.sqrt() * (sin * FRAC_1_SQRT_2);
                let way = if shape == Shape::LowShelf { 1.0 } else { -1.0 };
                let (up, down) = (amp + 1.0, amp - 1.0);
                by(
                    [
                        amp * (up - way * down * cos + slope),
                        way * 2.0 * amp * (down - way * up * cos),
                        amp * (up - way * down * cos - slope),
                    ],
                    [
                        up + way * down * cos + slope,
                        -way * 2.0 * (down + way * up * cos),
                        up + way * down * cos - slope,
                    ],
                )
            }
            Shape::Highpass12 | Shape::Highpass24 | Shape::Highpass48 => {
                by([(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0], poles)
            }
            Shape::Lowpass12 | Shape::Lowpass24 | Shape::Lowpass48 => {
                by([(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0], poles)
            }
            Shape::Bandpass => by([alpha, 0.0, -alpha], poles),
            Shape::Notch => by([1.0, -2.0 * cos, 1.0], poles),
            Shape::Lowpass6 => {
                let keeps = (-w).exp();
                Section {
                    b: [1.0 - keeps, 0.0, 0.0],
                    a: [-keeps, 0.0],
                }
            }
        }
    }

    /// How loud it leaves a frequency.
    fn gain_at(&self, rate: f32, frequency: f32) -> f32 {
        let w = f64::from(TAU * frequency / rate);
        let size = |n: [f64; 3]| {
            let real = n[0] + n[1] * w.cos() + n[2] * (2.0 * w).cos();
            let other = n[1] * w.sin() + n[2] * (2.0 * w).sin();
            real.hypot(other)
        };
        let top = size(self.b.map(f64::from));
        let bottom = size([1.0, self.a[0].into(), self.a[1].into()]);
        (top / bottom.max(1e-12)) as f32
    }
}

/// The filters a shape is made of: the same one so many times.
pub(super) fn sections(
    shape: Shape,
    rate: f32,
    frequency: f32,
    gain: f32,
    q: f32,
) -> (Section, usize) {
    let times = match shape {
        Shape::Lowpass24 | Shape::Highpass24 => 2,
        Shape::Lowpass48 | Shape::Highpass48 => 4,
        _ => 1,
    };
    // So that at its own frequency all of them together are as loud as one.
    let q = q.powf(1.0 / times as f32);
    (Section::of(shape, rate, frequency, gain, q), times)
}

/// How loud a filter leaves a frequency, in decibels, at the rate Roblox works at.
pub fn gain_at(shape: Shape, frequency: f32, gain: f32, q: f32, at: f32) -> f32 {
    const RATE: f32 = 48_000.0;
    let (section, times) = sections(shape, RATE, frequency, gain, q);
    let loud = section.gain_at(RATE, at.clamp(0.0, RATE / 2.0));
    times as f32 * 20.0 * loud.max(1e-7).log10()
}

/// One filter at work on one channel.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Biquad([f32; 2]);

impl Biquad {
    pub(super) fn run(&mut self, section: &Section, x: f32) -> f32 {
        let y = section.b[0] * x + self.0[0];
        self.0[0] = section.b[1] * x - section.a[0] * y + self.0[1];
        self.0[1] = section.b[2] * x - section.a[1] * y;
        // Next to nothing left ringing would slow the machine down.
        if self.0[0].abs() + self.0[1].abs() < 1e-18 {
            self.0 = [0.0; 2];
        }
        y
    }
}

/// A gentle filter that keeps back what is above a frequency.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct OnePole(f32);

impl OnePole {
    /// How much of what was is kept for a filter at `frequency`.
    pub(super) fn keeps(rate: f32, frequency: f32) -> f32 {
        (-2.0 * PI * frequency.max(0.0) / rate).exp()
    }

    pub(super) fn run(&mut self, keeps: f32, x: f32) -> f32 {
        self.0 = x + (self.0 - x) * keeps;
        if self.0.abs() < 1e-18 {
            self.0 = 0.0;
        }
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Studio's own answers from `AudioFilter:GetGainAt`, for a filter at 2,000 Hz with a
    /// gain of 6.
    #[test]
    fn a_filter_is_as_loud_as_studios_at_each_frequency() {
        let at = [100.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16_000.0];
        for (shape, q, wanted) in [
            (
                Shape::Peak,
                0.707,
                [0.03, 0.78, 2.81, 6.00, 2.75, 0.66, 0.07],
            ),
            (
                Shape::LowShelf,
                0.707,
                [6.00, 5.98, 5.63, 3.00, 0.35, 0.02, 0.00],
            ),
            (
                Shape::HighShelf,
                3.0,
                [0.00, 0.02, 0.37, 3.00, 5.65, 5.98, 6.00],
            ),
            (
                Shape::Lowpass12,
                0.707,
                [0.00, -0.02, -0.26, -3.01, -12.59, -25.69, -44.77],
            ),
            (
                Shape::Lowpass24,
                3.0,
                [0.04, 0.91, 3.76, 9.54, -21.03, -50.60, -89.45],
            ),
            (
                Shape::Lowpass48,
                0.707,
                [0.03, 0.82, 2.61, -3.01, -46.81, -102.02, -178.98],
            ),
            (
                Shape::Highpass12,
                3.0,
                [-52.12, -23.66, -9.85, 9.54, 2.20, 0.44, 0.05],
            ),
            (
                Shape::Highpass24,
                0.707,
                [-104.27, -48.07, -23.47, -3.01, 0.75, 0.24, 0.03],
            ),
            (
                Shape::Bandpass,
                3.0,
                [-35.59, -21.11, -13.33, 0.00, -13.51, -21.95, -31.88],
            ),
            (
                Shape::Lowpass6,
                3.0,
                [-0.01, -0.26, -0.96, -2.99, -6.89, -11.91, -16.49],
            ),
        ] {
            for (frequency, wanted) in at.into_iter().zip(wanted) {
                let got = gain_at(shape, 2000.0, 6.0, q, frequency);
                assert!(
                    (got - wanted).abs() < 0.05,
                    "{shape:?} {q} at {frequency}: {got}, not {wanted}"
                );
            }
        }
        assert!(gain_at(Shape::Notch, 2000.0, 6.0, 0.707, 2000.0) < -80.0);
    }
}
