//! Reads an animation saved from Roblox Studio, a `KeyframeSequence` in a model file,
//! into a [`Clip`].
//!
//! - The first `KeyframeSequence` in the file, in file order, is the animation. Its
//!   name, `Loop` and `Priority` become the clip's; its length is the time of its last
//!   `Keyframe`.
//! - Each `Pose` under a keyframe, however deeply nested, keys the joint whose `Part1`
//!   has the pose's name, at the keyframe's time. Its `CFrame` is the joint's
//!   `Transform`. A pose with a `Weight` of 0 does not key its joint: it only holds the
//!   poses below it. The nesting follows the rig's joints and says nothing more.
//! - A pose's `EasingStyle` and `EasingDirection` shape the way from it to the joint's
//!   next key. `PoseEasingDirection` names `In` and `Out` the other way round from
//!   `TweenService`, so `Out` here is `cubic-in` in a clip.
//! - A keyframe whose name is not `Keyframe` is a named keyframe, and each
//!   `KeyframeMarker` under a keyframe a marker with its `Value`; both become the
//!   clip's markers.
//! - The `Folder`s that hold `NumberPose`s, which drive a face's controls, are left
//!   out with everything in them, and so is `AnimationRigData`; the report lists their
//!   classes.
//!
//! A `CurveAnimation` is refused with [`AnimationError::CurveAnimation`].

use std::collections::{BTreeSet, HashSet};
use std::fmt;

use placewright_classdata::names;
use placewright_core::value::CFrame;
use placewright_rig::{Clip, Easing, JointPose, Key, Marker, Priority};
use rbx_dom_weak::{Instance, WeakDom};
use rbx_types::{Ref, Variant};

use crate::{detect, read, Format};

/// The asset id and the file that a program's `--animation <id>=<file>` gives, from
/// what follows the flag, or how to write it.
pub fn animation_flag(given: Option<&String>) -> Result<(&str, &str), &'static str> {
    given
        .and_then(|pair| pair.split_once('='))
        .ok_or("`--animation` needs <id>=<file>, such as rbxassetid://1=walk.rbxm")
}

/// An animation file that could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnimationError {
    /// The bytes are neither a binary nor an XML model file.
    UnknownFormat,
    /// The file is damaged.
    Malformed {
        /// The format it claims to be in.
        format: Format,
        /// What the reader reported.
        message: String,
    },
    /// The file holds no `KeyframeSequence`, but a `CurveAnimation`, which is not
    /// read yet.
    CurveAnimation,
    /// The file holds no animation.
    NoAnimation,
    /// The `KeyframeSequence` has no keyframe.
    NoKeyframes,
}

impl fmt::Display for AnimationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AnimationError::UnknownFormat => {
                write!(f, "not a model file: it is neither binary nor XML")
            }
            AnimationError::Malformed { format, message } => {
                let format = match format {
                    Format::Binary => "binary",
                    Format::Xml => "XML",
                };
                write!(f, "malformed {format} model file: {message}")
            }
            AnimationError::CurveAnimation => write!(
                f,
                "the file holds a CurveAnimation, which is not supported yet; \
                 save the animation as a KeyframeSequence"
            ),
            AnimationError::NoAnimation => write!(f, "the file holds no KeyframeSequence"),
            AnimationError::NoKeyframes => write!(f, "the KeyframeSequence has no keyframe"),
        }
    }
}

impl std::error::Error for AnimationError {}

/// What reading an animation left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnimationReport {
    /// The classes of the instances under a keyframe or the sequence that were left
    /// out, each once, in name order.
    pub ignored_classes: BTreeSet<String>,
    /// Joints posed twice in one keyframe; the first pose was kept. By part name.
    pub doubled: BTreeSet<String>,
}

/// Reads an animation file, binary or XML. See [`read_animation_with_report`].
pub fn read_animation(bytes: &[u8]) -> Result<Clip, AnimationError> {
    read_animation_with_report(bytes).map(|(clip, _)| clip)
}

/// Reads an animation file, binary or XML, into a clip, and says what it left out.
pub fn read_animation_with_report(bytes: &[u8]) -> Result<(Clip, AnimationReport), AnimationError> {
    let format = detect(bytes).ok_or(AnimationError::UnknownFormat)?;
    let dom =
        read(bytes, format).map_err(|message| AnimationError::Malformed { format, message })?;
    let Some(sequence) = find(&dom, "KeyframeSequence") else {
        return Err(if find(&dom, "CurveAnimation").is_some() {
            AnimationError::CurveAnimation
        } else {
            AnimationError::NoAnimation
        });
    };
    convert(&dom, sequence)
}

/// The first instance of a class, depth first in file order.
fn find<'a>(dom: &'a WeakDom, class: &str) -> Option<&'a Instance> {
    let mut stack: Vec<Ref> = dom.root().children().iter().rev().copied().collect();
    while let Some(referent) = stack.pop() {
        let instance = dom.get_by_ref(referent)?;
        if instance.class == class {
            return Some(instance);
        }
        stack.extend(instance.children().iter().rev());
    }
    None
}

/// A property, or the class default the reflection database gives when the file
/// does not state it.
fn property<'a>(instance: &'a Instance, name: &str) -> Option<&'a Variant> {
    if let Some(value) = instance.properties.get(&name.into()) {
        return Some(value);
    }
    let database = names::database();
    let class = database.classes.get(instance.class.as_str())?;
    database.find_default_property(class, name)
}

fn number(instance: &Instance, name: &str) -> Option<f64> {
    match property(instance, name)? {
        Variant::Float32(n) => Some(f64::from(*n)),
        Variant::Float64(n) => Some(*n),
        Variant::Int32(n) => Some(f64::from(*n)),
        _ => None,
    }
}

/// The name of an enum property's item.
fn enum_name(instance: &Instance, property_name: &str, enum_name: &str) -> Option<&'static str> {
    let Variant::Enum(item) = property(instance, property_name)? else {
        return None;
    };
    let value = item.to_u32();
    let database = names::database();
    let items = &database.enums.get(enum_name)?.items;
    items
        .iter()
        .find(|(_, number)| **number == value)
        .map(|(name, _)| *name)
}

fn frame(value: &Variant) -> Option<CFrame> {
    let Variant::CFrame(cf) = value else {
        return None;
    };
    let row = |v: rbx_types::Vector3| [v.x, v.y, v.z];
    Some(CFrame {
        position: row(cf.position),
        rotation: [
            row(cf.orientation.x),
            row(cf.orientation.y),
            row(cf.orientation.z),
        ],
    })
}

/// The clip's easing for a pose's style and direction.
///
/// `PoseEasingDirection` uses `In` and `Out` the other way round from `TweenService`
/// and our clips: its `Out` applies the curve forwards, which is an ease in.
/// `Constant` holds whatever the direction.
fn easing(pose: &Instance) -> Easing {
    let style = enum_name(pose, "EasingStyle", "PoseEasingStyle").unwrap_or("Linear");
    let direction = enum_name(pose, "EasingDirection", "PoseEasingDirection").unwrap_or("In");
    let pick = |ease_in, ease_out, both| match direction {
        "Out" => ease_in,
        "InOut" => both,
        _ => ease_out,
    };
    match style {
        "Constant" => Easing::Constant,
        "Cubic" | "CubicV2" => pick(Easing::CubicIn, Easing::CubicOut, Easing::CubicInOut),
        "Elastic" => pick(Easing::ElasticIn, Easing::ElasticOut, Easing::ElasticInOut),
        "Bounce" => pick(Easing::BounceIn, Easing::BounceOut, Easing::BounceInOut),
        _ => Easing::Linear,
    }
}

fn convert(dom: &WeakDom, sequence: &Instance) -> Result<(Clip, AnimationReport), AnimationError> {
    let mut clip = Clip::empty(&sequence.name);
    let mut report = AnimationReport::default();
    if let Some(Variant::Bool(looped)) = property(sequence, "Loop") {
        clip.looped = *looped;
    }
    if let Some(priority) = enum_name(sequence, "Priority", "AnimationPriority") {
        clip.priority = Priority::from_name(priority).unwrap_or_default();
    }

    let mut keyframes: Vec<(f64, &Instance)> = Vec::new();
    for child in sequence
        .children()
        .iter()
        .filter_map(|r| dom.get_by_ref(*r))
    {
        if child.class == "Keyframe" {
            let time = number(child, "Time").unwrap_or(0.0);
            keyframes.push((if time.is_finite() { time.max(0.0) } else { 0.0 }, child));
        } else {
            report.ignored_classes.insert(child.class.to_string());
        }
    }
    if keyframes.is_empty() {
        return Err(AnimationError::NoKeyframes);
    }
    // Keyframes are kept in time order; the file need not be.
    keyframes.sort_by(|a, b| a.0.total_cmp(&b.0));
    clip.length = keyframes.last().map_or(0.0, |(time, _)| *time);

    for (time, keyframe) in keyframes {
        if keyframe.name != "Keyframe" {
            clip.markers.push(Marker {
                time,
                name: keyframe.name.clone(),
                value: None,
            });
        }
        let mut posed: HashSet<&str> = HashSet::new();
        let mut stack: Vec<Ref> = keyframe.children().iter().rev().copied().collect();
        while let Some(referent) = stack.pop() {
            let Some(instance) = dom.get_by_ref(referent) else {
                continue;
            };
            match instance.class.as_str() {
                "Pose" => {
                    stack.extend(instance.children().iter().rev());
                    if number(instance, "Weight").unwrap_or(1.0) <= 0.0 {
                        continue;
                    }
                    let Some(transform) = property(instance, "CFrame").and_then(frame) else {
                        continue;
                    };
                    if !posed.insert(&instance.name) {
                        report.doubled.insert(instance.name.clone());
                        continue;
                    }
                    let key = Key {
                        time,
                        pose: JointPose::from_cframe(&transform),
                        easing: easing(instance),
                    };
                    clip.add_key(&instance.name, key);
                }
                "KeyframeMarker" => {
                    let value = match property(instance, "Value") {
                        Some(Variant::String(text)) => text.clone(),
                        _ => String::new(),
                    };
                    clip.markers.push(Marker {
                        time,
                        name: instance.name.clone(),
                        value: Some(value),
                    });
                }
                other => {
                    report.ignored_classes.insert(other.to_owned());
                }
            }
        }
    }
    Ok((clip, report))
}
