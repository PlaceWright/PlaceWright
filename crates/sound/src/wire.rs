//! A mix and a reading as plain numbers, for an engine that runs where only those can be
//! sent: the page's audio worklet, which has a memory of its own.

use crate::engine::{Level, Reading};
use crate::layout::{Layout, Speaker, SPEAKERS};
use crate::mix::{
    Effect, Input, Kind, Link, Mix, Node, NodeId, Place, Reverb, Shape, Voice, Window,
};

/// The numbers being read, in turn. Past their end every one is 0.
struct Numbers<'a>(std::slice::Iter<'a, f64>);

impl Numbers<'_> {
    fn next(&mut self) -> f64 {
        self.0.next().copied().unwrap_or(0.0)
    }

    fn single(&mut self) -> f32 {
        self.next() as f32
    }

    fn flag(&mut self) -> bool {
        self.next() != 0.0
    }

    fn count(&mut self) -> usize {
        self.next() as usize
    }

    /// How many of something follow, each of at least one number.
    fn many(&mut self) -> usize {
        self.count().min(self.0.len())
    }

    fn whole(&mut self) -> u64 {
        let high = self.next() as u64;
        (high << 32) | self.next() as u64
    }

    fn layout(&mut self) -> Layout {
        Layout::numbered(self.next() as u32).unwrap_or_default()
    }

    fn maybe(&mut self) -> Option<f64> {
        let has = self.flag();
        let number = self.next();
        has.then_some(number)
    }

    fn speaker(&mut self) -> Option<Speaker> {
        SPEAKERS.get(self.count().wrapping_sub(1)).copied()
    }
}

/// A whole number of 64 bits in two that a float holds exactly.
fn whole(number: u64) -> [f64; 2] {
    [(number >> 32) as f64, (number & 0xffff_ffff) as f64]
}

fn maybe(number: Option<f64>) -> [f64; 2] {
    [
        f64::from(u8::from(number.is_some())),
        number.unwrap_or_default(),
    ]
}

/// A speaker's number, from 1: 0 is none.
fn speaker(of: Option<Speaker>) -> f64 {
    let at = SPEAKERS.iter().position(|speaker| Some(*speaker) == of);
    at.map_or(0.0, |at| (at + 1) as f64)
}

/// Every effect, by its number, with nothing set.
fn blank(number: usize) -> Effect {
    let o = 0.0;
    match number {
        0 => Effect::Chorus {
            longest: o,
            mix: o,
            rate: o,
        },
        1 => Effect::Compressor {
            threshold: o,
            ratio: o,
            attack: o,
            release: o,
            makeup: o,
        },
        2 => Effect::Distortion { level: o },
        3 => Effect::Echo {
            delay: o,
            feedback: o,
            dry: o,
            wet: o,
            ramp: o,
        },
        4 => Effect::Equalizer {
            low: o,
            mid: o,
            high: o,
            between: [o; 2],
        },
        5 => Effect::Filter {
            shape: Shape::Peak,
            frequency: o,
            gain: o,
            q: o,
        },
        6 => Effect::Flanger {
            longest: o,
            mix: o,
            rate: o,
        },
        7 => Effect::Gate {
            closes: o,
            opens: o,
            attack: o,
            release: o,
        },
        8 => Effect::Limiter {
            most: o,
            release: o,
        },
        9 => Effect::Pitch {
            factor: o,
            window: Window::Medium,
        },
        10 => Effect::Reverb(Reverb::default()),
        _ => Effect::Tremolo {
            frequency: o,
            depth: o,
            duty: o,
            shape: o,
            skew: o,
            square: o,
        },
    }
}

/// An effect's number, and each number that sets it, in order.
fn parts(effect: &mut Effect) -> (usize, Vec<&mut f32>) {
    match effect {
        Effect::Chorus { longest, mix, rate } => (0, vec![longest, mix, rate]),
        Effect::Compressor {
            threshold,
            ratio,
            attack,
            release,
            makeup,
        } => (1, vec![threshold, ratio, attack, release, makeup]),
        Effect::Distortion { level } => (2, vec![level]),
        Effect::Echo {
            delay,
            feedback,
            dry,
            wet,
            ramp,
        } => (3, vec![delay, feedback, dry, wet, ramp]),
        Effect::Equalizer {
            low,
            mid,
            high,
            between: [first, second],
        } => (4, vec![low, mid, high, first, second]),
        Effect::Filter {
            frequency, gain, q, ..
        } => (5, vec![frequency, gain, q]),
        Effect::Flanger { longest, mix, rate } => (6, vec![longest, mix, rate]),
        Effect::Gate {
            closes,
            opens,
            attack,
            release,
        } => (7, vec![closes, opens, attack, release]),
        Effect::Limiter { most, release } => (8, vec![most, release]),
        Effect::Pitch { factor, .. } => (9, vec![factor]),
        Effect::Reverb(room) => (
            10,
            vec![
                &mut room.decay,
                &mut room.early,
                &mut room.late,
                &mut room.decay_ratio,
                &mut room.reference,
                &mut room.diffusion,
                &mut room.density,
                &mut room.low_shelf,
                &mut room.low_gain,
                &mut room.high_cut,
                &mut room.dry,
                &mut room.wet,
            ],
        ),
        Effect::Tremolo {
            frequency,
            depth,
            duty,
            shape,
            skew,
            square,
        } => (11, vec![frequency, depth, duty, shape, skew, square]),
    }
}

fn write_effect(effect: Effect, out: &mut Vec<f64>) {
    let mut effect = effect;
    // The one thing of it that is no number.
    let kind = match effect {
        Effect::Filter { shape, .. } => shape as u32,
        Effect::Pitch { window, .. } => window as u32,
        _ => 0,
    };
    let (number, parts) = parts(&mut effect);
    out.extend([number as f64, f64::from(kind)]);
    out.extend(parts.into_iter().map(|part| f64::from(*part)));
}

fn read_effect(from: &mut Numbers) -> Effect {
    let mut effect = blank(from.count());
    let kind = from.count() as u32;
    match &mut effect {
        Effect::Filter { shape, .. } => *shape = Shape::numbered(kind),
        Effect::Pitch { window, .. } => *window = Window::numbered(kind),
        _ => {}
    }
    for part in parts(&mut effect).1 {
        *part = from.single();
    }
    effect
}

/// A mix as numbers. `clip` gives the number each clip goes by there.
pub fn write_mix(mix: &Mix, clip: &mut dyn FnMut(&str) -> u32) -> Vec<f64> {
    let mut out = vec![mix.nodes.len() as f64];
    for node in &mix.nodes {
        out.extend(whole(node.id.0));
        match &node.kind {
            Kind::Voice(voice) => {
                out.extend([
                    0.0,
                    f64::from(clip(&voice.content)),
                    f64::from(voice.volume),
                    voice.speed,
                    f64::from(u8::from(voice.looped)),
                ]);
                out.extend(whole(voice.cue));
                out.extend([voice.from, voice.end, voice.round[0], voice.round[1]]);
                out.extend(maybe(voice.starts));
                out.extend(maybe(voice.stops));
            }
            Kind::Sum { gain } => out.extend([1.0, f64::from(*gain)]),
            Kind::Effect { effect, bypass } => {
                out.extend([2.0, f64::from(u8::from(*bypass))]);
                write_effect(*effect, &mut out);
            }
            Kind::Splitter { layout } => out.extend([3.0, f64::from(*layout as u32)]),
            Kind::Mixer { layout } => out.extend([4.0, f64::from(*layout as u32)]),
            Kind::Analyzer { window, spectrum } => out.extend([
                5.0,
                f64::from(*window as u32),
                f64::from(u8::from(*spectrum)),
            ]),
            Kind::Output => out.push(6.0),
        }
    }
    out.push(mix.links.len() as f64);
    for link in &mix.links {
        out.extend(whole(link.from.0));
        out.push(speaker(link.channel));
        out.extend(whole(link.to.0));
        out.push(match link.input {
            Input::Main => 0.0,
            Input::Sidechain => -1.0,
            Input::Channel(of) => speaker(Some(of)),
        });
        out.push(f64::from(u8::from(link.place.is_some())));
        if let Some(place) = &link.place {
            out.push(f64::from(place.gain));
            out.extend(place.direction.map(f64::from));
            out.push(f64::from(place.spread));
            out.extend(maybe(place.muffled.map(f64::from)));
        }
    }
    out
}

/// The mix that numbers are, whose clips go by their numbers in digits.
pub fn read_mix(numbers: &[f64]) -> Mix {
    let from = &mut Numbers(numbers.iter());
    let mut mix = Mix::default();
    for _ in 0..from.many() {
        let id = NodeId(from.whole());
        let kind = match from.count() {
            0 => Kind::Voice(Voice {
                content: from.count().to_string(),
                volume: from.single(),
                speed: from.next(),
                looped: from.flag(),
                cue: from.whole(),
                from: from.next(),
                end: from.next(),
                round: [from.next(), from.next()],
                starts: from.maybe(),
                stops: from.maybe(),
            }),
            1 => Kind::Sum {
                gain: from.single(),
            },
            2 => Kind::Effect {
                bypass: from.flag(),
                effect: read_effect(from),
            },
            3 => Kind::Splitter {
                layout: from.layout(),
            },
            4 => Kind::Mixer {
                layout: from.layout(),
            },
            5 => Kind::Analyzer {
                window: Window::numbered(from.count() as u32),
                spectrum: from.flag(),
            },
            _ => Kind::Output,
        };
        mix.nodes.push(Node { id, kind });
    }
    for _ in 0..from.many() {
        let (of, channel) = (NodeId(from.whole()), from.speaker());
        let to = NodeId(from.whole());
        let input = match from.next() {
            0.0 => Input::Main,
            number => match SPEAKERS.get((number - 1.0) as usize) {
                Some(speaker) if number > 0.0 => Input::Channel(*speaker),
                _ => Input::Sidechain,
            },
        };
        let place = from.flag().then(|| Place {
            gain: from.single(),
            direction: [from.single(), from.single(), from.single()],
            spread: from.single(),
            muffled: from.maybe().map(|number| number as f32),
        });
        mix.links.push(Link {
            from: of,
            channel,
            to,
            input,
            place,
        });
    }
    mix
}

/// A reading as numbers.
pub fn write_reading(reading: &Reading) -> Vec<f64> {
    let mut out = vec![reading.time, reading.loudness.len() as f64];
    for (id, loud) in &reading.loudness {
        out.extend(whole(id.0));
        out.push(f64::from(*loud));
    }
    out.push(reading.levels.len() as f64);
    for level in &reading.levels {
        out.extend(whole(level.id.0));
        out.extend([f64::from(level.peak), f64::from(level.rms)]);
        out.push(level.spectrum.len() as f64);
        out.extend(level.spectrum.iter().copied().map(f64::from));
    }
    out
}

/// The reading that numbers are.
pub fn read_reading(numbers: &[f64]) -> Reading {
    let from = &mut Numbers(numbers.iter());
    let mut reading = Reading {
        time: from.next(),
        ..Reading::default()
    };
    for _ in 0..from.many() {
        reading.loudness.push((NodeId(from.whole()), from.single()));
    }
    for _ in 0..from.many() {
        let mut level = Level {
            id: NodeId(from.whole()),
            peak: from.single(),
            rms: from.single(),
            spectrum: Vec::new(),
        };
        let bins = from.many();
        level.spectrum.extend((0..bins).map(|_| from.single()));
        reading.levels.push(level);
    }
    reading
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mix_comes_back_from_its_numbers() {
        let kinds = (0..12).map(|number| {
            let mut effect = blank(number);
            for (i, part) in parts(&mut effect).1.into_iter().enumerate() {
                *part = i as f32 + 0.5;
            }
            Kind::Effect {
                effect,
                bypass: number % 2 == 0,
            }
        });
        let voice = Voice {
            starts: Some(4.5),
            looped: true,
            round: [0.25, 3.0],
            ..Voice::of("7")
        };
        let kinds = kinds.chain([
            Kind::Voice(voice),
            Kind::Sum { gain: 0.5 },
            Kind::Splitter {
                layout: Layout::Quad,
            },
            Kind::Mixer {
                layout: Layout::Surround714,
            },
            Kind::Analyzer {
                window: Window::Large,
                spectrum: true,
            },
            Kind::Output,
        ]);
        let nodes: Vec<Node> = kinds
            .enumerate()
            .map(|(i, kind)| Node {
                id: NodeId((i as u64) << 40 | 3),
                kind,
            })
            .collect();
        let link = Link::plain(nodes[0].id, nodes[1].id);
        let links = vec![
            Link {
                input: Input::Sidechain,
                channel: Some(Speaker::Left),
                ..link.clone()
            },
            Link {
                input: Input::Channel(Speaker::TopBackRight),
                place: Some(Place {
                    gain: 0.5,
                    direction: [1.0, 2.0, 3.0],
                    spread: 20.0,
                    muffled: Some(800.0),
                }),
                ..link.clone()
            },
            link,
        ];
        let mix = Mix { nodes, links };
        let numbers = write_mix(&mix, &mut |content| content.parse().unwrap());
        assert_eq!(read_mix(&numbers), mix);
        // One cut short is read as far as it goes.
        for length in 0..numbers.len() {
            read_mix(&numbers[..length]);
        }
        assert_eq!(read_mix(&[f64::NAN, 1e300]), Mix::default());
    }

    #[test]
    fn a_reading_comes_back_from_its_numbers() {
        let reading = Reading {
            time: 12.5,
            loudness: vec![(NodeId(u64::MAX), 0.25)],
            levels: vec![Level {
                id: NodeId(9),
                peak: 1.0,
                rms: 0.5,
                spectrum: vec![0.0, 0.125],
            }],
        };
        assert_eq!(read_reading(&write_reading(&reading)), reading);
    }
}
