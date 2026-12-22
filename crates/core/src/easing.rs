//! The easing curves: how far along the way a thing is when a share of the time has
//! passed. Tweens and animation clips share them.
//!
//! Each style is one curve, written here in the direction it is simplest in. The other
//! directions are made from it: `Out` is `In` played backwards from the end, and
//! `InOut` is half of `In` followed by half of `Out`.

use std::f64::consts::{FRAC_PI_2, TAU};

/// The shape of a curve: the item of `EasingStyle` of the same name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EasingStyle {
    /// A steady rate.
    Linear,
    /// A quarter of a sine wave.
    Sine,
    /// Goes a little past the end, then back.
    Back,
    /// The square of the time.
    #[default]
    Quad,
    /// The fourth power of the time.
    Quart,
    /// The fifth power of the time.
    Quint,
    /// Falls and bounces until it rests.
    Bounce,
    /// Springs past the end several times.
    Elastic,
    /// A power of two.
    Exponential,
    /// A quarter of a circle.
    Circular,
    /// The third power of the time.
    Cubic,
}

impl EasingStyle {
    /// Every style, each with the number of its `EasingStyle` item.
    pub const ALL: [(EasingStyle, u32); 11] = [
        (EasingStyle::Linear, 0),
        (EasingStyle::Sine, 1),
        (EasingStyle::Back, 2),
        (EasingStyle::Quad, 3),
        (EasingStyle::Quart, 4),
        (EasingStyle::Quint, 5),
        (EasingStyle::Bounce, 6),
        (EasingStyle::Elastic, 7),
        (EasingStyle::Exponential, 8),
        (EasingStyle::Circular, 9),
        (EasingStyle::Cubic, 10),
    ];

    /// The style of that `EasingStyle` item. `Bezier` and `Spring` are items too, but
    /// tweens refuse them, so they give `None`.
    pub fn from_number(number: u32) -> Option<EasingStyle> {
        let found = Self::ALL.iter().find(|(_, n)| *n == number);
        found.map(|(style, _)| *style)
    }

    /// The number of the `EasingStyle` item.
    pub fn number(self) -> u32 {
        let found = Self::ALL.iter().find(|(style, _)| *style == self);
        found.map_or(0, |(_, number)| *number)
    }
}

/// Which end of the way a curve shapes: the item of `EasingDirection` of the same name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EasingDirection {
    /// The start.
    In,
    /// The end.
    #[default]
    Out,
    /// Both ends.
    InOut,
}

impl EasingDirection {
    /// The direction of that `EasingDirection` item.
    pub fn from_number(number: u32) -> Option<EasingDirection> {
        Some(match number {
            0 => EasingDirection::In,
            1 => EasingDirection::Out,
            2 => EasingDirection::InOut,
            _ => return None,
        })
    }

    /// The number of the `EasingDirection` item.
    pub fn number(self) -> u32 {
        match self {
            EasingDirection::In => 0,
            EasingDirection::Out => 1,
            EasingDirection::InOut => 2,
        }
    }
}

/// How far past the end `Back` goes: a tenth of the way.
const OVERSHOOT: f64 = 1.70158;

/// The share of the time one swing of `Elastic` takes.
const PERIOD: f64 = 0.3;

/// How far along the way a thing is when `t` of the time has passed. Both run from 0
/// to 1, and `t` outside that is held to it. The two ends are exact for every curve;
/// between them `Back` and `Elastic` go outside 0 to 1.
pub fn ease(style: EasingStyle, direction: EasingDirection, t: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    match direction {
        EasingDirection::In => ease_in(style, t),
        EasingDirection::Out => 1.0 - ease_in(style, 1.0 - t),
        EasingDirection::InOut if t < 0.5 => ease_in(style, 2.0 * t) / 2.0,
        EasingDirection::InOut => 1.0 - ease_in(style, 2.0 - 2.0 * t) / 2.0,
    }
}

fn ease_in(style: EasingStyle, t: f64) -> f64 {
    match style {
        EasingStyle::Linear => t,
        EasingStyle::Sine => 1.0 - (t * FRAC_PI_2).cos(),
        EasingStyle::Back => t * t * ((OVERSHOOT + 1.0) * t - OVERSHOOT),
        EasingStyle::Quad => t * t,
        EasingStyle::Cubic => t * t * t,
        EasingStyle::Quart => t.powi(4),
        EasingStyle::Quint => t.powi(5),
        EasingStyle::Exponential => 2f64.powf(10.0 * (t - 1.0)),
        EasingStyle::Circular => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        EasingStyle::Bounce => 1.0 - bounce_out(1.0 - t),
        EasingStyle::Elastic => 1.0 - elastic_out(1.0 - t),
    }
}

/// The out half of the bounce: four falling arcs, each a quarter the height of the
/// one before.
fn bounce_out(t: f64) -> f64 {
    const N: f64 = 7.5625;
    const D: f64 = 2.75;
    if t < 1.0 / D {
        N * t * t
    } else if t < 2.0 / D {
        let t = t - 1.5 / D;
        N * t * t + 0.75
    } else if t < 2.5 / D {
        let t = t - 2.25 / D;
        N * t * t + 0.9375
    } else {
        let t = t - 2.625 / D;
        N * t * t + 0.984375
    }
}

/// The out half of the elastic: a sine that dies away over the span.
fn elastic_out(t: f64) -> f64 {
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    2f64.powf(-10.0 * t) * ((t - PERIOD / 4.0) * TAU / PERIOD).sin() + 1.0
}
