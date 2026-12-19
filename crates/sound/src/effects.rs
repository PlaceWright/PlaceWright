//! The engine's own sounds, each worked out from arithmetic alone.

use std::f32::consts::TAU;

use crate::Clip;

/// The rate every sound here is made at.
pub const RATE: u32 = 44_100;

/// The name the death sound has in a pack.
pub const DEATH: &str = "placewright://sounds/death";

/// Numbers that look random and are the same every time.
struct Noise(u32);

impl Noise {
    /// The next number, from -1 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

/// A filter that rings at one pitch, as a hollow of the mouth does.
struct Resonator {
    a1: f32,
    a2: f32,
    gain: f32,
    y1: f32,
    y2: f32,
}

impl Resonator {
    fn new() -> Resonator {
        Resonator {
            a1: 0.0,
            a2: 0.0,
            gain: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    /// Rings at `pitch`, about `width` wide, both in cycles a second.
    fn tune(&mut self, pitch: f32, width: f32) {
        let r = (-TAU / 2.0 * width / RATE as f32).exp();
        self.a1 = 2.0 * r * (TAU * pitch / RATE as f32).cos();
        self.a2 = -r * r;
        self.gain = 1.0 - r;
    }

    fn run(&mut self, input: f32) -> f32 {
        let out = self.gain * input + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = out;
        out
    }
}

/// `from` at the start and `to` at the end, bent so that most of the change comes
/// early.
fn slide(from: f32, to: f32, along: f32) -> f32 {
    to + (from - to) * (-4.0 * along).exp()
}

/// The sound of a character dying: a short, low grunt, as of someone winded by a
/// blow to the stomach. A dull thump, and over it a voice that starts hard, drops in
/// pitch and closes from "uh" towards "oo" as the breath runs out.
pub fn death() -> Clip {
    const SECONDS: f32 = 0.42;
    let count = (SECONDS * RATE as f32) as usize;
    let mut noise = Noise(0x5eed_1234);
    // The three hollows that make a vowel, and one for the breath.
    let mut mouth = [Resonator::new(), Resonator::new(), Resonator::new()];
    let mut breath = Resonator::new();
    let mut phase = 0.0_f32;
    let mut thump_phase = 0.0_f32;
    let mut smooth = 0.0_f32;
    let mut samples = Vec::with_capacity(count);
    for index in 0..count {
        let t = index as f32 / RATE as f32;
        let along = t / SECONDS;

        // The voice's pitch falls from a strained note to a low one, with a little
        // unsteadiness, and its buzz is a rounded sawtooth.
        let pitch = slide(190.0, 88.0, along) * (1.0 + 0.012 * (TAU * 31.0 * t).sin());
        phase = (phase + pitch / RATE as f32).fract();
        let buzz = (1.0 - 2.0 * phase) * (1.0 - phase).powi(2) * 3.0;

        // "uh" closing towards "oo".
        let formants = [
            (slide(640.0, 360.0, along), 90.0, 1.0),
            (slide(1150.0, 780.0, along), 110.0, 0.5),
            (2450.0, 180.0, 0.12),
        ];
        // Hard at the start, then dying away; the breath lasts a little longer.
        let attack = (t / 0.012).min(1.0);
        let voice_level = attack * (-t / 0.11).exp() * (1.0 - along).max(0.0).sqrt();
        let breath_level = attack * (-t / 0.16).exp() * (1.0 - along).max(0.0);

        let hiss = noise.next();
        let source = buzz + 0.25 * hiss;
        let mut voiced = 0.0;
        for (hollow, (pitch, width, share)) in mouth.iter_mut().zip(formants) {
            hollow.tune(pitch, width);
            voiced += hollow.run(source) * share;
        }
        breath.tune(slide(1500.0, 900.0, along), 700.0);
        let air = breath.run(hiss);

        // The blow itself: a low note that drops and is gone in a tenth of a second.
        let thump_pitch = slide(120.0, 45.0, (t / 0.1).min(1.0));
        thump_phase = (thump_phase + thump_pitch / RATE as f32).fract();
        let thump = (TAU * thump_phase).sin() * (-t / 0.035).exp();

        let mixed = voiced * 9.0 * voice_level + air * 1.6 * breath_level + thump * 0.8;
        // A little of the edge taken off.
        smooth += (mixed - smooth) * 0.55;
        samples.push(smooth);
    }
    // As loud as it can be without clipping, and silent at its very end.
    let peak = samples
        .iter()
        .fold(0.0_f32, |a, b| a.max(b.abs()))
        .max(1e-6);
    let fade = RATE as usize / 100;
    for (index, sample) in samples.iter_mut().enumerate() {
        let left = (count - index) as f32 / fade as f32;
        *sample *= 0.9 / peak * left.min(1.0);
    }
    Clip {
        rate: RATE,
        samples,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_death_sound_is_short_loud_and_the_same_every_time() {
        let clip = death();
        assert_eq!(clip.rate, RATE);
        assert!((0.3..0.6).contains(&clip.seconds()), "{}", clip.seconds());
        let peak = clip.samples.iter().fold(0.0_f32, |a, b| a.max(b.abs()));
        assert!((0.85..=0.9001).contains(&peak), "{peak}");
        assert!(clip.samples.iter().all(|sample| sample.is_finite()));
        // It ends in silence, and most of its loudness is in its first half.
        assert!(clip.samples.last().unwrap().abs() < 0.01);
        let power = |part: &[f32]| part.iter().map(|s| s * s).sum::<f32>();
        let (first, second) = clip.samples.split_at(clip.samples.len() / 2);
        assert!(power(first) > 5.0 * power(second));
        assert_eq!(clip, death());
    }

    #[test]
    fn a_clip_is_written_as_a_wav_file() {
        let clip = Clip {
            rate: 8000,
            samples: vec![0.0, 1.0, -1.0, 2.0],
        };
        let wav = clip.to_wav();
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(wav[24..28], 8000u32.to_le_bytes());
        assert_eq!(wav[44..46], 0i16.to_le_bytes());
        assert_eq!(wav[46..48], i16::MAX.to_le_bytes());
        assert_eq!(wav[48..50], (-i16::MAX).to_le_bytes());
        // Louder than a file can hold is held to the loudest.
        assert_eq!(wav[50..52], i16::MAX.to_le_bytes());
    }
}
