//! An animation clip as data: keyframes of joint poses, and their evaluation.
//!
//! The format is text. The first line is `placewright-animation 1`; `#` starts a
//! comment.
//!
//! ```text
//! name walk
//! length 0.5
//! looped true
//! priority Movement
//! authored-speed 16
//! authored-hip-height 2
//! at <seconds> [<easing>]
//!   <Part> [rot <x y z>] [pos <x y z>]
//! ```
//!
//! An easing is `linear`, `constant`, or one of `cubic`, `elastic` and `bounce` with
//! `-in`, `-out` or `-in-out`, named as `TweenService` names them.
//!
//! Each `at` starts a keyframe; the lines after it pose joints at that time. A joint
//! is named by the part it moves, the `Part1` of its `Motor6D`. `rot` is in degrees,
//! turned as `CFrame.Angles(x, y, z)`; `pos` is in studs; together they are the
//! joint's `Transform`. The easing of a keyframe shapes the way from it to the joint's
//! next keyframe, and is linear if not given. A joint a keyframe leaves out is not
//! keyed there. Before its first keyframe and after its last a joint holds that pose.
//! A joint the clip never names is not moved by it.

use std::collections::BTreeMap;
use std::rc::Rc;

use placewright_core::easing::{ease, EasingDirection, EasingStyle};

use crate::channel::{Channel, NumberChannel, NumberKey};
use crate::curve::add;
use crate::pose::JointPose;
use crate::text::{self, error, ParseError};

/// Which of two animations wins a joint both move. A higher one hides a lower one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Priority {
    /// The lowest: below everything a place's own animations use.
    #[default]
    Core,
    /// Standing still.
    Idle,
    /// Walking and running.
    Movement,
    /// Actions, and the three levels above them.
    Action,
    /// Above `Action`.
    Action2,
    /// Above `Action2`.
    Action3,
    /// The highest.
    Action4,
}

impl Priority {
    /// Every priority, lowest first.
    pub const ALL: [Priority; 7] = [
        Priority::Core,
        Priority::Idle,
        Priority::Movement,
        Priority::Action,
        Priority::Action2,
        Priority::Action3,
        Priority::Action4,
    ];

    /// The name of the `AnimationPriority` item.
    pub fn name(self) -> &'static str {
        match self {
            Priority::Core => "Core",
            Priority::Idle => "Idle",
            Priority::Movement => "Movement",
            Priority::Action => "Action",
            Priority::Action2 => "Action2",
            Priority::Action3 => "Action3",
            Priority::Action4 => "Action4",
        }
    }

    /// The priority of that name.
    pub fn from_name(name: &str) -> Option<Priority> {
        Priority::ALL.into_iter().find(|p| p.name() == name)
    }
}

/// How a joint gets from one keyframe to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Easing {
    /// At a steady rate.
    #[default]
    Linear,
    /// Not at all: the pose holds, then jumps.
    Constant,
    /// Slow at first.
    CubicIn,
    /// Slow at the end.
    CubicOut,
    /// Slow at both ends.
    CubicInOut,
    /// Winds up past the start, then springs to the end.
    ElasticIn,
    /// Springs past the end and settles on it.
    ElasticOut,
    /// Elastic at both ends.
    ElasticInOut,
    /// Bounces off the start, then goes to the end.
    BounceIn,
    /// Bounces on the end until it rests there.
    BounceOut,
    /// Bounces at both ends.
    BounceInOut,
}

impl Easing {
    fn from_name(name: &str) -> Option<Easing> {
        Some(match name {
            "linear" => Easing::Linear,
            "constant" => Easing::Constant,
            "cubic-in" => Easing::CubicIn,
            "cubic-out" => Easing::CubicOut,
            "cubic-in-out" => Easing::CubicInOut,
            "elastic-in" => Easing::ElasticIn,
            "elastic-out" => Easing::ElasticOut,
            "elastic-in-out" => Easing::ElasticInOut,
            "bounce-in" => Easing::BounceIn,
            "bounce-out" => Easing::BounceOut,
            "bounce-in-out" => Easing::BounceInOut,
            _ => return None,
        })
    }

    /// How far along the way the pose is when `t` of the time has passed, 0 to 1. The
    /// elastic curves go a little outside 0 to 1.
    pub fn apply(self, t: f64) -> f64 {
        use {EasingDirection as To, EasingStyle as Style};
        let (style, direction) = match self {
            Easing::Constant => return 0.0,
            Easing::Linear => (Style::Linear, To::In),
            Easing::CubicIn => (Style::Cubic, To::In),
            Easing::CubicOut => (Style::Cubic, To::Out),
            Easing::CubicInOut => (Style::Cubic, To::InOut),
            Easing::ElasticIn => (Style::Elastic, To::In),
            Easing::ElasticOut => (Style::Elastic, To::Out),
            Easing::ElasticInOut => (Style::Elastic, To::InOut),
            Easing::BounceIn => (Style::Bounce, To::In),
            Easing::BounceOut => (Style::Bounce, To::Out),
            Easing::BounceInOut => (Style::Bounce, To::InOut),
        };
        ease(style, direction, t)
    }
}

/// One joint's pose at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// Seconds from the start of the clip.
    pub time: f64,
    /// The joint's `Transform` at that time.
    pub pose: JointPose,
    /// The way from this key to the next.
    pub easing: Easing,
}

/// A named point in time a track reports when it passes: a named keyframe, or a
/// marker with a value.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    /// Seconds from the start of the clip.
    pub time: f64,
    /// Its name.
    pub name: String,
    /// The marker's value, or `None` for a named keyframe.
    pub value: Option<String>,
}

/// One animation: for each joint it moves, that joint's keys in time order, or curves.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    /// The clip's name.
    pub name: String,
    /// Its length in seconds.
    pub length: f64,
    /// Whether it starts again when it ends.
    pub looped: bool,
    /// The priority a track of it starts with.
    pub priority: Priority,
    /// For a clip that carries the body along: the speed in studs per second at which
    /// its feet do not slide when it plays at speed 1.
    pub authored_speed: Option<f64>,
    /// The `HipHeight` of the rig it was made on. A rig that stands higher moves its
    /// joints further, and a lower one less far. `None` is the same for every rig.
    pub authored_hip_height: Option<f64>,
    /// The points a track reports when it passes them, in time order.
    pub markers: Vec<Marker>,
    channels: BTreeMap<Rc<str>, Channel>,
    numbers: BTreeMap<Rc<str>, NumberChannel>,
}

impl Clip {
    /// A clip with no keys.
    pub fn empty(name: &str) -> Clip {
        Clip {
            name: name.to_owned(),
            length: 0.0,
            looped: false,
            priority: Priority::Core,
            authored_speed: None,
            authored_hip_height: None,
            markers: Vec::new(),
            channels: BTreeMap::new(),
            numbers: BTreeMap::new(),
        }
    }

    /// Reads a clip from its text.
    pub fn parse(source: &str) -> Result<Clip, ParseError> {
        let mut lines = text::lines(source);
        text::header(&mut lines, "placewright-animation")?;
        let mut clip = Clip::empty("Animation");
        // The time and easing of the keyframe being read.
        let mut frame: Option<(f64, Easing)> = None;
        for mut words in lines {
            let line = words.line;
            let first = words.word("a statement")?;
            match first {
                "name" => clip.name = words.word("a name")?.to_owned(),
                "length" => clip.length = words.number("a length")?,
                "looped" => clip.looped = words.boolean("true or false")?,
                "authored-speed" => clip.authored_speed = Some(words.number("a speed")?),
                "authored-hip-height" => {
                    clip.authored_hip_height = Some(words.number("a height")?);
                }
                "priority" => {
                    let name = words.word("a priority")?;
                    let Some(priority) = Priority::from_name(name) else {
                        return error(line, format!("unknown priority `{name}`"));
                    };
                    clip.priority = priority;
                }
                "at" => {
                    let time = words.number("a time")?;
                    let easing = match words.peek() {
                        Some(name) => {
                            words.word("an easing")?;
                            match Easing::from_name(name) {
                                Some(easing) => easing,
                                None => return error(line, format!("unknown easing `{name}`")),
                            }
                        }
                        None => Easing::Linear,
                    };
                    if frame.is_some_and(|(last, _)| time <= last) {
                        return error(line, "a keyframe must come after the one before it");
                    }
                    if time < 0.0 {
                        return error(line, "a keyframe cannot be before the start");
                    }
                    frame = Some((time, easing));
                }
                part => {
                    let Some((time, easing)) = frame else {
                        return error(line, format!("unknown statement `{part}`"));
                    };
                    // A part's name may have spaces, which are written as underscores.
                    let part = &part.replace('_', " ");
                    let (mut angles, mut translation) = ([0.0; 3], [0.0; 3]);
                    while let Some(key) = words.peek() {
                        words.word("a key")?;
                        match key {
                            "rot" => angles = words.vector("an angle")?,
                            "pos" => translation = words.vector("a distance")?,
                            other => return error(line, format!("unknown key `{other}`")),
                        }
                    }
                    let key = Key {
                        time,
                        pose: JointPose::from_degrees(angles, translation),
                        easing,
                    };
                    if !clip.add_key(part, key) {
                        return error(line, format!("`{part}` is posed twice in one keyframe"));
                    }
                    continue;
                }
            }
            words.end()?;
        }
        if clip.length <= 0.0 {
            return error(0, "a clip needs a length above zero");
        }
        if frame.is_some_and(|(last, _)| last > clip.length + 1e-9) {
            return error(0, "the last keyframe is after the end of the clip");
        }
        Ok(clip)
    }

    /// Keys one joint at a time, in time order among its keys. Returns `false`, and
    /// changes nothing, if the joint already has a key at that time or follows curves.
    pub fn add_key(&mut self, part: &str, key: Key) -> bool {
        let empty = || Channel::Keys(Vec::new());
        match self.channels.entry(part.into()).or_insert_with(empty) {
            Channel::Keys(keys) => add(keys, key),
            _ => false,
        }
    }

    /// Makes a joint follow curves, or keys, in place of what it followed.
    pub fn set_channel(&mut self, part: &str, channel: Channel) {
        self.channels.insert(part.into(), channel);
    }

    /// Keys one number of a face's controls, as [`add_key`](Self::add_key) keys a joint.
    pub fn add_number(&mut self, control: &str, key: NumberKey) -> bool {
        let empty = || NumberChannel::Keys(Vec::new());
        match self.numbers.entry(control.into()).or_insert_with(empty) {
            NumberChannel::Keys(keys) => add(keys, key),
            _ => false,
        }
    }

    /// Makes a number of a face's controls follow a curve, or keys.
    pub fn set_number(&mut self, control: &str, channel: NumberChannel) {
        self.numbers.insert(control.into(), channel);
    }

    /// The time of the last key or marker the clip has.
    pub fn end(&self) -> f64 {
        let joints = self.channels.values().map(Channel::end);
        let numbers = self.numbers.values().map(NumberChannel::end);
        let markers = self.markers.iter().map(|marker| marker.time);
        joints.chain(numbers).chain(markers).fold(0.0, f64::max)
    }

    /// How much further than written it moves the joints of a rig that stands this high.
    pub fn scale_for(&self, hip_height: Option<f64>) -> f64 {
        match (hip_height, self.authored_hip_height) {
            (Some(ours), Some(theirs)) if ours > 0.0 && theirs > 0.0 => ours / theirs,
            _ => 1.0,
        }
    }

    /// Whether it moves nothing.
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty() && self.numbers.is_empty()
    }

    /// The names of the parts whose joints the clip moves, in name order.
    pub fn joints(&self) -> impl Iterator<Item = &Rc<str>> {
        self.channels.keys()
    }

    /// The keys of one joint, in time order. `None` for a joint that follows curves.
    pub fn keys(&self, part: &str) -> Option<&[Key]> {
        match self.channels.get(part)? {
            Channel::Keys(keys) => Some(keys),
            Channel::Curves(_) => None,
        }
    }

    /// The pose of one joint at a time, or `None` for a joint the clip does not move.
    pub fn sample(&self, part: &str, time: f64) -> Option<JointPose> {
        self.channels.get(part).map(|channel| channel.at(time))
    }

    /// The pose of every joint the clip moves, at a time.
    pub fn pose_at(&self, time: f64) -> impl Iterator<Item = (&Rc<str>, JointPose)> {
        let channels = self.channels.iter();
        channels.map(move |(part, channel)| (part, channel.at(time)))
    }

    /// Every number of a face's controls the clip moves, at a time.
    pub fn numbers_at(&self, time: f64) -> impl Iterator<Item = (&Rc<str>, f64)> {
        let numbers = self.numbers.iter();
        numbers.map(move |(control, channel)| (control, channel.at(time)))
    }
}
