//! The tracks of each `Animator`, and the step that advances them and poses the joints.
//!
//! The playing itself is `placewright_rig::Animator`. This module keeps one for each
//! `Animator` instance that has loaded a track, and keeps each `AnimationTrack`
//! instance's properties in step with its track.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use placewright_core::value::asset::canonical;
use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::ik::Controls;
use placewright_rig::{
    Animator, Clip, Marker, Posed, Priority, Track, TrackEvent, TrackId, DEFAULT_FADE,
};

use super::library::{Found, Library};
use super::{ANIMATOR, HUMANOID, PLAYED, PRIORITY_ENUM, TRACK};
use crate::instance::set_if_changed;
use crate::runtime::call::{fail, or_fail};
use crate::runtime::signal::fire;
use crate::runtime::{OutputLevel, Shared};

mod graph;
mod loading;
mod mirror;
mod mood;

pub(super) use graph::defaults as graph_defaults;
pub(super) use loading::{clip_came, load};
pub(crate) use mirror::{mirror, tracks_of, Whose};

/// The number of the `HumanoidRigType` item whose rigs are scaled: `R15`.
const R15: u32 = 1;

/// How many steps pass between looks for tracks nobody can play again.
const SWEEP: u32 = 64;

/// One track of a player and the `AnimationTrack` instance scripts hold for it.
struct Handle {
    id: TrackId,
    instance: InstanceId,
    /// The id it was loaded by, which its `Animation` may not have any more.
    animation: String,
    /// The `TimePosition` last written to the instance. If the instance holds
    /// another, a script set it.
    written_time: f64,
    /// What the instance's own number of changes was when it was last read, and what the
    /// track had from it.
    read: Option<(u32, bool, Priority)>,
    /// How both were when all of the track was last written. While they are still so
    /// there is nothing to read or to write.
    settled: Option<Settled>,
    /// The id of the clip it waits for.
    waits: Option<String>,
    /// Whether nobody could play it when that was last looked at.
    idle: bool,
    /// What `SetParameter` set.
    parameters: BTreeMap<String, Value>,
    /// For a track of a graph.
    graph: Option<graph::GraphHandle>,
}

/// How a track and its instance are, as far as each follows the other.
#[derive(Clone, Copy, PartialEq)]
struct Settled {
    /// The instance's own number of changes.
    edits: u32,
    playing: bool,
    looped: bool,
    priority: Priority,
    /// The time, the speed, the weight and the weight it fades towards.
    numbers: [f64; 4],
}

impl Settled {
    fn of(model: &DataModel, track: &Track, instance: InstanceId) -> Option<Settled> {
        Some(Settled {
            edits: model.edits(instance).ok()?,
            playing: track.playing,
            looped: track.looped,
            priority: track.priority,
            numbers: [track.time, track.speed, track.weight, track.target],
        })
    }
}

/// The tracks of one `Animator` instance.
#[derive(Default)]
struct Player {
    mixer: Animator,
    handles: Vec<Handle>,
    posed: Posed,
    /// For an `Animator` that follows one on another side: the track standing for
    /// each of that side's tracks, by its key, with the content it plays.
    mirrored: HashMap<u32, (TrackId, String)>,
}

/// What one track of an `Animator` is doing, so that a copy of the `Animator` on the
/// other side of the wire can play the same: the sides tell each other which tracks
/// play, not how each joint is posed.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackMirror {
    /// Names the track among those of its `Animator`, for as long as it lives.
    pub key: u32,
    /// The `AnimationId` of the track's `Animation`, as the clip is kept under.
    pub animation: String,
    pub playing: bool,
    pub looped: bool,
    pub priority: Priority,
    /// Seconds into the clip.
    pub time: f64,
    pub speed: f64,
    /// The weight now, the weight it fades towards, and how fast, in weight per second.
    pub weight: f64,
    pub target: f64,
    pub fade_rate: f64,
    /// The parameters of its graph that a script has set.
    pub parameters: Vec<(String, Value)>,
}

/// Every clip scripts can load, and every `Animator` that has loaded one.
pub(crate) struct AnimationState {
    pub(super) library: Library,
    players: RefCell<BTreeMap<InstanceId, Player>>,
    /// The `IKControl`s, which pose joints over what the tracks gave them.
    pub(super) controls: RefCell<Controls>,
    /// For each `AnimationTrack` instance, its `Animator` instance and its track.
    tracks: RefCell<HashMap<InstanceId, (InstanceId, TrackId)>>,
    /// Counts steps to the next [`sweep`].
    steps: Cell<u32>,
    /// The threads that wait for an animation, by its id.
    pub(super) waiting: RefCell<HashMap<String, Vec<super::providers::Waiting>>>,
}

impl AnimationState {
    /// The `Animator` of each track that is of use to someone.
    pub(crate) fn animators_used(&self, is_used: impl Fn(InstanceId) -> bool) -> Vec<InstanceId> {
        let tracks = self.tracks.borrow();
        let used = tracks.iter().filter(|(track, _)| is_used(**track));
        used.map(|(_, (animator, _))| *animator).collect()
    }

    /// A state that knows the bundled clips.
    pub(crate) fn new() -> mlua::Result<AnimationState> {
        Ok(AnimationState {
            library: Library::new()?,
            players: RefCell::default(),
            controls: RefCell::default(),
            tracks: RefCell::default(),
            steps: Cell::new(0),
            waiting: RefCell::default(),
        })
    }

    /// Every `Animator` that has loaded a track and is still there.
    pub(crate) fn animators(&self) -> Vec<InstanceId> {
        self.players.borrow().keys().copied().collect()
    }

    /// Every `Animator` whose rig an `IKControl` posed in the last step.
    pub(crate) fn animators_controlled(&self) -> Vec<InstanceId> {
        self.controls.borrow().animators().to_vec()
    }

    /// Makes a clip loadable under a content name, in place of any it had.
    pub(crate) fn add_clip(&self, name: &str, clip: Clip) {
        self.library.add(name, clip.into());
    }
}

pub(super) fn priority_value(model: &DataModel, priority: Priority) -> Option<Value> {
    let item = model.class_db().enum_item(PRIORITY_ENUM, priority.name())?;
    Some(Value::enum_item(PRIORITY_ENUM, item.value))
}

/// Takes what a script set on the track's instance since the last write:
/// `TimePosition`, `Looped` and `Priority`.
fn read_back(model: &DataModel, mixer: &mut Animator, handle: &mut Handle) {
    let Some(track) = mixer.track_mut(handle.id) else {
        return;
    };
    if handle.settled.is_some() && handle.settled == Settled::of(model, track, handle.instance) {
        return;
    }
    let of = model.read(handle.instance);
    match of.any_number("TimePosition") {
        Some(time) if time != handle.written_time && time.is_finite() => track.seek(time),
        _ => {}
    }
    track.looped = of.flag("Looped", track.looped);
    let priority = of.item_name("Priority");
    if let Some(priority) = priority.and_then(|name| Priority::from_name(&name)) {
        track.priority = priority;
    }
    let edits = model.edits(handle.instance).ok();
    handle.read = edits.map(|edits| (edits, track.looped, track.priority));
}

/// Writes the track's state to its instance. The properties scripts cannot set are
/// written past that check; `TimePosition` moves every step and is written quietly.
fn write(model: &mut DataModel, mixer: &Animator, handle: &mut Handle) {
    let Some(track) = mixer.track(handle.id) else {
        return;
    };
    let instance = handle.instance;
    let now = Settled::of(model, track, instance);
    if handle.settled.is_some() && handle.settled == now {
        return;
    }
    // What was set since the instance was read is still to be read.
    let read = handle.read;
    let heard = read.filter(|(edits, ..)| now.is_some_and(|now| now.edits == *edits));
    // Each fails only for an instance already gone, which needs nothing more.
    let _ = model.set_quietly(instance, "TimePosition", Value::Number(track.time));
    handle.written_time = track.time;
    for (name, value) in [
        ("IsPlaying", Value::Bool(track.playing)),
        ("Speed", Value::Number(track.speed)),
        ("WeightCurrent", Value::Number(track.weight)),
        ("WeightTarget", Value::Number(track.target)),
    ] {
        set_if_changed(model, instance, name, value);
    }
    handle.settled = heard.and_then(|(_, looped, priority)| {
        let now = Settled::of(model, track, instance)?;
        handle.read = Some((now.edits, looped, priority));
        Some(Settled {
            looped,
            priority,
            ..now
        })
    });
}

/// Writes what the track's clip says to its instance: its length, and whether it loops
/// and its priority where no script has set them.
fn write_clip(model: &mut DataModel, mixer: &mut Animator, handle: &Handle) {
    let Some(track) = mixer.track_mut(handle.id) else {
        return;
    };
    let instance = handle.instance;
    let clip = track.clip().clone();
    set_if_changed(model, instance, "Length", Value::Number(track.length()));
    if model.read(instance).stored("Looped").is_none() {
        track.looped = clip.looped;
        let _ = model.set_unchecked(instance, "Looped", Value::Bool(clip.looped));
    }
    if model.read(instance).stored("Priority").is_none() {
        track.priority = clip.priority;
        if let Some(priority) = priority_value(model, clip.priority) {
            let _ = model.set_unchecked(instance, "Priority", priority);
        }
    }
}

/// The instance whose joints an `Animator` poses: the model its `Humanoid` or
/// `AnimationController` is in.
fn rig_of(model: &DataModel, animator: InstanceId) -> Option<InstanceId> {
    let holder = model.parent(animator).ok()??;
    model.parent(holder).ok()?
}

/// The item of `AnimatorRetargetingMode` that plays animations as they were made.
const AS_MADE: u32 = 1;

/// How high the rig of an `Animator` stands, if animations are fitted to it.
fn hip_height(model: &DataModel, animator: InstanceId) -> Option<f64> {
    let mode = |workspace| model.read(workspace).item("Retargeting", 0);
    if model.service("Workspace").map(mode) == Some(AS_MADE) {
        return None;
    }
    let holder = model.read(model.parent(animator).ok()??);
    let fitted = holder.is(HUMANOID) && holder.item("RigType", 0) == R15;
    fitted.then(|| holder.wide_number("HipHeight", 0.0))
}

/// The signal of an `AnimationTrack` that a marker of a name fires.
pub(super) fn marker_signal(name: &str) -> String {
    format!("MarkerReached {name}")
}

/// Fires the signal a track event stands for. `marker` is the marker a `Reached`
/// event passed.
fn announce(shared: &Shared, instance: InstanceId, event: TrackEvent, marker: Option<Marker>) {
    let name = match (event, marker) {
        (TrackEvent::DidLoop, _) => "DidLoop",
        (TrackEvent::Stopped, _) => "Stopped",
        (TrackEvent::Ended, _) => "Ended",
        (TrackEvent::Reached(_), Some(Marker { name, value, .. })) => {
            return match value {
                Some(value) => {
                    let value = Value::string(value);
                    fire(shared, instance, &marker_signal(&name), &[value])
                }
                None => fire(shared, instance, "KeyframeReached", &[Value::string(name)]),
            };
        }
        (TrackEvent::Reached(_), None) => return,
    };
    fire(shared, instance, name, &[]);
}

/// Fires `AnimationPlayed` of an `Animator`, and of the `Humanoid` or
/// `AnimationController` it is in.
fn announce_played(shared: &Shared, animator: InstanceId, track: InstanceId) {
    let holder = shared.model.borrow().parent(animator).ok().flatten();
    for id in [Some(animator), holder].into_iter().flatten() {
        fire(shared, id, PLAYED, &[Value::Instance(Some(track))]);
    }
}

/// The animation part of one step, after `RunService.PreAnimation`: lets `dt` seconds
/// pass for every track, gives each joint its pose as its `Transform`, and fires the
/// tracks' signals. Then each `IKControl` turns its chain over that. It runs before
/// `PreSimulation`, so a script may still change a `Transform` before the parts are
/// placed.
pub(crate) fn step(shared: &Shared, dt: f64) {
    let state = &shared.animation;
    let animators: Vec<InstanceId> = state.players.borrow().keys().copied().collect();
    for animator in animators {
        advance(shared, animator, dt);
    }
    control(shared, dt, None);
    let steps = state.steps.get() + 1;
    state.steps.set(steps % SWEEP);
    if steps >= SWEEP {
        sweep(shared);
    }
}

/// Solves the `IKControl`s, or those of one `Animator`.
fn control(shared: &Shared, dt: f64, only: Option<InstanceId>) {
    let mut controls = shared.animation.controls.borrow_mut();
    controls.step(&mut shared.model.borrow_mut(), dt, only);
}

/// The joints the animations and the `IKControl`s posed in the last step, each with its
/// `Transform`.
pub(crate) fn poses(shared: &Shared) -> Vec<(InstanceId, CFrame)> {
    let model = shared.model.borrow();
    let players = shared.animation.players.borrow();
    let controls = shared.animation.controls.borrow();
    let joints = players.values().flat_map(|player| player.posed.joints());
    joints
        .chain(controls.joints())
        .filter_map(|joint| Some((*joint, model.place(*joint, "Transform")?)))
        .collect()
}

/// Lets `dt` seconds pass for the tracks of one `Animator`, and poses its rig.
fn advance(shared: &Shared, animator: InstanceId, dt: f64) {
    let state = &shared.animation;
    if shared.model.borrow().is_destroyed(animator).unwrap_or(true) {
        state.players.borrow_mut().remove(&animator);
        let mut tracks = state.tracks.borrow_mut();
        let mut over = Vec::new();
        tracks.retain(|track, (of, _)| {
            if *of == animator {
                over.push(*track);
            }
            *of != animator
        });
        crate::runtime::services::loosen(shared, over);
        return;
    }
    graph::evaluate(shared, animator);
    let mut events = Vec::new();
    {
        let mut players = state.players.borrow_mut();
        let Some(player) = players.get_mut(&animator) else {
            return;
        };
        let mut model = shared.model.borrow_mut();
        for handle in &mut player.handles {
            read_back(&model, &mut player.mixer, handle);
        }
        player.mixer.hip_height = hip_height(&model, animator);
        for (id, event) in player.mixer.advance(dt) {
            let marker = match event {
                TrackEvent::Reached(index) => player
                    .mixer
                    .track(id)
                    .and_then(|track| track.marker(index).cloned()),
                _ => None,
            };
            let handle = player.handles.iter().find(|handle| handle.id == id);
            events.extend(handle.map(|handle| (handle.instance, event, marker)));
        }
        for handle in &mut player.handles {
            write(&mut model, &player.mixer, handle);
        }
        if let Some(rig) = rig_of(&model, animator) {
            let (joints, numbers) = (player.mixer.pose(), mood::numbers(&model, rig, player));
            let joints = placewright_rig::description::retarget(&model, rig, joints);
            placewright_rig::apply_pose(&mut model, rig, &joints, &numbers, &mut player.posed);
        }
    }
    for (instance, event, marker) in events {
        announce(shared, instance, event, marker);
    }
}

/// `Animator:StepAnimations(dt)`: a step of its own for one `Animator`, whose parts are
/// placed at once.
pub(super) fn step_one(shared: &Shared, animator: InstanceId, dt: f64) {
    advance(shared, animator, dt);
    control(shared, dt, Some(animator));
    let mut model = shared.model.borrow_mut();
    if let Some(rig) = rig_of(&model, animator) {
        placewright_rig::assemble_under(&mut model, rig);
    }
}

/// Forgets the tracks that move nothing and that no script holds: a script that loads
/// an animation each time it plays it leaves one behind each time. A track is let go
/// the second time it is found so, when nothing queued can speak of it any more.
fn sweep(shared: &Shared) {
    let mut gone = Vec::new();
    for player in shared.animation.players.borrow_mut().values_mut() {
        let Player {
            mixer,
            handles,
            mirrored,
            ..
        } = player;
        handles.retain_mut(|handle| {
            let active = mixer.track(handle.id).is_some_and(|t| t.is_active());
            let idle = !active && !shared.is_held(handle.instance);
            let keep = !(idle && handle.idle);
            handle.idle = idle;
            if !keep {
                mixer.remove(handle.id);
                mirrored.retain(|_, (id, _)| *id != handle.id);
                gone.push(handle.instance);
            }
            keep
        });
    }
    let mut model = shared.model.borrow_mut();
    let mut tracks = shared.animation.tracks.borrow_mut();
    for instance in gone {
        tracks.remove(&instance);
        // Fails only for one that is gone already.
        let _ = model.destroy(instance);
    }
}

/// Runs `change` on the track a method was called on, then brings the instance up to
/// date. Returns what `change` returned, or `None` for a track whose `Animator` is
/// gone.
fn with_track<R>(
    shared: &Shared,
    instance: InstanceId,
    change: impl FnOnce(&mut Animator, TrackId) -> R,
) -> Option<R> {
    let (animator, id) = *shared.animation.tracks.borrow().get(&instance)?;
    let mut players = shared.animation.players.borrow_mut();
    let player = players.get_mut(&animator)?;
    let mut model = shared.model.borrow_mut();
    let handle = player.handles.iter_mut().find(|handle| handle.id == id)?;
    read_back(&model, &mut player.mixer, handle);
    let result = change(&mut player.mixer, id);
    write(&mut model, &player.mixer, handle);
    Some(result)
}

/// `AnimationTrack:Play`.
pub(super) fn play(shared: &Shared, track: InstanceId, fade: f64, weight: f64, speed: f64) {
    let animator = shared.animation.tracks.borrow().get(&track).copied();
    if let Some((animator, _)) = animator {
        graph::evaluate(shared, animator);
    }
    if with_track(shared, track, |mixer, id| {
        mixer.play(id, fade, weight, speed);
    })
    .is_none()
    {
        return;
    }
    if let Some((animator, _)) = animator {
        announce_played(shared, animator, track);
    }
}

/// `AnimationTrack:Stop`.
pub(super) fn stop(shared: &Shared, track: InstanceId, fade: f64) {
    if with_track(shared, track, |mixer, id| mixer.stop(id, fade)) == Some(true) {
        announce(shared, track, TrackEvent::Stopped, None);
    }
}

/// `AnimationTrack:AdjustSpeed`.
pub(super) fn adjust_speed(shared: &Shared, track: InstanceId, speed: f64) {
    with_track(shared, track, |mixer, id| mixer.adjust_speed(id, speed));
}

/// `AnimationTrack:AdjustWeight`.
pub(super) fn adjust_weight(shared: &Shared, track: InstanceId, weight: f64, fade: f64) {
    with_track(shared, track, |mixer, id| {
        mixer.adjust_weight(id, weight, fade)
    });
}

/// The time of the earliest keyframe of a name in a track's clip.
pub(super) fn time_of_keyframe(shared: &Shared, track: InstanceId, name: &str) -> Option<f64> {
    with_track(shared, track, |mixer, id| {
        let markers = &mixer.track(id)?.clip().markers;
        let named = |marker: &&Marker| marker.value.is_none() && marker.name == name;
        markers.iter().find(named).map(|marker| marker.time)
    })?
}

/// What `SetParameter` last set, or nil.
pub(super) fn parameter(shared: &Shared, track: InstanceId, key: &str) -> Value {
    let found = (|| {
        let (animator, id) = *shared.animation.tracks.borrow().get(&track)?;
        let players = shared.animation.players.borrow();
        let handles = &players.get(&animator)?.handles;
        let handle = handles.iter().find(|handle| handle.id == id)?;
        handle.parameters.get(key).cloned()
    })();
    found.unwrap_or(Value::Nil)
}

/// `AnimationTrack:SetParameter`.
pub(super) fn set_parameter(shared: &Shared, track: InstanceId, key: String, value: Value) {
    let Some((animator, id)) = shared.animation.tracks.borrow().get(&track).copied() else {
        return;
    };
    let mut players = shared.animation.players.borrow_mut();
    let Some(player) = players.get_mut(&animator) else {
        return;
    };
    let handle = player.handles.iter_mut().find(|handle| handle.id == id);
    if let Some(handle) = handle {
        graph::set(&mut player.mixer, handle, key, value);
    }
}

/// The `AnimationTrack`s of an `Animator` that play or still fade out.
pub(super) fn playing(shared: &Shared, animator: InstanceId) -> Vec<InstanceId> {
    let players = shared.animation.players.borrow();
    let Some(player) = players.get(&animator) else {
        return Vec::new();
    };
    let active = |handle: &&Handle| {
        let track = player.mixer.track(handle.id);
        track.is_some_and(|track| track.is_active())
    };
    let handles = player.handles.iter().filter(active);
    handles.map(|handle| handle.instance).collect()
}

/// The `AnimationId` of the `Animation` a track was loaded from.
fn id_of(model: &DataModel, track: InstanceId) -> Rc<str> {
    let animation = model.read(track).instance("Animation");
    animation
        .map(|animation| model.read(animation).content_id("AnimationId"))
        .unwrap_or_default()
}

/// The first `AnimationTrack` of an `Animator` that was loaded from an id.
pub(super) fn track_by_id(shared: &Shared, animator: InstanceId, id: &str) -> Option<InstanceId> {
    let id = canonical(id);
    let players = shared.animation.players.borrow();
    let model = shared.model.borrow();
    let mut handles = players.get(&animator)?.handles.iter();
    let found = handles.find(|handle| canonical(&id_of(&model, handle.instance)) == id);
    found.map(|handle| handle.instance)
}

/// The `Animator` of a `Humanoid` or an `AnimationController`, made if it has none.
pub(super) fn animator_of(shared: &Shared, holder: InstanceId) -> mlua::Result<InstanceId> {
    let mut model = shared.model.borrow_mut();
    if model.is_a(holder, ANIMATOR) == Ok(true) {
        return Ok(holder);
    }
    if let Some(animator) = or_fail(model.find_first_child_of_class(holder, ANIMATOR))? {
        return Ok(animator);
    }
    let animator = or_fail(model.create(ANIMATOR))?;
    or_fail(model.set_parent(animator, Some(holder)))?;
    Ok(animator)
}

/// How the parts a rig's joints move are moving under the tracks that play: for each
/// joint asked for, its `Part1` with the speed and the turning speed the tracks give
/// it over its `Part0`.
pub(super) fn apply_joint_velocities(shared: &Shared, animator: InstanceId, joints: &[InstanceId]) {
    /// Seconds between the two poses the speed is taken from.
    const SPAN: f64 = 1.0 / 240.0;
    let (now, next) = {
        let players = shared.animation.players.borrow();
        let Some(player) = players.get(&animator) else {
            return;
        };
        let mut later = player.mixer.clone();
        later.advance(SPAN);
        (player.mixer.pose(), later.pose())
    };
    let mut model = shared.model.borrow_mut();
    let mut done = HashSet::new();
    for &id in joints {
        let still_held = placewright_core::constraint::worked_out(&model, id, "Active");
        if still_held == Some(Value::Bool(true)) || !done.insert(id) {
            continue;
        }
        placewright_rig::joints::set_free(&mut model, id, &now, &next, SPAN);
    }
}
