//! The channels of a stream of sound, and how one arrangement of them becomes another.

/// Where one channel is heard from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Speaker {
    Left,
    Right,
    Center,
    Sub,
    SurroundLeft,
    SurroundRight,
    BackLeft,
    BackRight,
    TopLeft,
    TopRight,
    TopBackLeft,
    TopBackRight,
}

use Speaker::*;

/// Every speaker, by its number.
pub const SPEAKERS: [Speaker; 12] = [
    Left,
    Right,
    Center,
    Sub,
    SurroundLeft,
    SurroundRight,
    BackLeft,
    BackRight,
    TopLeft,
    TopRight,
    TopBackLeft,
    TopBackRight,
];

impl Speaker {
    /// The pin of a splitter or a mixer that carries it.
    pub fn name(self) -> &'static str {
        match self {
            Left => "Left",
            Right => "Right",
            Center => "Center",
            Sub => "Sub",
            SurroundLeft => "SurroundLeft",
            SurroundRight => "SurroundRight",
            BackLeft => "BackLeft",
            BackRight => "BackRight",
            TopLeft => "TopLeft",
            TopRight => "TopRight",
            TopBackLeft => "TopBackLeft",
            TopBackRight => "TopBackRight",
        }
    }

    /// The speaker a pin is named for.
    pub fn named(name: &str) -> Option<Speaker> {
        SPEAKERS.into_iter().find(|speaker| speaker.name() == name)
    }
}

/// The channels a stream has, each kind by its number in `Enum.AudioChannelLayout`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layout {
    Mono = 0,
    #[default]
    Stereo = 1,
    Quad = 2,
    Surround5 = 3,
    Surround51 = 4,
    Surround71 = 5,
    Surround714 = 6,
}

const LAYOUTS: [Layout; 7] = [
    Layout::Mono,
    Layout::Stereo,
    Layout::Quad,
    Layout::Surround5,
    Layout::Surround51,
    Layout::Surround71,
    Layout::Surround714,
];

/// How loud the middle or a side is in each of the two speakers that stand in for it.
const HALF_POWER: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// How loud the back is in the front.
const BACK_IN_FRONT: f32 = 0.577_350_3;

impl Layout {
    pub fn numbered(number: u32) -> Option<Layout> {
        LAYOUTS.get(number as usize).copied()
    }

    /// Its channels in order, which is the order a sound file and a device have them in.
    pub fn speakers(self) -> &'static [Speaker] {
        match self {
            Layout::Mono => &[Center],
            Layout::Stereo => &[Left, Right],
            Layout::Quad => &[Left, Right, BackLeft, BackRight],
            Layout::Surround5 => &[Left, Right, Center, BackLeft, BackRight],
            Layout::Surround51 => &[Left, Right, Center, Sub, BackLeft, BackRight],
            Layout::Surround71 => &[
                Left,
                Right,
                Center,
                Sub,
                BackLeft,
                BackRight,
                SurroundLeft,
                SurroundRight,
            ],
            Layout::Surround714 => &[
                Left,
                Right,
                Center,
                Sub,
                BackLeft,
                BackRight,
                SurroundLeft,
                SurroundRight,
                TopLeft,
                TopRight,
                TopBackLeft,
                TopBackRight,
            ],
        }
    }

    pub fn channels(self) -> usize {
        self.speakers().len()
    }

    /// Which of its channels a speaker is.
    pub fn index(self, speaker: Speaker) -> Option<usize> {
        self.speakers().iter().position(|own| *own == speaker)
    }

    /// The layout of a file or a device of so many channels. One of a number that is no
    /// layout's is taken as its first two.
    pub fn of_channels(channels: u16) -> Layout {
        LAYOUTS
            .into_iter()
            .find(|layout| layout.channels() == usize::from(channels))
            .unwrap_or(Layout::Stereo)
    }

    /// Calls `each` with every channel of `to` that a speaker is heard in, and how loud.
    pub fn heard(to: Layout, speaker: Speaker, each: &mut dyn FnMut(usize, f32)) {
        fn put(to: Layout, speaker: Speaker, gain: f32, each: &mut dyn FnMut(usize, f32)) {
            if let Some(index) = to.index(speaker) {
                return each(index, gain);
            }
            let mut on = |speaker, by: f32| put(to, speaker, gain * by, each);
            match speaker {
                Left | Right if to == Layout::Mono => on(Center, HALF_POWER),
                Left | Right | Sub => {}
                Center => {
                    on(Left, HALF_POWER);
                    on(Right, HALF_POWER);
                }
                SurroundLeft | SurroundRight => {
                    let (front, back) = match speaker {
                        SurroundLeft => (Left, BackLeft),
                        _ => (Right, BackRight),
                    };
                    on(front, HALF_POWER);
                    if to.index(back).is_some() {
                        on(back, HALF_POWER);
                    }
                }
                BackLeft => on(Left, BACK_IN_FRONT),
                BackRight => on(Right, BACK_IN_FRONT),
                TopLeft => on(Left, HALF_POWER),
                TopRight => on(Right, HALF_POWER),
                TopBackLeft => on(BackLeft, HALF_POWER),
                TopBackRight => on(BackRight, HALF_POWER),
            }
        }
        put(to, speaker, 1.0, each);
    }
}

/// The speakers that stand round a listener and the way each is, in degrees to the right
/// of straight ahead. The middle one is left out: what is ahead is heard from the two
/// beside it.
const RING: [(Speaker, f32); 6] = [
    (BackLeft, -150.0),
    (SurroundLeft, -90.0),
    (Left, -30.0),
    (Right, 30.0),
    (SurroundRight, 90.0),
    (BackRight, 150.0),
];
/// The speakers what is all round is heard from.
const ROUND: [Speaker; 7] = [
    Left,
    Right,
    Center,
    SurroundLeft,
    SurroundRight,
    BackLeft,
    BackRight,
];
/// How many places a wide sound is taken as.
const PLACES: usize = 12;

/// How loud each speaker of [`Layout::Surround71`] plays a sound that comes from a
/// direction, given in the listener's own axes: right, up and back. `spread` is how much
/// of the ring round the listener it fills, in degrees to each side. The power of all is 1.
pub fn placed(direction: [f32; 3], spread: f32) -> [f32; 8] {
    let layout = Layout::Surround71;
    let mut gains = [0.0; 8];
    let index = |speaker| layout.index(speaker).unwrap_or(0);
    let [right, up, back] = direction;
    let level = right.hypot(back);
    // Overhead or at the listener itself, it is all round.
    let spread = if level <= up.abs() * 0.05 || level == 0.0 {
        180.0
    } else {
        spread.clamp(0.0, 180.0)
    };
    if spread >= 179.0 {
        for speaker in ROUND {
            gains[index(speaker)] = 1.0 / (ROUND.len() as f32).sqrt();
        }
        return gains;
    }
    let angle = right.atan2(-back).to_degrees();
    let mut power = 0.0;
    let places = if spread < 1.0 { 1 } else { PLACES };
    for place in 0..places {
        let along = if places == 1 {
            0.0
        } else {
            2.0 * place as f32 / (places - 1) as f32 - 1.0
        };
        let at = angle + along * spread;
        for (i, &(speaker, from)) in RING.iter().enumerate() {
            let (next, to) = RING[(i + 1) % RING.len()];
            let width = (to - from).rem_euclid(360.0);
            let past = (at - from).rem_euclid(360.0);
            if past < width {
                let (far, near) = (past / width * std::f32::consts::FRAC_PI_2).sin_cos();
                gains[index(speaker)] += near;
                gains[index(next)] += far;
                break;
            }
        }
    }
    for gain in &gains {
        power += gain * gain;
    }
    let by = power.max(1e-9).sqrt().recip();
    gains.map(|gain| gain * by)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What two speakers play of a sound from a direction.
    fn in_stereo(direction: [f32; 3], spread: f32) -> [f32; 2] {
        let gains = placed(direction, spread);
        let mut both = [0.0; 2];
        for (gain, speaker) in gains.iter().zip(Layout::Surround71.speakers()) {
            Layout::heard(Layout::Stereo, *speaker, &mut |index, by| {
                both[index] += gain * by
            });
        }
        both
    }

    #[test]
    fn a_direction_is_heard_as_studio_was_measured() {
        // Right, up and back, and what Studio's left and right were measured at.
        for (from, left, right) in [
            ([0.0, 0.0, -1.0], 0.707, 0.707),
            ([1.0, 0.0, 0.0], 0.0, 0.707),
            ([-1.0, 0.0, 0.0], 0.707, 0.0),
            ([0.0, 0.0, 1.0], 0.408, 0.408),
            ([0.0, 1.0, 0.0], 1.13, 1.13),
            ([0.5, 0.0, -0.866], 0.0, 1.0),
        ] {
            let heard = in_stereo(from, 0.0);
            assert!((heard[0] - left).abs() < 0.01, "{from:?} {heard:?}");
            assert!((heard[1] - right).abs() < 0.01, "{from:?} {heard:?}");
        }
        let near = in_stereo([1.0, 0.0, 0.0], 90.0);
        assert!(near[0] > 0.05 && near[1] > 1.2, "{near:?}");
    }

    #[test]
    fn layouts_fold_into_each_other() {
        let gains = |to, speaker| {
            let mut all = vec![0.0; Layout::channels(to)];
            Layout::heard(to, speaker, &mut |index, by| all[index] += by);
            all
        };
        assert_eq!(gains(Layout::Stereo, Center), [HALF_POWER; 2]);
        assert_eq!(gains(Layout::Mono, Left), [HALF_POWER]);
        assert_eq!(gains(Layout::Surround51, Center)[2], 1.0);
        assert_eq!(
            gains(Layout::Quad, SurroundLeft),
            [HALF_POWER, 0.0, HALF_POWER, 0.0]
        );
        assert_eq!(Layout::of_channels(6), Layout::Surround51);
        assert_eq!(Layout::of_channels(3), Layout::Stereo);
        assert_eq!(Speaker::named("TopLeft"), Some(TopLeft));
    }
}
