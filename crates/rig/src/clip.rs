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
//! at <seconds> [linear | constant | cubic-in | cubic-out | cubic-in-out]
//!   <Part> [rot <x y z>] [pos <x y z>]
//! ```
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
}

impl Easing {
    fn from_name(name: &str) -> Option<Easing> {
        Some(match name {
            "linear" => Easing::Linear,
            "constant" => Easing::Constant,
            "cubic-in" => Easing::CubicIn,
            "cubic-out" => Easing::CubicOut,
            "cubic-in-out" => Easing::CubicInOut,
            _ => return None,
        })
    }

    /// How far along the way the pose is when `t` of the time has passed, 0 to 1.
    pub fn apply(self, t: f64) -> f64 {
        match self {
            Easing::Linear => t,
            Easing::Constant => 0.0,
            Easing::CubicIn => t * t * t,
            Easing::CubicOut => 1.0 - (1.0 - t).powi(3),
            Easing::CubicInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
                }
            }
        }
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

/// One animation: for each joint it moves, that joint's keys in time order.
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
    channels: BTreeMap<Rc<str>, Vec<Key>>,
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
            channels: BTreeMap::new(),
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
                    let (mut angles, mut translation) = ([0.0; 3], [0.0; 3]);
                    while let Some(key) = words.peek() {
                        words.word("a key")?;
                        match key {
                            "rot" => angles = words.vector("an angle")?,
                            "pos" => translation = words.vector("a distance")?,
                            other => return error(line, format!("unknown key `{other}`")),
                        }
                    }
                    let keys = clip.channels.entry(part.into()).or_default();
                    if keys.last().is_some_and(|last: &Key| last.time >= time) {
                        return error(line, format!("`{part}` is posed twice in one keyframe"));
                    }
                    keys.push(Key {
                        time,
                        pose: JointPose::from_degrees(angles, translation),
                        easing,
                    });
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

    /// The names of the parts whose joints the clip moves, in name order.
    pub fn joints(&self) -> impl Iterator<Item = &Rc<str>> {
        self.channels.keys()
    }

    /// The keys of one joint, in time order.
    pub fn keys(&self, part: &str) -> Option<&[Key]> {
        self.channels.get(part).map(Vec::as_slice)
    }

    /// The pose of one joint at a time, or `None` for a joint the clip does not move.
    pub fn sample(&self, part: &str, time: f64) -> Option<JointPose> {
        self.channels.get(part).map(|keys| sample(keys, time))
    }

    /// The pose of every joint the clip moves, at a time.
    pub fn pose_at(&self, time: f64) -> impl Iterator<Item = (&Rc<str>, JointPose)> {
        self.channels
            .iter()
            .map(move |(part, keys)| (part, sample(keys, time)))
    }
}

fn sample(keys: &[Key], time: f64) -> JointPose {
    let next = keys.partition_point(|key| key.time <= time);
    let Some(after) = keys.get(next) else {
        return keys.last().map_or(JointPose::REST, |key| key.pose);
    };
    let Some(before) = next.checked_sub(1).and_then(|index| keys.get(index)) else {
        return after.pose;
    };
    let span = after.time - before.time;
    let t = if span > 0.0 {
        (time - before.time) / span
    } else {
        1.0
    };
    before.pose.lerp(&after.pose, before.easing.apply(t))
}
