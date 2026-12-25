//! What an analyzer measures, and how loud a voice is.

use super::fft::{window, Fft};
use super::stream::{Stream, BLOCK};
use crate::mix::Window;

/// How many stretches a level is of: a little more than a frame of the game lasts.
const HELD: usize = 8;

/// Looks at the frequencies of what it hears.
struct Spectrum {
    of: Window,
    fft: Fft,
    window: Vec<f32>,
    /// The last of each channel, as long as the window.
    heard: Vec<Vec<f32>>,
    /// Where the next sample goes.
    at: usize,
}

pub(super) struct Meter {
    /// The loudest sample and the mean of the squares of each of the last stretches.
    last: [(f32, f32); HELD],
    at: usize,
    spectrum: Option<Box<Spectrum>>,
}

impl Meter {
    /// One that measures the spectrum too if it is given a window.
    pub(super) fn new(of: Option<Window>) -> Meter {
        Meter {
            last: Default::default(),
            at: 0,
            spectrum: of.map(|of| {
                let length = of.bins() * 2;
                Box::new(Spectrum {
                    of,
                    fft: Fft::new(length),
                    window: window(length),
                    heard: Vec::new(),
                    at: 0,
                })
            }),
        }
    }

    pub(super) fn is_of(&self, of: Option<Window>) -> bool {
        self.spectrum.as_ref().map(|spectrum| spectrum.of) == of
    }

    pub(super) fn note(&mut self, peak: f32, power: f32) {
        self.last[self.at] = (peak, power);
        self.at = (self.at + 1) % HELD;
    }

    pub(super) fn hear(&mut self, stream: &Stream) {
        let (peak, power) = stream.level();
        self.note(peak, power);
        let Some(spectrum) = &mut self.spectrum else {
            return;
        };
        let length = spectrum.window.len();
        let channels = stream.channels();
        if !channels.is_empty() {
            spectrum.heard.resize(channels.len(), vec![0.0; length]);
        }
        for (i, heard) in spectrum.heard.iter_mut().enumerate() {
            let to = &mut heard[spectrum.at..spectrum.at + BLOCK];
            match channels.get(i) {
                Some(channel) => to.copy_from_slice(channel),
                None => to.fill(0.0),
            }
        }
        spectrum.at = (spectrum.at + BLOCK) % length;
    }

    /// The loudest sample of late, and the root of the mean of the squares.
    pub(super) fn level(&self) -> (f32, f32) {
        let peak = self
            .last
            .iter()
            .fold(0.0, |most: f32, last| most.max(last.0));
        let power: f32 = self.last.iter().map(|last| last.1).sum();
        (peak, (power / HELD as f32).sqrt())
    }

    /// How loud each stretch of frequencies is. Empty for one that does not look.
    pub(super) fn spectrum(&self) -> Vec<f32> {
        let Some(spectrum) = &self.spectrum else {
            return Vec::new();
        };
        let bins = spectrum.of.bins();
        let mut power = vec![0.0f32; bins];
        let mut values = Vec::with_capacity(bins * 2);
        for heard in &spectrum.heard {
            let (late, early) = heard.split_at(spectrum.at);
            values.clear();
            let along = early.iter().chain(late).zip(&spectrum.window);
            values.extend(along.map(|(x, by)| [x * by, 0.0]));
            spectrum.fft.run(&mut values, false);
            for (power, value) in power.iter_mut().zip(&values) {
                *power += value[0] * value[0] + value[1] * value[1];
            }
        }
        // So that a tone reads as loud as its root of the mean of the squares.
        let whole: f32 = spectrum.window.iter().sum();
        let by = 2.0 / (whole * whole * spectrum.heard.len().max(1) as f32);
        power.into_iter().map(|power| (power * by).sqrt()).collect()
    }
}
