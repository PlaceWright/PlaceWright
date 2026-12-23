//! Animations as instances: the `KeyframeSequence` or `CurveAnimation` a file or a
//! script holds, read into a [`Clip`], and a clip written as a `KeyframeSequence`.
//!
//! In a `KeyframeSequence`:
//!
//! - Each `Pose` under a `Keyframe`, however deeply nested, keys the joint whose
//!   `Part1` has the pose's name, at the keyframe's time. Its `CFrame` is the joint's
//!   `Transform`. A pose with a `Weight` of 0 does not key its joint: it only holds the
//!   poses below it. The nesting follows the rig's joints and says nothing more.
//! - `PoseEasingDirection` names `In` and `Out` the other way round from
//!   `TweenService`, so `Out` here is `cubic-in` in a clip.
//! - Each `NumberPose` keys the number of a face's controls it is named after.
//! - A keyframe whose name is not `Keyframe` is a named keyframe, and each
//!   `KeyframeMarker` under one a marker with its `Value`.
//!
//! In a `CurveAnimation`:
//!
//! - Each `Folder` is a joint, named after the part it moves and nested as the joints
//!   are. Its `Vector3Curve` named `Position` moves the joint, and its
//!   `EulerRotationCurve` or `RotationCurve` named `Rotation` turns it.
//! - A `FloatCurve` in a folder is the number of a face's controls it is named after.
//! - A `MarkerCurve` named `NamedKeyframeEvent` holds the names of keyframes. Any other
//!   is the marker of its own name, wherever it is.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use placewright_core::{DataModel, Error, InstanceId, Value};

use crate::bundled;
use crate::channel::{Channel, JointCurves, NumberChannel, NumberKey, Turn};
use crate::clip::{Clip, Easing, Key, Marker, Priority};
use crate::curve::{self, FloatKey, MarkerKey, RotationKey, RotationOrder};
use crate::pose::JointPose;

/// The hip height of a standard R15 character, and what the reference still gives for
/// one, which files made when it was so hold. The body is the same size by either.
const STANDARD_HIP_HEIGHT: f64 = 2.0;
const OLDER_HIP_HEIGHT: f64 = 1.35;

/// The property a curve holds its keys in.
pub const KEYS_PROPERTY: &str = "ValuesAndTimes";

/// The name a keyframe has when it was given none.
const UNNAMED: &str = "Keyframe";

/// The `MarkerCurve` that holds the names of keyframes.
const KEYFRAME_NAMES: &str = "NamedKeyframeEvent";

/// What reading an animation left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipReport {
    /// The classes of the instances that say nothing the engine plays, in name order.
    pub ignored_classes: BTreeSet<String>,
    /// Joints posed twice in one keyframe; the first pose was kept. By part name.
    pub doubled: BTreeSet<String>,
}

/// The keys of a `FloatCurve`, in time order.
pub fn float_keys(model: &DataModel, curve: InstanceId) -> Vec<FloatKey> {
    let bytes = model.read(curve).bytes(KEYS_PROPERTY);
    let keys = bytes.and_then(|bytes| curve::read_floats(&bytes));
    keys.unwrap_or_default()
}

/// The keys of a `RotationCurve`, in time order.
pub fn rotation_keys(model: &DataModel, curve: InstanceId) -> Vec<RotationKey> {
    let bytes = model.read(curve).bytes(KEYS_PROPERTY);
    let keys = bytes.and_then(|bytes| curve::read_rotations(&bytes));
    keys.unwrap_or_default()
}

/// The markers of a `MarkerCurve`, in time order.
pub fn marker_keys(model: &DataModel, curve: InstanceId) -> Vec<MarkerKey> {
    let bytes = model.read(curve).bytes(KEYS_PROPERTY);
    let keys = bytes.and_then(|bytes| curve::read_markers(&bytes));
    keys.unwrap_or_default()
}

/// The three curves of a `Vector3Curve` or an `EulerRotationCurve`: the first
/// `FloatCurve` in it named `X`, `Y` and `Z`, where there is one.
pub fn axis_curves(model: &DataModel, curve: InstanceId) -> [Option<InstanceId>; 3] {
    let children = model.children(curve).unwrap_or_default();
    ["X", "Y", "Z"].map(|axis| {
        let mut children = children.iter().copied();
        children.find(|child| {
            model.read(*child).is("FloatCurve") && model.name(*child).is_ok_and(|n| &*n == axis)
        })
    })
}

/// The order an `EulerRotationCurve` turns about its axes in.
pub fn rotation_order(model: &DataModel, curve: InstanceId) -> RotationOrder {
    RotationOrder::from_number(model.read(curve).item("RotationOrder", 0))
}

/// The clip a `KeyframeSequence` or a `CurveAnimation` stands for. Any other instance
/// gives a clip that moves nothing.
pub fn read_clip(model: &DataModel, animation: InstanceId) -> (Clip, ClipReport) {
    let mut clip = Clip::empty(&model.name(animation).unwrap_or_default());
    let mut report = ClipReport::default();
    let of = model.read(animation);
    clip.looped = of.flag("Loop", false);
    let priority = of.item_name("Priority");
    clip.priority = priority
        .and_then(|name| Priority::from_name(&name))
        .unwrap_or_default();
    if of.is("CurveAnimation") {
        read_curves(model, animation, &mut clip, &mut report);
        clip.length = clip.end();
    } else if of.is("KeyframeSequence") {
        let height = of.wide_number("AuthoredHipHeight", 0.0);
        let older = (height - OLDER_HIP_HEIGHT).abs() < 1e-3;
        clip.authored_hip_height = Some(if older { STANDARD_HIP_HEIGHT } else { height });
        read_keyframes(model, animation, &mut clip, &mut report);
    }
    clip.markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    (clip, report)
}

/// The easing of a pose, by its style and direction. `Constant` holds whatever the
/// direction.
fn easing(model: &DataModel, pose: InstanceId) -> Easing {
    let of = model.read(pose);
    let style = of.item_name("EasingStyle").unwrap_or_default();
    let direction = of.item_name("EasingDirection").unwrap_or_default();
    let pick = |ease_in, ease_out, both| match &*direction {
        "Out" => ease_in,
        "InOut" => both,
        _ => ease_out,
    };
    match &*style {
        "Constant" => Easing::Constant,
        "Cubic" | "CubicV2" => pick(Easing::CubicIn, Easing::CubicOut, Easing::CubicInOut),
        "Elastic" => pick(Easing::ElasticIn, Easing::ElasticOut, Easing::ElasticInOut),
        "Bounce" => pick(Easing::BounceIn, Easing::BounceOut, Easing::BounceInOut),
        _ => Easing::Linear,
    }
}

/// The items of `PoseEasingStyle` and `PoseEasingDirection` an easing is written as.
fn easing_items(easing: Easing) -> (&'static str, &'static str) {
    match easing {
        Easing::Linear => ("Linear", "In"),
        Easing::Constant => ("Constant", "In"),
        Easing::CubicIn => ("CubicV2", "Out"),
        Easing::CubicOut => ("CubicV2", "In"),
        Easing::CubicInOut => ("CubicV2", "InOut"),
        Easing::ElasticIn => ("Elastic", "Out"),
        Easing::ElasticOut => ("Elastic", "In"),
        Easing::ElasticInOut => ("Elastic", "InOut"),
        Easing::BounceIn => ("Bounce", "Out"),
        Easing::BounceOut => ("Bounce", "In"),
        Easing::BounceInOut => ("Bounce", "InOut"),
    }
}

fn read_keyframes(
    model: &DataModel,
    sequence: InstanceId,
    clip: &mut Clip,
    report: &mut ClipReport,
) {
    let mut keyframes = Vec::new();
    for child in model.children(sequence).unwrap_or_default() {
        if model.read(child).is("Keyframe") {
            let time = model.read(child).wide_number("Time", 0.0).max(0.0);
            keyframes.push((time, child));
        } else {
            ignore(model, child, report);
        }
    }
    // Keyframes are kept in time order; the file need not be.
    keyframes.sort_by(|a, b| a.0.total_cmp(&b.0));
    clip.length = keyframes.last().map_or(0.0, |(time, _)| *time);

    for (time, keyframe) in keyframes {
        let name = model.name(keyframe).unwrap_or_default();
        if &*name != UNNAMED {
            clip.markers.push(Marker {
                time,
                name: name.to_string(),
                value: None,
            });
        }
        let mut posed: HashSet<Rc<str>> = HashSet::new();
        for id in model.descendants(keyframe).unwrap_or_default() {
            let (of, name) = (model.read(id), model.name(id).unwrap_or_default());
            let class = model.class_name(id).unwrap_or_default();
            match &*class {
                "Pose" if of.number("Weight", 1.0) > 0.0 => {
                    let Some(transform) = of.cframe("CFrame") else {
                        continue;
                    };
                    let key = Key {
                        time,
                        pose: JointPose::from_cframe(&transform),
                        easing: easing(model, id),
                    };
                    if posed.insert(name.clone()) {
                        clip.add_key(&name, key);
                    } else {
                        report.doubled.insert(name.to_string());
                    }
                }
                "NumberPose" if of.number("Weight", 1.0) > 0.0 => {
                    let key = NumberKey {
                        time,
                        value: of.wide_number("Value", 0.0),
                        easing: easing(model, id),
                    };
                    clip.add_number(&name, key);
                }
                "KeyframeMarker" => clip.markers.push(Marker {
                    time,
                    name: name.to_string(),
                    value: Some(of.text("Value").unwrap_or_default().to_string()),
                }),
                "Pose" | "NumberPose" | "Folder" => {}
                _ => ignore(model, id, report),
            }
        }
    }
}

fn ignore(model: &DataModel, id: InstanceId, report: &mut ClipReport) {
    let class = model.class_name(id).unwrap_or_default();
    report.ignored_classes.insert(class.to_string());
}

fn read_curves(model: &DataModel, animation: InstanceId, clip: &mut Clip, report: &mut ClipReport) {
    let axes = |curve| {
        axis_curves(model, curve)
            .map(|axis| axis.map_or_else(Vec::new, |axis| float_keys(model, axis)))
    };
    // What each joint follows: its folder's curves, however the folders are nested.
    let mut joints: BTreeMap<Rc<str>, JointCurves> = BTreeMap::new();
    for id in model.descendants(animation).unwrap_or_default() {
        let name = model.name(id).unwrap_or_default();
        let class = model.class_name(id).unwrap_or_default();
        let holder = model.parent(id).ok().flatten();
        let holder = holder.filter(|holder| *holder != animation);
        let joint = holder.and_then(|holder| model.name(holder).ok());
        match (&*class, joint) {
            ("Folder", _) => {}
            ("Vector3Curve", Some(joint)) if &*name == "Position" => {
                joints.entry(joint).or_default().position = axes(id);
            }
            ("EulerRotationCurve", Some(joint)) if &*name == "Rotation" => {
                let turn = Turn::Angles(axes(id), rotation_order(model, id));
                joints.entry(joint).or_default().rotation = turn;
            }
            ("RotationCurve", Some(joint)) if &*name == "Rotation" => {
                let turn = Turn::Turns(rotation_keys(model, id));
                joints.entry(joint).or_default().rotation = turn;
            }
            ("FloatCurve", _) => {
                let inside_folder = holder.is_some_and(|holder| model.read(holder).is("Folder"));
                let keys = float_keys(model, id);
                if inside_folder && !keys.is_empty() {
                    clip.set_number(&name, NumberChannel::Curve(keys));
                }
            }
            ("MarkerCurve", _) => {
                for marker in marker_keys(model, id) {
                    clip.markers.push(if &*name == KEYFRAME_NAMES {
                        Marker {
                            time: marker.time,
                            name: marker.value,
                            value: None,
                        }
                    } else {
                        Marker {
                            time: marker.time,
                            name: name.to_string(),
                            value: Some(marker.value),
                        }
                    });
                }
            }
            _ => ignore(model, id, report),
        }
    }
    for (joint, curves) in joints {
        clip.set_channel(&joint, Channel::Curves(Box::new(curves)));
    }
}

/// Builds a `KeyframeSequence` that plays as a clip of keyframes does, with no parent.
/// The poses are nested as the joints of the default rig are; a joint it does not have
/// is under the first pose. A joint that follows curves is left out.
pub fn build_sequence(model: &mut DataModel, clip: &Clip) -> Result<InstanceId, Error> {
    let item = |model: &DataModel, name: &str, item: &str| {
        let found = model.class_db().enum_item(name, item)?;
        Some(Value::enum_item(name, found.value))
    };
    let sequence = model.create("KeyframeSequence")?;
    model.set(sequence, "Name", Value::string(clip.name.as_str()))?;
    model.set(sequence, "Loop", Value::Bool(clip.looped))?;
    if let Some(priority) = item(model, "AnimationPriority", clip.priority.name()) {
        model.set(sequence, "Priority", priority)?;
    }
    if let Some(height) = clip.authored_hip_height {
        model.set(sequence, "AuthoredHipHeight", Value::Number(height))?;
    }

    // Everything keyed at one time is in one keyframe.
    let mut times: Vec<f64> = clip.markers.iter().map(|marker| marker.time).collect();
    let mut keyed: Vec<(&Rc<str>, &[Key])> = Vec::new();
    for joint in clip.joints() {
        if let Some(keys) = clip.keys(joint) {
            times.extend(keys.iter().map(|key| key.time));
            keyed.push((joint, keys));
        }
    }
    times.push(clip.length);
    times.sort_by(f64::total_cmp);
    times.dedup();

    let above: BTreeMap<String, String> = bundled::default_rig()
        .map(|rig| {
            rig.joints
                .into_iter()
                .map(|j| (j.child, j.parent))
                .collect()
        })
        .unwrap_or_default();
    for time in times {
        let keyframe = model.create("Keyframe")?;
        model.set(keyframe, "Time", Value::Number(time))?;
        for marker in clip.markers.iter().filter(|marker| marker.time == time) {
            let name = Value::string(marker.name.as_str());
            match &marker.value {
                None => model.set(keyframe, "Name", name)?,
                Some(value) => {
                    let held = model.create("KeyframeMarker")?;
                    model.set(held, "Name", name)?;
                    model.set(held, "Value", Value::string(value.as_str()))?;
                    model.set_parent(held, Some(keyframe))?;
                }
            }
        }
        let mut poses: BTreeMap<String, InstanceId> = BTreeMap::new();
        for (joint, keys) in &keyed {
            let Some(key) = keys.iter().find(|key| key.time == time) else {
                continue;
            };
            let pose = pose_under(model, keyframe, &mut poses, &above, joint, 0)?;
            model.set(pose, "Weight", Value::Number(1.0))?;
            model.set(pose, "CFrame", Value::CFrame(key.pose.to_cframe()))?;
            let (style, direction) = easing_items(key.easing);
            for (property, name) in [("EasingStyle", style), ("EasingDirection", direction)] {
                if let Some(value) = item(model, &format!("Pose{property}"), name) {
                    model.set(pose, property, value)?;
                }
            }
        }
        model.set_parent(keyframe, Some(sequence))?;
    }
    Ok(sequence)
}

/// The most joints from a rig's root to a part that a pose is nested.
const DEEPEST: usize = 16;

/// The pose of a part in a keyframe, made with every pose above it where they are not
/// there yet. One made only to hold others weighs nothing.
fn pose_under(
    model: &mut DataModel,
    keyframe: InstanceId,
    poses: &mut BTreeMap<String, InstanceId>,
    above: &BTreeMap<String, String>,
    part: &str,
    deep: usize,
) -> Result<InstanceId, Error> {
    if let Some(pose) = poses.get(part) {
        return Ok(*pose);
    }
    let parent = match above.get(part).filter(|_| deep < DEEPEST) {
        Some(holder) => pose_under(model, keyframe, poses, above, holder, deep + 1)?,
        None => keyframe,
    };
    let pose = model.create("Pose")?;
    model.set(pose, "Name", Value::string(part))?;
    model.set(pose, "Weight", Value::Number(0.0))?;
    model.set_parent(pose, Some(parent))?;
    poses.insert(part.to_owned(), pose);
    Ok(pose)
}

/// The first animation in a tree, in tree order: a `KeyframeSequence`, a
/// `CurveAnimation` or an `AnimationGraphDefinition`.
pub fn find_animation(model: &DataModel, under: InstanceId) -> Option<InstanceId> {
    let all = model.descendants(under).ok()?;
    all.into_iter()
        .find(|id| model.read(*id).is("AnimationClip"))
}
