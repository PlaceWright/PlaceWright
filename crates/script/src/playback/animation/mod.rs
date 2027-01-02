//! Animation as scripts see it: `Animator` and the `AnimationTrack`s it gives, the
//! animations a script builds or fetches as instances, and the part of a step that
//! advances every track and poses the joints.
//!
//! - [`library`]: the clips there are, by the id an `Animation` names, and those that
//!   are still on their way.
//! - [`tracks`]: the tracks of each `Animator`, and the step.
//! - [`methods`]: what scripts call on an `Animator` and a track.
//! - [`providers`]: `KeyframeSequenceProvider` and `AnimationClipProvider`.
//! - [`keyframes`]: `KeyframeSequence`, `Keyframe` and `Pose`.
//! - [`curves`]: the curve classes and the values they are made of.
//! - [`ik`]: what scripts call on an `IKControl`.
//! - [`rig_description`]: the joints a rig's descriptions name, and its fingers.
//! - [`formulas`] and [`pins`]: the expressions of an animation graph, and the inputs
//!   of its nodes.

mod curve_keys;
mod curves;
mod formulas;
mod ik;
mod keyframes;
mod library;
mod methods;
mod pins;
mod providers;
mod rig_description;
mod tracks;
mod value_curve;

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::description::{BODY, HAND};
use placewright_rig::graph::NODE_CLASS;

use crate::runtime::call::{guard, share_method, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;

pub(crate) use library::{feed, loaded, take_wanted};
pub use library::{AnimationAsset, ClipTree};
pub(crate) use pins::was_set;
pub(crate) use providers::register_yielding;
pub use tracks::TrackMirror;
pub(crate) use tracks::{mirror, poses, step, tracks_of, AnimationState, Whose};

const ANIMATOR: &str = "Animator";
const CONTROLLER: &str = "AnimationController";
const HUMANOID: &str = "Humanoid";
const TRACK: &str = "AnimationTrack";
const CONTROL: &str = "IKControl";
const PRIORITY_ENUM: &str = "AnimationPriority";
const KEYFRAMES: &str = "KeyframeSequenceProvider";
const CLIPS: &str = "AnimationClipProvider";

/// The methods only some classes have, with a class that has each.
pub(crate) const METHODS: [(&str, &str); 97] = [
    ("LoadAnimation", ANIMATOR),
    ("LoadAnimation", CONTROLLER),
    ("LoadAnimation", HUMANOID),
    ("loadAnimation", HUMANOID),
    ("GetPlayingAnimationTracks", ANIMATOR),
    ("GetPlayingAnimationTracks", CONTROLLER),
    ("GetPlayingAnimationTracks", HUMANOID),
    ("GetTrackByAnimationId", ANIMATOR),
    ("ApplyJointVelocities", ANIMATOR),
    ("StepAnimations", ANIMATOR),
    ("Play", TRACK),
    ("Stop", TRACK),
    ("AdjustSpeed", TRACK),
    ("AdjustWeight", TRACK),
    ("GetMarkerReachedSignal", TRACK),
    ("GetTimeOfKeyframe", TRACK),
    ("GetParameter", TRACK),
    ("SetParameter", TRACK),
    ("GetParameterDefaults", TRACK),
    ("RegisterKeyframeSequence", KEYFRAMES),
    ("RegisterActiveKeyframeSequence", KEYFRAMES),
    ("GetKeyframeSequenceAsync", KEYFRAMES),
    ("GetAnimations", KEYFRAMES),
    ("GetAnimationsAsync", KEYFRAMES),
    ("RegisterAnimationClip", CLIPS),
    ("RegisterActiveAnimationClip", CLIPS),
    ("GetAnimationClipAsync", CLIPS),
    ("GetAnimations", CLIPS),
    ("GetAnimationsAsync", CLIPS),
    ("AddKeyframe", "KeyframeSequence"),
    ("GetKeyframes", "KeyframeSequence"),
    ("RemoveKeyframe", "KeyframeSequence"),
    ("AddMarker", "Keyframe"),
    ("GetMarkers", "Keyframe"),
    ("RemoveMarker", "Keyframe"),
    ("AddPose", "Keyframe"),
    ("GetPoses", "Keyframe"),
    ("RemovePose", "Keyframe"),
    ("AddSubPose", "Pose"),
    ("GetSubPoses", "Pose"),
    ("RemoveSubPose", "Pose"),
    ("GetKeyAtIndex", "FloatCurve"),
    ("GetKeyAtIndex", "RotationCurve"),
    ("GetKeyIndicesAtTime", "FloatCurve"),
    ("GetKeyIndicesAtTime", "RotationCurve"),
    ("GetKeys", "FloatCurve"),
    ("GetKeys", "RotationCurve"),
    ("GetValueAtTime", "FloatCurve"),
    ("GetValueAtTime", "RotationCurve"),
    ("GetValueAtTime", "Vector3Curve"),
    ("InsertKey", "FloatCurve"),
    ("InsertKey", "RotationCurve"),
    ("RemoveKeyAtIndex", "FloatCurve"),
    ("RemoveKeyAtIndex", "RotationCurve"),
    ("SetKeys", "FloatCurve"),
    ("SetKeys", "RotationCurve"),
    ("GetKeyAtIndex", "ValueCurve"),
    ("GetKeyIndicesAtTime", "ValueCurve"),
    ("GetKeys", "ValueCurve"),
    ("GetValueAtTime", "ValueCurve"),
    ("GetValueAtTime", "CompositeValueCurve"),
    ("GetComponentCurves", "CompositeValueCurve"),
    ("InsertKey", "ValueCurve"),
    ("InsertKeyValue", "ValueCurve"),
    ("RemoveKeyAtIndex", "ValueCurve"),
    ("SetKeys", "ValueCurve"),
    ("X", "Vector3Curve"),
    ("X", "EulerRotationCurve"),
    ("Y", "Vector3Curve"),
    ("Y", "EulerRotationCurve"),
    ("Z", "Vector3Curve"),
    ("Z", "EulerRotationCurve"),
    ("GetAnglesAtTime", "EulerRotationCurve"),
    ("GetRotationAtTime", "EulerRotationCurve"),
    ("GetMarkerAtIndex", "MarkerCurve"),
    ("GetMarkers", "MarkerCurve"),
    ("InsertMarkerAtTime", "MarkerCurve"),
    ("RemoveMarkerAtIndex", "MarkerCurve"),
    ("AddInputPin", NODE_CLASS),
    ("GetOrderedInputPinNames", NODE_CLASS),
    ("RemoveInputPin", NODE_CLASS),
    ("SetOrderedInputPinNames", NODE_CLASS),
    ("GetJointFromName", BODY),
    ("GetJointNames", BODY),
    ("GetR15JointNames", BODY),
    ("GetR6JointNames", BODY),
    ("GetFingerControl", HAND),
    ("GetFingerTip", HAND),
    ("SetFingerControl", HAND),
    ("SetFingerTip", HAND),
    ("GetChainCount", CONTROL),
    ("GetChainLength", CONTROL),
    ("GetNodeLocalCFrame", CONTROL),
    ("GetNodeWorldCFrame", CONTROL),
    ("GetRawFinalTarget", CONTROL),
    ("GetSmoothedFinalTarget", CONTROL),
    ("Solve", CONTROL),
];

/// The signals this module fires, by the class of the instance that has them.
pub(crate) const SIGNALS: &[(&str, &[&str])] = &[
    (TRACK, &["Stopped", "Ended", "DidLoop", "KeyframeReached"]),
    (ANIMATOR, &[PLAYED]),
    (CONTROLLER, &[PLAYED]),
    (HUMANOID, &[PLAYED]),
    (NODE_CLASS, &[pins::CHANGED]),
];

const PLAYED: &str = "AnimationPlayed";

/// A property of one of the animation classes that is worked out when it is read, or
/// that has a value before anything gave it one. `None` for any other.
pub(crate) fn worked_out(model: &DataModel, id: InstanceId, property: &str) -> Option<Value> {
    // By name first: every read a script makes comes this way.
    let of = model.read(id);
    match property {
        "Length" => {
            if of.is("AnimationClip") {
                return Some(Value::Number(
                    placewright_rig::read_clip(model, id).0.length,
                ));
            }
            curves::length(model, id).map(|keys| Value::Int(keys as i64))
        }
        "ValueType" if of.is("ValueCurve") => Some(value_curve::value_type(model, id)),
        "Looped" if of.is(TRACK) && of.stored(property).is_none() => Some(Value::Bool(false)),
        "Priority" if of.is(TRACK) && of.stored(property).is_none() => {
            tracks::priority_value(model, placewright_rig::Priority::Action)
        }
        "EvaluationThrottled" if of.is(ANIMATOR) => Some(Value::Bool(false)),
        "RootMotion" if of.is(ANIMATOR) => Some(Value::CFrame(CFrame::IDENTITY)),
        "RootMotionWeight" if of.is(ANIMATOR) => Some(Value::Number(0.0)),
        _ => None,
    }
}

/// What a method does, given the instance it was called on.
type Call = fn(&Lua, &Rc<Shared>, InstanceId, &Args) -> mlua::Result<LuaValue>;

/// Adds methods to the table the glue wraps. Each is of the classes [`METHODS`] gives
/// its name. What one changed in the tree is delivered when it returns.
fn add(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    list: &[(&'static str, Call)],
) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    for &(name, call) in list {
        let named = METHODS.iter().filter(|(method, _)| *method == name);
        let classes: Vec<&'static str> = named.map(|(_, class)| *class).collect();
        let of = classes.clone();
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            let id = args.this_of_any(&s, &classes)?;
            let result = call(lua, &s, id, &args)?;
            flush_if_immediate(&s);
            Ok(result)
        })?;
        share_method(lua, shared, &methods, name, of, function)?;
    }
    Ok(())
}

/// A list of values as a table scripts index from 1.
fn array(lua: &Lua, items: impl IntoIterator<Item = LuaValue>) -> mlua::Result<LuaValue> {
    let table = lua.create_table()?;
    for item in items {
        table.raw_push(item)?;
    }
    Ok(LuaValue::Table(table))
}

/// Instances as a table scripts index from 1.
fn instances(lua: &Lua, shared: &Shared, ids: &[InstanceId]) -> mlua::Result<LuaValue> {
    let ids = ids.iter().map(|id| shared.instance(lua, *id));
    array(lua, ids.collect::<mlua::Result<Vec<_>>>()?)
}

/// Adds every method of the animation classes to the table the glue wraps, the values
/// curves are made of, and the development library.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    methods::register(lua, shared, raw, libraries)?;
    providers::register(lua, shared, raw)?;
    keyframes::register(lua, shared, raw)?;
    pins::register(lua, shared, raw)?;
    rig_description::register(lua, shared, raw)?;
    ik::register(lua, shared, raw)?;
    curves::register(lua, shared, raw)
}

/// No results.
fn nothing() -> mlua::Result<LuaValue> {
    Ok(LuaValue::Nil)
}
