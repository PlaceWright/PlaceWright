//! What is to be heard, as a graph: the voices that play, what changes them on the way
//! and where they are heard. A runtime makes one from its tree each frame, and hands it
//! on when it differs from the last.

use crate::layout::{Layout, Speaker};

/// Names one node of a mix for as long as it is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

/// Everything that is to be heard.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mix {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A clip that plays.
    Voice(Voice),
    /// What comes in, added up, at a volume.
    Sum { gain: f32 },
    /// An effect on what comes in. One that is `bypass`ed lets it through as it is.
    Effect { effect: Effect, bypass: bool },
    /// What comes in, whole and by its channels.
    Splitter { layout: Layout },
    /// What comes in whole, with what comes in for each channel.
    Mixer { layout: Layout },
    /// Measures what comes in.
    Analyzer { window: Window, spectrum: bool },
    /// The device.
    Output,
}

/// One playing of a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub content: String,
    /// How loud: 1 plays the clip as it is.
    pub volume: f32,
    /// How fast, and so how high: 1 is as recorded.
    pub speed: f64,
    pub looped: bool,
    /// Another number each time it is to go on from `from`.
    pub cue: u64,
    /// The seconds into the clip it goes on from.
    pub from: f64,
    /// Where it ends, in seconds, if before the clip does.
    pub end: f64,
    /// What a loop goes round, in seconds.
    pub round: [f64; 2],
    /// The mixer's time at which it starts and stops, if it is to do so by itself.
    pub starts: Option<f64>,
    pub stops: Option<f64>,
}

impl Voice {
    /// A clip played once, whole, as it is.
    pub fn of(content: impl Into<String>) -> Voice {
        Voice {
            content: content.into(),
            volume: 1.0,
            speed: 1.0,
            looped: false,
            cue: 1,
            from: 0.0,
            end: f64::INFINITY,
            round: [0.0, f64::INFINITY],
            starts: None,
            stops: None,
        }
    }
}

/// Which way into a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Input {
    Main,
    Sidechain,
    Channel(Speaker),
}

/// What one node gives another.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub from: NodeId,
    /// The channel of a splitter it carries, or everything.
    pub channel: Option<Speaker>,
    pub to: NodeId,
    pub input: Input,
    /// Where it is heard from, for what is sent through the world.
    pub place: Option<Place>,
}

impl Link {
    /// Everything of one node into another.
    pub fn plain(from: NodeId, to: NodeId) -> Link {
        Link {
            from,
            channel: None,
            to,
            input: Input::Main,
            place: None,
        }
    }
}

/// How a sound reaches a listener through the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// How loud distance and direction leave it.
    pub gain: f32,
    /// Where it is from the listener, in the listener's axes: right, up and back.
    pub direction: [f32; 3],
    /// How far to each side it is heard from, in degrees: 180 is all round.
    pub spread: f32,
    /// The frequency above which something in the way keeps it back, in hertz.
    pub muffled: Option<f32>,
}

/// How much sound a spectrum or a change of pitch looks at at once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Window {
    Small = 0,
    #[default]
    Medium = 1,
    Large = 2,
}

impl Window {
    pub fn numbered(number: u32) -> Window {
        match number {
            0 => Window::Small,
            2 => Window::Large,
            _ => Window::Medium,
        }
    }

    /// How many frequencies it tells apart.
    pub fn bins(self) -> usize {
        match self {
            Window::Small => 128,
            Window::Medium => 512,
            Window::Large => 2048,
        }
    }
}

/// The shapes of a filter, each by its number in `Enum.AudioFilterType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Peak = 0,
    LowShelf = 1,
    HighShelf = 2,
    Lowpass12 = 3,
    Lowpass24 = 4,
    Lowpass48 = 5,
    Highpass12 = 6,
    Highpass24 = 7,
    Highpass48 = 8,
    Bandpass = 9,
    Notch = 10,
    Lowpass6 = 11,
}

impl Shape {
    pub fn numbered(number: u32) -> Shape {
        use Shape::*;
        const ALL: [Shape; 12] = [
            Peak, LowShelf, HighShelf, Lowpass12, Lowpass24, Lowpass48, Highpass12, Highpass24,
            Highpass48, Bandpass, Notch, Lowpass6,
        ];
        ALL.get(number as usize).copied().unwrap_or_default()
    }
}

/// An effect and how it is set. Levels and gains are in decibels, times in seconds and
/// frequencies in hertz, unless a field says otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Effect {
    /// Copies of the sound that waver round it. `longest` is how far behind they fall.
    Chorus {
        longest: f32,
        mix: f32,
        rate: f32,
    },
    Compressor {
        threshold: f32,
        ratio: f32,
        attack: f32,
        release: f32,
        makeup: f32,
    },
    /// From 0 to 1.
    Distortion {
        level: f32,
    },
    Echo {
        delay: f32,
        /// How much of each echo is in the next.
        feedback: f32,
        dry: f32,
        wet: f32,
        /// How long a change of the delay takes.
        ramp: f32,
    },
    Equalizer {
        low: f32,
        mid: f32,
        high: f32,
        /// The frequencies between the bands.
        between: [f32; 2],
    },
    Filter {
        shape: Shape,
        frequency: f32,
        gain: f32,
        q: f32,
    },
    /// One copy that wavers.
    Flanger {
        longest: f32,
        mix: f32,
        rate: f32,
    },
    Gate {
        closes: f32,
        opens: f32,
        attack: f32,
        release: f32,
    },
    Limiter {
        most: f32,
        release: f32,
    },
    /// Another pitch at the same speed: 2 is an octave up.
    Pitch {
        factor: f32,
        window: Window,
    },
    Reverb(Reverb),
    Tremolo {
        frequency: f32,
        depth: f32,
        /// How much of each turn is loud.
        duty: f32,
        /// From a triangle at 0 to a sine at 1.
        shape: f32,
        skew: f32,
        square: f32,
    },
}

/// The room a reverb is of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reverb {
    /// How long until it has died away.
    pub decay: f32,
    /// How long until the first echo, and from then until the rest.
    pub early: f32,
    pub late: f32,
    /// How much sooner what is above `reference` dies away.
    pub decay_ratio: f32,
    pub reference: f32,
    /// From 0 to 1.
    pub diffusion: f32,
    pub density: f32,
    pub low_shelf: f32,
    pub low_gain: f32,
    /// What is above it is not echoed.
    pub high_cut: f32,
    pub dry: f32,
    pub wet: f32,
}

impl Default for Reverb {
    fn default() -> Reverb {
        Reverb {
            decay: 1.5,
            early: 0.02,
            late: 0.04,
            decay_ratio: 0.5,
            reference: 5000.0,
            diffusion: 1.0,
            density: 1.0,
            low_shelf: 250.0,
            low_gain: 0.0,
            high_cut: 20_000.0,
            dry: 0.0,
            wet: -6.0,
        }
    }
}

impl Mix {
    pub fn node(&self, id: NodeId) -> Option<&Kind> {
        let node = self.nodes.iter().find(|node| node.id == id);
        node.map(|node| &node.kind)
    }

    /// The voices in it.
    pub fn voices(&self) -> impl Iterator<Item = (NodeId, &Voice)> {
        self.nodes.iter().filter_map(|node| match &node.kind {
            Kind::Voice(voice) => Some((node.id, voice)),
            _ => None,
        })
    }
}
