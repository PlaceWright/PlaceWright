//! The effects at work.

use std::f32::consts::{FRAC_PI_2, TAU};

use super::delay::Delay;
use super::filter::{sections, Biquad, Section};
use super::pitch::Shifter;
use super::reverb::Room;
use super::stream::{Stream, BLOCK};
use crate::layout::{Layout, Speaker};
use crate::mix::{Effect, Shape};

/// What is this quiet, in decibels, is not heard at all.
const SILENT: f32 = -80.0;
/// The shortest and the longest line an echo keeps, in seconds.
const ECHO_LINES: [f32; 2] = [0.5, 5.0];
/// How many copies a chorus has.
const COPIES: usize = 3;

pub(super) fn from_db(level: f32) -> f32 {
    if level <= SILENT {
        0.0
    } else {
        10f32.powf(level / 20.0)
    }
}

fn to_db(level: f32) -> f32 {
    20.0 * level.max(1e-6).log10()
}

/// The part of the way to go in one sample to be there after about `seconds`.
fn pace(seconds: f32, rate: f32) -> f32 {
    1.0 - (-1.0 / (seconds.max(1e-5) * rate)).exp()
}

/// What an effect keeps from one stretch of sound to the next.
enum State {
    /// Copies of the sound that waver: where they are in their turn.
    Wavering {
        lines: Vec<Delay>,
        turn: f32,
    },
    /// The loudness an effect goes by.
    Following(f32),
    Nothing,
    Echo {
        lines: Vec<Delay>,
        delay: f32,
    },
    Bands(Vec<([Biquad; 8], Biquad)>),
    Filter(Vec<[Biquad; 4]>),
    Gate {
        open: bool,
        loud: f32,
    },
    Pitch(Box<Shifter>),
    Room(Box<Room>),
    Turning(f32),
}

pub(super) struct Unit {
    effect: Effect,
    rate: f32,
    state: State,
    /// For how many samples nothing has come in.
    rests: usize,
}

fn state_of(effect: &Effect, rate: f32) -> State {
    match effect {
        Effect::Chorus { .. } | Effect::Flanger { .. } => State::Wavering {
            lines: Vec::new(),
            turn: 0.0,
        },
        Effect::Compressor { .. } => State::Following(0.0),
        Effect::Limiter { .. } => State::Following(1.0),
        Effect::Distortion { .. } => State::Nothing,
        Effect::Echo { delay, .. } => State::Echo {
            lines: Vec::new(),
            delay: *delay,
        },
        Effect::Equalizer { .. } => State::Bands(Vec::new()),
        Effect::Filter { .. } => State::Filter(Vec::new()),
        Effect::Gate { .. } => State::Gate {
            open: false,
            loud: 0.0,
        },
        Effect::Pitch { window, .. } => State::Pitch(Box::new(Shifter::new(*window))),
        Effect::Reverb(set) => State::Room(Box::new(Room::new(rate, *set))),
        Effect::Tremolo { .. } => State::Turning(0.0),
    }
}

/// Between a wavering copy and the sound itself.
fn waver(out: &mut Stream, lines: &mut Vec<Delay>, turn: &mut f32, rate: f32, of: Waver) {
    let longest = (of.longest * rate).max(1.0);
    let channels = out.channels_mut();
    let room = longest.ceil() as usize + 1;
    lines.resize_with(channels.len(), || Delay::new(room));
    for line in lines.iter_mut().filter(|line| line.longest() < room) {
        *line = Delay::new(room);
    }
    let start = *turn;
    for (channel, line) in channels.iter_mut().zip(lines) {
        let mut turn = start;
        for x in channel {
            line.push(*x);
            let mut wet = 0.0;
            for copy in 0..of.copies {
                let at = (turn + copy as f32 / of.copies as f32) * TAU;
                wet += line.between(longest * (0.5 + 0.5 * at.sin()));
            }
            wet /= (of.copies as f32).sqrt();
            *x += (wet - *x) * of.mix;
            turn = (turn + of.rate / rate).fract();
        }
    }
    *turn = (start + of.rate / rate * BLOCK as f32).fract();
}

struct Waver {
    longest: f32,
    mix: f32,
    rate: f32,
    copies: usize,
}

/// How far a tremolo's turn is from its middle, from -1 to 1. `duty` is how much of the
/// turn is above it.
fn wave(turn: f32, duty: f32, shape: f32, skew: f32, square: f32) -> f32 {
    let duty = duty.clamp(0.0, 1.0);
    let (way, along) = if turn < duty {
        (1.0, turn / duty)
    } else {
        (-1.0, (turn - duty) / (1.0 - duty).max(1e-6))
    };
    let top = (0.5 + 0.5 * skew).clamp(0.01, 0.99);
    let up = if along < top {
        along / top
    } else {
        (1.0 - along) / (1.0 - top)
    };
    let smooth = (up * FRAC_PI_2).sin();
    let value = up + (smooth - up) * shape.clamp(0.0, 1.0);
    // Flatter, until it is all the way one way or the other.
    let flat = (value * (1.0 + 40.0 * square)).min(1.0);
    way * (value + (flat - value) * square.clamp(0.0, 1.0))
}

impl Unit {
    pub(super) fn new(effect: Effect, rate: f32) -> Unit {
        Unit {
            effect,
            rate,
            state: state_of(&effect, rate),
            rests: usize::MAX / 2,
        }
    }

    pub(super) fn set(&mut self, effect: Effect) {
        let again = std::mem::discriminant(&effect) != std::mem::discriminant(&self.effect)
            || matches!((&self.state, &effect), (State::Pitch(shifter), Effect::Pitch { window, .. })
                if !shifter.is_of(*window));
        if again {
            *self = Unit::new(effect, self.rate);
        } else if let (State::Room(room), Effect::Reverb(set)) = (&mut self.state, &effect) {
            room.set(*set);
        }
        self.effect = effect;
    }

    /// How many samples it goes on sounding once nothing comes in.
    fn rings_for(&self) -> usize {
        let seconds = match (&self.effect, &self.state) {
            (
                Effect::Echo {
                    delay, feedback, ..
                },
                _,
            ) => {
                let times = if *feedback >= 0.999 {
                    return usize::MAX;
                } else if *feedback <= 0.001 {
                    1.0
                } else {
                    1.0 + 1e-4f32.ln() / feedback.ln()
                };
                delay * times
            }
            (_, State::Room(room)) => return room.rings_for(),
            (Effect::Chorus { longest, .. } | Effect::Flanger { longest, .. }, _) => *longest,
            (Effect::Pitch { window, .. }, _) => return window.bins() * 4,
            (Effect::Equalizer { .. } | Effect::Filter { .. }, _) => 0.2,
            _ => 0.0,
        };
        (seconds * self.rate) as usize
    }

    /// Works on what is in `out`. What the loudness of `side` says goes for a compressor
    /// that has one.
    pub(super) fn run(&mut self, out: &mut Stream, side: Option<&Stream>) {
        if out.is_silent() {
            self.rests = self.rests.saturating_add(BLOCK);
            if self.rests > self.rings_for().saturating_add(BLOCK) {
                return;
            }
            out.channels_mut();
        } else {
            self.rests = 0;
        }
        let rate = self.rate;
        match (self.effect, &mut self.state) {
            (
                Effect::Chorus {
                    longest,
                    mix,
                    rate: turns,
                },
                State::Wavering { lines, turn },
            ) => {
                let of = Waver {
                    longest,
                    mix,
                    rate: turns,
                    copies: COPIES,
                };
                waver(out, lines, turn, rate, of);
            }
            (
                Effect::Flanger {
                    longest,
                    mix,
                    rate: turns,
                },
                State::Wavering { lines, turn },
            ) => {
                let of = Waver {
                    longest,
                    mix,
                    rate: turns,
                    copies: 1,
                };
                waver(out, lines, turn, rate, of);
            }
            (
                Effect::Compressor {
                    threshold,
                    ratio,
                    attack,
                    release,
                    makeup,
                },
                State::Following(held),
            ) => {
                let (up, down) = (pace(attack, rate), pace(release, rate));
                let keeps = 1.0 - 1.0 / ratio.max(1.0);
                for frame in 0..BLOCK {
                    let by = side.unwrap_or(out);
                    let peaks = by.channels().iter().map(|channel| channel[frame].abs());
                    let loud = to_db(peaks.fold(0.0, f32::max));
                    let wanted = (loud - threshold).max(0.0) * keeps;
                    *held += (wanted - *held) * if wanted > *held { up } else { down };
                    let gain = 10f32.powf((makeup - *held) / 20.0);
                    for channel in out.channels_mut() {
                        channel[frame] *= gain;
                    }
                }
            }
            (Effect::Limiter { most, release }, State::Following(gain)) => {
                let most = 10f32.powf(most / 20.0);
                let back = pace(release, rate);
                for frame in 0..BLOCK {
                    let peaks = out.channels().iter().map(|channel| channel[frame].abs());
                    let peak = peaks.fold(0.0, f32::max);
                    *gain += (1.0 - *gain) * back;
                    if peak * *gain > most {
                        *gain = most / peak;
                    }
                    for channel in out.channels_mut() {
                        channel[frame] *= *gain;
                    }
                }
            }
            (Effect::Distortion { level }, _) => {
                let level = level.clamp(0.0, 0.999);
                let k = 2.0 * level / (1.0 - level);
                for x in out.channels_mut().iter_mut().flatten() {
                    *x = (1.0 + k) * *x / (1.0 + k * x.abs());
                }
            }
            (
                Effect::Echo {
                    delay,
                    feedback,
                    dry,
                    wet,
                    ramp,
                },
                State::Echo { lines, delay: at },
            ) => {
                let [short, long] = ECHO_LINES;
                let room = if delay.max(*at) <= short { short } else { long };
                let room = (room * rate) as usize;
                let channels = out.channels_mut();
                lines.resize_with(channels.len(), || Delay::new(room));
                for line in lines.iter_mut().filter(|line| line.longest() < room) {
                    *line = Delay::new(room);
                }
                let (dry, wet) = (from_db(dry), from_db(wet));
                let step = if ramp > 0.0 {
                    1.0 / (ramp * rate)
                } else {
                    f32::INFINITY
                };
                for frame in 0..BLOCK {
                    let left = delay - *at;
                    *at += left.clamp(-step, step);
                    let back = (*at * rate - 1.0).max(0.0);
                    for (channel, line) in channels.iter_mut().zip(lines.iter_mut()) {
                        let echo = line.between(back);
                        line.push(channel[frame] + echo * feedback.clamp(0.0, 1.0));
                        channel[frame] = channel[frame] * dry + echo * wet;
                    }
                }
            }
            (
                Effect::Equalizer {
                    low,
                    mid,
                    high,
                    between,
                },
                State::Bands(states),
            ) => {
                let (low, mid, high) = (from_db(low), from_db(mid), from_db(high));
                let part = |shape, frequency| {
                    Section::of(shape, rate, frequency, 0.0, std::f32::consts::FRAC_1_SQRT_2)
                };
                let under = [0, 1].map(|i| part(Shape::Lowpass12, between[i]));
                let over = [0, 1].map(|i| part(Shape::Highpass12, between[i]));
                let turns = between_all_pass(rate, between[1]);
                let channels = out.channels_mut();
                states.resize(channels.len(), Default::default());
                for (channel, (s, last)) in channels.iter_mut().zip(states) {
                    let mut twice = |at: usize, section: &Section, x: f32| {
                        let once = s[at].run(section, x);
                        s[at + 1].run(section, once)
                    };
                    for x in channel {
                        let lows = twice(0, &under[0], *x);
                        let rest = twice(2, &over[0], *x);
                        let mids = twice(4, &under[1], rest);
                        let highs = twice(6, &over[1], rest);
                        // The lows go through the other crossing too, so that all three
                        // together are as loud as what came in.
                        let lows = all_pass(last, turns, lows);
                        *x = lows * low + mids * mid + highs * high;
                    }
                }
            }
            (
                Effect::Filter {
                    shape,
                    frequency,
                    gain,
                    q,
                },
                State::Filter(states),
            ) => {
                let (section, times) = sections(shape, rate, frequency, gain, q);
                let channels = out.channels_mut();
                states.resize(channels.len(), Default::default());
                for (channel, state) in channels.iter_mut().zip(states) {
                    for x in channel {
                        for one in &mut state[..times] {
                            *x = one.run(&section, *x);
                        }
                    }
                }
            }
            (
                Effect::Gate {
                    closes,
                    opens,
                    attack,
                    release,
                },
                State::Gate { open, loud },
            ) => {
                let (up, down) = (pace(attack, rate), pace(release, rate));
                let peak = to_db(out.level().0);
                *open = peak > opens || (*open && peak >= closes);
                for frame in 0..BLOCK {
                    let (wanted, by) = if *open { (1.0, up) } else { (0.0, down) };
                    *loud += (wanted - *loud) * by;
                    for channel in out.channels_mut() {
                        channel[frame] *= *loud;
                    }
                }
            }
            (Effect::Pitch { factor, .. }, State::Pitch(shifter)) => {
                let channels = out.channels_mut();
                let mut row = [0.0; 12];
                let row = &mut row[..channels.len()];
                for frame in 0..BLOCK {
                    for (x, channel) in row.iter_mut().zip(channels.iter()) {
                        *x = channel[frame];
                    }
                    shifter.run(row, factor);
                    for (x, channel) in row.iter().zip(channels.iter_mut()) {
                        channel[frame] = *x;
                    }
                }
            }
            (Effect::Reverb(set), State::Room(room)) => {
                let into = out.mean();
                out.widen(Layout::Stereo);
                let (dry, wet) = (from_db(set.dry), from_db(set.wet));
                for x in out.channels_mut().iter_mut().flatten() {
                    *x *= dry;
                }
                let mut sides = [[0.0; BLOCK]; 2];
                for (frame, x) in into.iter().enumerate() {
                    let heard = room.run(*x);
                    sides[0][frame] = heard[0] * wet;
                    sides[1][frame] = heard[1] * wet;
                }
                out.add_channel(Speaker::Left, &sides[0]);
                out.add_channel(Speaker::Right, &sides[1]);
            }
            (
                Effect::Tremolo {
                    frequency,
                    depth,
                    duty,
                    shape,
                    skew,
                    square,
                },
                State::Turning(turn),
            ) => {
                for frame in 0..BLOCK {
                    let up = 0.5 + 0.5 * wave(*turn, duty, shape, skew, square);
                    let gain = 1.0 - depth.clamp(0.0, 1.0) * (1.0 - up);
                    for channel in out.channels_mut() {
                        channel[frame] *= gain;
                    }
                    *turn = (*turn + frequency / rate).fract();
                }
            }
            // The state is always made for the effect.
            _ => {}
        }
    }
}

/// The two numbers of the filter that turns what goes through it as a crossing of two
/// bands does, and leaves it as loud.
fn between_all_pass(rate: f32, frequency: f32) -> [f32; 2] {
    let w = TAU * frequency.clamp(1.0, rate * 0.49) / rate;
    let alpha = w.sin() / std::f32::consts::SQRT_2;
    let whole = 1.0 + alpha;
    [-2.0 * w.cos() / whole, (1.0 - alpha) / whole]
}

fn all_pass(state: &mut Biquad, [a1, a2]: [f32; 2], x: f32) -> f32 {
    state.run(&Section::with([a2, a1, 1.0], [a1, a2]), x)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// What an effect makes of a tone: how loud it is at the end, as it was and as it is.
    fn tone(effect: Effect, frequency: f32, loud: f32, seconds: f32) -> (f32, f32) {
        let mut unit = Unit::new(effect, RATE);
        let blocks = (seconds * RATE) as usize / BLOCK;
        let (mut came, mut left) = (0.0, 0.0);
        for block in 0..blocks {
            let mut stream = Stream::default();
            stream.layout = Layout::Mono;
            for (i, x) in stream.channels_mut()[0].iter_mut().enumerate() {
                let at = (block * BLOCK + i) as f32 / RATE;
                *x = loud * (TAU * frequency * at).sin();
            }
            let before = stream.level().1;
            unit.run(&mut stream, None);
            if block * 2 > blocks {
                came += before;
                left += stream.level().1 * stream.layout.channels() as f32;
            }
        }
        (came.sqrt(), left.sqrt())
    }

    fn gain(effect: Effect, frequency: f32, loud: f32) -> f32 {
        let (came, left) = tone(effect, frequency, loud, 1.0);
        left / came
    }

    #[test]
    fn an_equalizer_changes_each_band_and_leaves_the_rest() {
        let flat = Effect::Equalizer {
            low: 0.0,
            mid: 0.0,
            high: 0.0,
            between: [400.0, 4000.0],
        };
        for frequency in [60.0, 400.0, 1200.0, 4000.0, 12_000.0] {
            let gain = gain(flat, frequency, 0.5);
            assert!((gain - 1.0).abs() < 0.02, "{frequency}: {gain}");
        }
        let bent = Effect::Equalizer {
            low: -20.0,
            mid: 0.0,
            high: 6.0,
            between: [400.0, 4000.0],
        };
        assert!((gain(bent, 60.0, 0.5) - 0.1).abs() < 0.02);
        assert!((gain(bent, 1200.0, 0.5) - 1.0).abs() < 0.1);
        assert!((gain(bent, 14_000.0, 0.4) - 2.0).abs() < 0.1);
    }

    #[test]
    fn a_distortion_is_as_loud_as_studios() {
        // A quiet sound is one, three and nineteen times as loud.
        for (level, times) in [(0.0, 1.0), (0.5, 3.0), (0.9, 19.0)] {
            let gain = gain(Effect::Distortion { level }, 500.0, 0.0005);
            assert!((gain / times - 1.0).abs() < 0.02, "{level}: {gain}");
        }
    }

    #[test]
    fn a_compressor_a_limiter_and_a_gate_follow_the_loudness() {
        let compressor = Effect::Compressor {
            threshold: -20.0,
            ratio: 1000.0,
            attack: 0.001,
            release: 0.2,
            makeup: 0.0,
        };
        let held = gain(compressor, 1000.0, 1.0);
        assert!((held - 0.1).abs() < 0.03, "{held}");
        assert!((gain(compressor, 1000.0, 0.05) - 1.0).abs() < 0.01);
        let limiter = Effect::Limiter {
            most: -12.0,
            release: 0.1,
        };
        assert!((gain(limiter, 1000.0, 1.0) - 0.251).abs() < 0.03);
        assert!((gain(limiter, 1000.0, 0.2) - 1.0).abs() < 0.01);
        let gate = Effect::Gate {
            closes: -36.0,
            opens: -24.0,
            attack: 0.01,
            release: 0.01,
        };
        assert!(gain(gate, 1000.0, 0.5) > 0.99);
        assert!(gain(gate, 1000.0, 0.03) < 0.01);
    }

    #[test]
    fn an_echo_comes_back_after_its_delay_and_fades() {
        let echo = Effect::Echo {
            delay: 0.01,
            feedback: 0.5,
            dry: 0.0,
            wet: 0.0,
            ramp: 0.0,
        };
        let mut unit = Unit::new(echo, RATE);
        let mut heard = Vec::new();
        for block in 0..20 {
            let mut stream = Stream::default();
            stream.layout = Layout::Mono;
            if block == 0 {
                stream.channels_mut()[0][0] = 1.0;
            }
            unit.run(&mut stream, None);
            heard.extend_from_slice(&stream.channels_mut()[0]);
        }
        let echoes: Vec<_> = heard
            .iter()
            .enumerate()
            .filter(|(_, x)| **x > 0.01)
            .collect();
        assert_eq!(
            echoes[..4],
            [(0, &1.0), (480, &1.0), (960, &0.5), (1440, &0.25)]
        );
    }

    #[test]
    fn a_pitch_shift_moves_a_tone_and_keeps_it_as_loud() {
        let mut unit = Unit::new(
            Effect::Pitch {
                factor: 2.0,
                window: crate::mix::Window::Medium,
            },
            RATE,
        );
        let mut heard = Vec::new();
        for block in 0..200 {
            let mut stream = Stream::default();
            stream.layout = Layout::Mono;
            for (i, x) in stream.channels_mut()[0].iter_mut().enumerate() {
                *x = 0.5 * (TAU * 1000.0 * (block * BLOCK + i) as f32 / RATE).sin();
            }
            unit.run(&mut stream, None);
            heard.extend_from_slice(&stream.channels_mut()[0]);
        }
        let late = &heard[heard.len() / 2..];
        let crossings = late
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        let frequency = crossings as f32 * RATE / late.len() as f32;
        assert!((frequency - 2000.0).abs() < 60.0, "{frequency}");
        let power: f32 = late.iter().map(|x| x * x).sum::<f32>() / late.len() as f32;
        assert!(
            (power.sqrt() / 0.3536 - 1.0).abs() < 0.2,
            "{}",
            power.sqrt()
        );
    }

    #[test]
    fn a_reverb_dies_away_in_its_time_and_is_as_loud_as_studios() {
        let set = |decay| crate::mix::Reverb {
            decay,
            dry: -80.0,
            wet: 0.0,
            decay_ratio: 1.0,
            ..Default::default()
        };
        for decay in [0.3, 1.5, 10.0] {
            // Many tones at once, so that it is not one the room is loud or quiet at.
            let mut unit = Unit::new(Effect::Reverb(set(decay)), RATE);
            let (mut came, mut left, mut seed) = (0.0, 0.0, 1u32);
            for block in 0..(12.0 * RATE) as usize / BLOCK {
                let mut stream = Stream::default();
                stream.layout = Layout::Mono;
                for x in &mut stream.channels_mut()[0] {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    *x = (seed >> 16) as f32 / 65_536.0 - 0.5;
                }
                let before = stream.level().1;
                unit.run(&mut stream, None);
                if block as f32 * BLOCK as f32 > 8.0 * RATE {
                    came += before;
                    left += stream.level().1;
                }
            }
            let gain = (left / came).sqrt();
            // Studio's was 1.2.
            assert!((0.8..1.7).contains(&gain), "{decay}: {gain}");
        }
        // One click, and how loud what is left of it is after a second.
        let mut unit = Unit::new(Effect::Reverb(set(1.0)), RATE);
        let mut power = Vec::new();
        for block in 0..RATE as usize * 3 / 2 / BLOCK {
            let mut stream = Stream::default();
            stream.layout = Layout::Mono;
            if block == 0 {
                stream.channels_mut()[0][0] = 1.0;
            }
            unit.run(&mut stream, None);
            power.push(stream.level().1);
        }
        let mean = |from: f32| {
            let from = (from * RATE) as usize / BLOCK;
            power[from..from + 20].iter().sum::<f32>()
        };
        let fell = 10.0 * (mean(0.2) / mean(1.2)).log10();
        assert!((fell - 60.0).abs() < 6.0, "{fell}");
    }

    #[test]
    fn a_tremolo_is_loud_for_its_duty() {
        let loud = |duty, square| {
            let turns = (0..1000).map(|i| wave(i as f32 / 1000.0, duty, 0.0, 0.0, square));
            turns.filter(|x| *x > 0.0).count() as f32 / 1000.0
        };
        assert!((loud(0.5, 0.0) - 0.5).abs() < 0.01);
        assert!((loud(0.2, 1.0) - 0.2).abs() < 0.01);
        assert_eq!(wave(0.25, 0.5, 0.0, 0.0, 0.0), 1.0);
        assert!((wave(0.125, 0.5, 1.0, 0.0, 0.0) - (FRAC_PI_2 / 2.0).sin()).abs() < 1e-5);
    }

    #[test]
    fn a_chorus_and_a_flanger_keep_the_loudness_near() {
        for effect in [
            Effect::Chorus {
                longest: 0.045,
                mix: 0.5,
                rate: 5.0,
            },
            Effect::Flanger {
                longest: 0.0045,
                mix: 0.85,
                rate: 5.0,
            },
        ] {
            let gain = gain(effect, 700.0, 0.5);
            assert!((0.4..1.5).contains(&gain), "{effect:?} {gain}");
        }
        let plain = Effect::Chorus {
            longest: 0.045,
            mix: 0.0,
            rate: 5.0,
        };
        assert!((gain(plain, 700.0, 0.5) - 1.0).abs() < 1e-4);
    }
}
