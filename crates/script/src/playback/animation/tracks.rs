//! The tracks of each `Animator`, and the step that advances them and poses the joints.
//!
//! The playing itself is `placewright_rig::Animator`. This module keeps one for each
//! `Animator` instance that has loaded a track, and keeps each `AnimationTrack`
//! instance's properties in step with its track.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use placewright_core::value::asset::canonical;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_rig::{Animator, Clip, Marker, Posed, Priority, TrackEvent, TrackId, DEFAULT_FADE};

use super::library::{Found, Library};
use super::{ANIMATOR, HUMANOID, PLAYED, PRE_ANIMATION, PRIORITY_ENUM, TRACK};
use crate::instance::set_if_changed;
use crate::runtime::call::{fail, or_fail};
use crate::runtime::signal::fire;
use crate::runtime::{OutputLevel, Shared};

/// The number of the `HumanoidRigType` item whose rigs are scaled: `R15`.
const R15: u32 = 1;

/// How many steps pass between looks for tracks nobody can play again.
const SWEEP: u32 = 64;

/// One track of a player and the `AnimationTrack` instance scripts hold for it.
struct Handle {
    id: TrackId,
    instance: InstanceId,
    /// The `TimePosition` last written to the instance. If the instance holds
    /// another, a script set it.
    written_time: f64,
    /// The id of the clip it waits for.
    waits: Option<String>,
    /// Whether nobody could play it when that was last looked at.
    idle: bool,
    /// What `SetParameter` set.
    parameters: BTreeMap<String, Value>,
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
}

/// Every clip scripts can load, and every `Animator` that has loaded one.
pub(crate) struct AnimationState {
    pub(super) library: Library,
    players: RefCell<BTreeMap<InstanceId, Player>>,
    /// For each `AnimationTrack` instance, its `Animator` instance and its track.
    tracks: RefCell<HashMap<InstanceId, (InstanceId, TrackId)>>,
    /// Counts steps to the next [`sweep`].
    steps: Cell<u32>,
    /// The threads that wait for an animation, by its id.
    pub(super) waiting: RefCell<HashMap<String, Vec<super::providers::Waiting>>>,
}

impl AnimationState {
    /// A state that knows the bundled clips.
    pub(crate) fn new() -> mlua::Result<AnimationState> {
        Ok(AnimationState {
            library: Library::new()?,
            players: RefCell::default(),
            tracks: RefCell::default(),
            steps: Cell::new(0),
            waiting: RefCell::default(),
        })
    }

    /// Every `Animator` that has loaded a track and is still there.
    pub(crate) fn animators(&self) -> Vec<InstanceId> {
        self.players.borrow().keys().copied().collect()
    }

    /// Makes a clip loadable under a content name, in place of any it had.
    pub(crate) fn add_clip(&self, name: &str, clip: Clip) {
        let asset = super::AnimationAsset { clip, tree: None };
        self.library.add(name, asset);
    }
}

pub(super) fn priority_value(model: &DataModel, priority: Priority) -> Option<Value> {
    let item = model.class_db().enum_item(PRIORITY_ENUM, priority.name())?;
    Some(Value::enum_item(PRIORITY_ENUM, item.value))
}

/// Takes what a script set on the track's instance since the last write:
/// `TimePosition`, `Looped` and `Priority`.
fn read_back(model: &DataModel, mixer: &mut Animator, handle: &Handle) {
    let Some(track) = mixer.track_mut(handle.id) else {
        return;
    };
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
}

/// Writes the track's state to its instance. The properties scripts cannot set are
/// written past that check; `TimePosition` moves every step and is written quietly.
fn write(model: &mut DataModel, mixer: &Animator, handle: &mut Handle) {
    let Some(track) = mixer.track(handle.id) else {
        return;
    };
    let instance = handle.instance;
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
}

/// Writes what the track's clip says to its instance: its length, and whether it loops
/// and its priority where no script has set them.
fn write_clip(model: &mut DataModel, mixer: &mut Animator, handle: &Handle) {
    let Some(track) = mixer.track_mut(handle.id) else {
        return;
    };
    let instance = handle.instance;
    let clip = track.clip().clone();
    set_if_changed(model, instance, "Length", Value::Number(clip.length));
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

/// How high the rig of an `Animator` stands, if animations are fitted to it.
fn hip_height(model: &DataModel, animator: InstanceId) -> Option<f64> {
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

/// The animation part of one step: fires `RunService.PreAnimation`, lets `dt` seconds
/// pass for every track, gives each joint its pose as its `Transform`, and fires the
/// tracks' signals. It runs before `PreSimulation`, so a script may still change a
/// `Transform` before the parts are placed.
pub(crate) fn step(shared: &Shared, dt: f64) {
    let run_service = shared.model.borrow().service("RunService");
    if let Some(run_service) = run_service {
        fire(shared, run_service, PRE_ANIMATION, &[Value::Number(dt)]);
    }
    let state = &shared.animation;
    let animators: Vec<InstanceId> = state.players.borrow().keys().copied().collect();
    for animator in animators {
        advance(shared, animator, dt);
    }
    let steps = state.steps.get() + 1;
    state.steps.set(steps % SWEEP);
    if steps >= SWEEP {
        sweep(shared);
    }
}

/// Lets `dt` seconds pass for the tracks of one `Animator`, and poses its rig.
fn advance(shared: &Shared, animator: InstanceId, dt: f64) {
    let state = &shared.animation;
    if shared.model.borrow().is_destroyed(animator).unwrap_or(true) {
        state.players.borrow_mut().remove(&animator);
        let mut tracks = state.tracks.borrow_mut();
        tracks.retain(|_, (of, _)| *of != animator);
        return;
    }
    let mut events = Vec::new();
    {
        let mut players = state.players.borrow_mut();
        let Some(player) = players.get_mut(&animator) else {
            return;
        };
        let mut model = shared.model.borrow_mut();
        for handle in &player.handles {
            read_back(&model, &mut player.mixer, handle);
        }
        for (id, event) in player.mixer.advance(dt) {
            let marker = match event {
                TrackEvent::Reached(index) => player
                    .mixer
                    .track(id)
                    .and_then(|track| track.clip().markers.get(index).cloned()),
                _ => None,
            };
            let handle = player.handles.iter().find(|handle| handle.id == id);
            events.extend(handle.map(|handle| (handle.instance, event, marker)));
        }
        for handle in &mut player.handles {
            write(&mut model, &player.mixer, handle);
        }
        if let Some(rig) = rig_of(&model, animator) {
            player.mixer.hip_height = hip_height(&model, animator);
            let (joints, numbers) = (player.mixer.pose(), player.mixer.numbers());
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

/// Which tracks of an `Animator` [`tracks_of`] gives.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Whose {
    /// Those played on this side.
    Own,
    /// Those that follow another side's too.
    All,
}

/// What the tracks of an `Animator` that play or still fade out are doing.
pub(crate) fn tracks_of(shared: &Shared, animator: InstanceId, whose: Whose) -> Vec<TrackMirror> {
    let players = shared.animation.players.borrow();
    let Some(player) = players.get(&animator) else {
        return Vec::new();
    };
    let model = shared.model.borrow();
    let follows = |id| player.mirrored.values().any(|(theirs, _)| *theirs == id);
    let mut out = Vec::new();
    for handle in &player.handles {
        if whose == Whose::Own && follows(handle.id) {
            continue;
        }
        let Some(track) = player.mixer.track(handle.id).filter(|t| t.is_active()) else {
            continue;
        };
        out.push(TrackMirror {
            key: handle.id.number(),
            animation: canonical(&id_of(&model, handle.instance)),
            playing: track.playing,
            looped: track.looped,
            priority: track.priority,
            time: track.time,
            speed: track.speed,
            weight: track.weight,
            target: track.target,
            fade_rate: track.fade_rate(),
        });
    }
    out
}

/// The `AnimationId` of the `Animation` a track was loaded from.
fn id_of(model: &DataModel, track: InstanceId) -> Rc<str> {
    let animation = model.read(track).instance("Animation");
    animation
        .map(|animation| model.read(animation).content_id("AnimationId"))
        .unwrap_or_default()
}

/// The slowest fade, in weight per second, of a mirrored track whose original has ended.
const ENDED_FADE_RATE: f64 = 1.0 / DEFAULT_FADE;

/// Makes an `Animator`'s tracks do what another side's copy of it says its tracks
/// do. A track is loaded for each key not seen before, from the clip its content
/// names; every mirrored track is then put in the state reported, and one no longer
/// reported ends. `AnimationPlayed` fires for a track that starts and `Stopped`
/// for one that stops; the other signals and the pose follow from the step, as for any
/// track.
pub(crate) fn mirror(shared: &Shared, animator: InstanceId, tracks: &[TrackMirror]) {
    for report in tracks {
        let known = shared
            .animation
            .players
            .borrow()
            .get(&animator)
            .and_then(|player| player.mirrored.get(&report.key))
            .is_some_and(|(_, animation)| *animation == report.animation);
        if known {
            continue;
        }
        let animation = {
            let mut model = shared.model.borrow_mut();
            let Ok(animation) = model.create_unchecked("Animation") else {
                return;
            };
            let id = Value::string(report.animation.as_str());
            let _ = model.set_unchecked(animation, "AnimationId", id);
            animation
        };
        let Ok(instance) = load(shared, animator, animation) else {
            continue;
        };
        let loaded = shared.animation.tracks.borrow().get(&instance).copied();
        let mut players = shared.animation.players.borrow_mut();
        if let (Some((_, id)), Some(player)) = (loaded, players.get_mut(&animator)) {
            let entry = (id, report.animation.clone());
            player.mirrored.insert(report.key, entry);
        }
    }

    let (mut started, mut stopped) = (Vec::new(), Vec::new());
    {
        let mut players = shared.animation.players.borrow_mut();
        let Some(player) = players.get_mut(&animator) else {
            return;
        };
        let mut model = shared.model.borrow_mut();
        let reported: HashMap<u32, &TrackMirror> =
            tracks.iter().map(|report| (report.key, report)).collect();
        for (key, (id, _)) in &player.mirrored {
            let Some(handle) = player.handles.iter_mut().find(|h| h.id == *id) else {
                continue;
            };
            let Some(track) = player.mixer.track_mut(*id) else {
                continue;
            };
            let was_playing = track.playing;
            match reported.get(key) {
                Some(report) => {
                    if report.speed.is_finite() {
                        track.speed = report.speed;
                    }
                    track.looped = report.looped;
                    track.priority = report.priority;
                    track.follow(report.playing, report.time);
                    track.follow_fade(report.weight, report.target, report.fade_rate);
                }
                // It ended: at once if it was not fading out when last told of, and
                // otherwise as that fade runs out.
                None => {
                    let weight = if track.playing { 0.0 } else { track.weight };
                    track.follow(false, track.time);
                    let rate = track.fade_rate().max(ENDED_FADE_RATE);
                    track.follow_fade(weight, 0.0, rate);
                }
            }
            match (was_playing, track.playing) {
                (false, true) => started.push(handle.instance),
                (true, false) => stopped.push(handle.instance),
                _ => {}
            }
            // What the instance holds is read back each step, so it must agree.
            let (looped, priority) = (track.looped, track.priority);
            let _ = model.set_unchecked(handle.instance, "Looped", Value::Bool(looped));
            if let Some(priority) = priority_value(&model, priority) {
                let _ = model.set_unchecked(handle.instance, "Priority", priority);
            }
            write(&mut model, &player.mixer, handle);
        }
    }
    for instance in started {
        announce_played(shared, animator, instance);
    }
    for instance in stopped {
        announce(shared, instance, TrackEvent::Stopped, None);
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
    if with_track(shared, track, |mixer, id| {
        mixer.play(id, fade, weight, speed);
    })
    .is_none()
    {
        return;
    }
    let animator = shared.animation.tracks.borrow().get(&track).copied();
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
    let handles = players.get_mut(&animator).map(|player| &mut player.handles);
    let handle = handles.and_then(|handles| handles.iter_mut().find(|h| h.id == id));
    if let Some(handle) = handle {
        handle.parameters.insert(key, value);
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

/// `Animator:LoadAnimation(animation)`: a new `AnimationTrack` for the clip the
/// animation's `AnimationId` names. One still on its way gives a track of no length
/// until it is there; an unknown name warns and gives an empty track.
pub(super) fn load(
    shared: &Shared,
    animator: InstanceId,
    animation: InstanceId,
) -> mlua::Result<InstanceId> {
    let id = {
        let model = shared.model.borrow();
        if model.is_descendant_of(animator, model.root()) != Ok(true) {
            return fail(
                "LoadAnimation requires the Animator object to be a descendant of the game object",
            );
        }
        model.read(animation).content_id("AnimationId")
    };
    let found = shared.animation.library.find(&id);
    if matches!(found, Found::None) {
        let text = format!("Animation \"{id}\" is not known; its track is empty");
        shared.emit(OutputLevel::Warn, &text);
    }

    let mut model = shared.model.borrow_mut();
    let instance = or_fail(model.create_unchecked(TRACK))?;
    for (name, value) in [
        ("Animation", Value::Instance(Some(animation))),
        ("Length", Value::Number(0.0)),
    ] {
        // A class data without the property simply does not show it.
        let _ = model.set_unchecked(instance, name, value);
    }
    let mut players = shared.animation.players.borrow_mut();
    let player = players.entry(animator).or_default();
    let (clip, waits) = match found {
        Found::Known(known) => (known.clip, None),
        Found::Coming => (Rc::new(Clip::empty(&id)), Some(canonical(&id))),
        Found::None => (Rc::new(Clip::empty(&id)), None),
    };
    let coming = waits.is_some();
    let mut handle = Handle {
        id: player.mixer.load(clip),
        instance,
        written_time: 0.0,
        waits,
        idle: false,
        parameters: BTreeMap::new(),
    };
    if coming {
        if let Some(track) = player.mixer.track_mut(handle.id) {
            track.wait_for_clip();
            track.priority = Priority::Action;
        }
    } else {
        write_clip(&mut model, &mut player.mixer, &handle);
    }
    write(&mut model, &player.mixer, &mut handle);
    let mut tracks = shared.animation.tracks.borrow_mut();
    tracks.insert(instance, (animator, handle.id));
    player.handles.push(handle);
    Ok(instance)
}

/// Gives every track that waits for a clip the clip, or an empty one if there is none
/// after all.
pub(super) fn clip_came(shared: &Shared, id: &str) {
    let clip = match shared.animation.library.find(id) {
        Found::Known(known) => known.clip,
        _ => Rc::new(Clip::empty(id)),
    };
    let mut players = shared.animation.players.borrow_mut();
    let mut model = shared.model.borrow_mut();
    for Player { mixer, handles, .. } in players.values_mut() {
        for handle in handles {
            if handle.waits.as_deref() != Some(id) {
                continue;
            }
            handle.waits = None;
            read_back(&model, mixer, handle);
            if let Some(track) = mixer.track_mut(handle.id) {
                track.set_clip(clip.clone());
            }
            write_clip(&mut model, mixer, handle);
            write(&mut model, mixer, handle);
        }
    }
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
