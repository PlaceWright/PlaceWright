//! Animation playback as scripts see it: `Animator:LoadAnimation`, the
//! `AnimationTrack` it gives, and the part of a step that advances every track and
//! poses the joints.
//!
//! The playing itself is `placewright_rig::Animator`. This module keeps one for each
//! `Animator` instance that has loaded a track, and keeps each `AnimationTrack`
//! instance's properties in step with its track.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::{DataModel, EnumKey, InstanceId, Signal, Value};
use placewright_rig::{
    bundled, Animator, Clip, Marker, Priority, TrackEvent, TrackId, DEFAULT_FADE,
};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::{OutputLevel, Shared};

const ANIMATOR: &str = "Animator";
const TRACK: &str = "AnimationTrack";
const PRIORITY_ENUM: &str = "AnimationPriority";

/// The methods only an `Animator` or an `AnimationTrack` has.
pub(crate) const METHODS: [(&str, &str); 6] = [
    ("LoadAnimation", ANIMATOR),
    ("GetPlayingAnimationTracks", ANIMATOR),
    ("Play", TRACK),
    ("Stop", TRACK),
    ("AdjustSpeed", TRACK),
    ("AdjustWeight", TRACK),
];

/// The class whose signals [`TRACK_SIGNALS`] are.
pub(crate) const TRACK_CLASS: &str = TRACK;

/// The signals an `AnimationTrack` fires.
pub(crate) const TRACK_SIGNALS: &[&str] = &["Stopped", "Ended", "DidLoop", "KeyframeReached"];

/// One track of a player and the `AnimationTrack` instance scripts hold for it.
struct Handle {
    id: TrackId,
    instance: InstanceId,
    /// The `TimePosition` last written to the instance. If the instance holds
    /// another, a script set it.
    written_time: f64,
}

/// The tracks of one `Animator` instance.
#[derive(Default)]
struct Player {
    mixer: Animator,
    handles: Vec<Handle>,
    /// For an `Animator` that follows one on another side: the track standing for
    /// each of that side's tracks, by its key, with the content it plays.
    mirrored: HashMap<u32, (TrackId, String)>,
}

/// What one track of an `Animator` is doing, so that a copy of the `Animator` on the
/// other side of the wire can play the same: the owner of a character tells its
/// server which tracks play on it, not how each joint is posed.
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
    /// Clips by the content name an `Animation.AnimationId` gives.
    clips: RefCell<HashMap<String, Rc<Clip>>>,
    players: RefCell<BTreeMap<InstanceId, Player>>,
    /// For each `AnimationTrack` instance, its `Animator` instance and its track.
    tracks: RefCell<HashMap<InstanceId, (InstanceId, TrackId)>>,
}

impl AnimationState {
    /// A state that knows the bundled clips.
    pub(crate) fn new() -> mlua::Result<AnimationState> {
        let clips = bundled::clips().map_err(|error| {
            mlua::Error::RuntimeError(format!("a bundled animation does not read: {error}"))
        })?;
        let clips = clips
            .into_iter()
            .map(|(name, clip)| (name.to_owned(), Rc::new(clip)))
            .collect();
        Ok(AnimationState {
            clips: RefCell::new(clips),
            players: RefCell::new(BTreeMap::new()),
            tracks: RefCell::new(HashMap::new()),
        })
    }

    /// Makes a clip loadable under a content name, in place of any it had.
    pub(crate) fn add_clip(&self, name: &str, clip: Clip) {
        self.clips
            .borrow_mut()
            .insert(content_key(name), Rc::new(clip));
    }
}

/// The name a clip is kept under. The ways of writing an asset's id that Roblox
/// documents name the same clip: `rbxassetid://123`, and `http://www.roblox.com/asset/?id=123`
/// with or without `https` and `www.`, all become `rbxassetid://123`. Anything else is
/// kept as it is.
pub(crate) fn content_key(id: &str) -> String {
    let id = id.trim();
    let number = id.strip_prefix("rbxassetid://").or_else(|| {
        let rest = id
            .strip_prefix("https://")
            .or_else(|| id.strip_prefix("http://"))?;
        let rest = rest.strip_prefix("www.").unwrap_or(rest);
        let rest = rest.strip_prefix("roblox.com/asset")?;
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        rest.strip_prefix("?id=")
    });
    match number {
        Some(number) if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) => {
            format!("rbxassetid://{}", number.trim_start_matches('0').max("0"))
        }
        _ => id.to_owned(),
    }
}

fn priority_value(model: &DataModel, priority: Priority) -> Option<Value> {
    let item = model.class_db().enum_item(PRIORITY_ENUM, priority.name())?;
    Some(Value::enum_item(PRIORITY_ENUM, item.value))
}

/// Takes what a script set on the track's instance since the last write:
/// `TimePosition`, `Looped` and `Priority`.
fn read_back(model: &DataModel, mixer: &mut Animator, handle: &Handle) {
    let Some(track) = mixer.track_mut(handle.id) else {
        return;
    };
    match model.get(handle.instance, "TimePosition") {
        Ok(Value::Number(time)) if time != handle.written_time && time.is_finite() => {
            track.time = time.clamp(0.0, track.length().max(0.0));
        }
        _ => {}
    }
    if let Ok(Value::Bool(looped)) = model.get(handle.instance, "Looped") {
        track.looped = looped;
    }
    if let Ok(Value::Enum(item)) = model.get(handle.instance, "Priority") {
        let classes = model.class_db();
        let found = classes.enum_item(PRIORITY_ENUM, EnumKey::Number(item.value));
        if let Some(priority) = found.and_then(|item| Priority::from_name(&item.name)) {
            track.priority = priority;
        }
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
        if model.get(instance, name).ok().as_ref() != Some(&value) {
            let _ = model.set_unchecked(instance, name, value);
        }
    }
}

/// The instance whose joints an `Animator` poses: the model its `Humanoid` or
/// `AnimationController` is in.
fn rig_of(model: &DataModel, animator: InstanceId) -> Option<InstanceId> {
    let holder = model.parent(animator).ok()??;
    model.parent(holder).ok()?
}

/// Fires the signal a track event stands for. `marker` is the marker a `Reached`
/// event passed.
fn fire(shared: &Shared, instance: InstanceId, event: TrackEvent, marker: Option<Marker>) {
    let (name, args) = match (event, marker) {
        (TrackEvent::DidLoop, _) => ("DidLoop", Vec::new()),
        (TrackEvent::Stopped, _) => ("Stopped", Vec::new()),
        (TrackEvent::Ended, _) => ("Ended", Vec::new()),
        // A named keyframe. A marker with a value is for `GetMarkerReachedSignal`,
        // which is not there yet.
        (
            TrackEvent::Reached(_),
            Some(Marker {
                name, value: None, ..
            }),
        ) => ("KeyframeReached", vec![Value::string(name)]),
        (TrackEvent::Reached(_), _) => return,
    };
    let fired = shared
        .model
        .borrow_mut()
        .fire(instance, &Signal::named(name), &args);
    if fired.is_ok() {
        flush_if_immediate(shared);
    }
}

/// The animation part of one step: lets `dt` seconds pass for every track, gives each
/// joint its pose as its `Transform`, and fires the tracks' signals. It runs before
/// `PreSimulation`, so a script may still change a `Transform` before the parts are
/// placed.
pub(crate) fn step(shared: &Shared, dt: f64) {
    let state = &shared.animation;
    let animators: Vec<InstanceId> = state.players.borrow().keys().copied().collect();
    for animator in animators {
        let gone = {
            let model = shared.model.borrow();
            model.is_destroyed(animator).unwrap_or(true)
        };
        if gone {
            state.players.borrow_mut().remove(&animator);
            state
                .tracks
                .borrow_mut()
                .retain(|_, (of, _)| *of != animator);
            continue;
        }
        let mut events = Vec::new();
        {
            let mut players = state.players.borrow_mut();
            let Some(player) = players.get_mut(&animator) else {
                continue;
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
                placewright_rig::apply_pose(&mut model, rig, &player.mixer.pose());
            }
        }
        for (instance, event, marker) in events {
            fire(shared, instance, event, marker);
        }
    }
}

/// The `AnimationId` of an `Animation`, as written.
fn animation_id(model: &DataModel, animation: InstanceId) -> String {
    match model.get(animation, "AnimationId") {
        Ok(Value::String(text)) => text.to_string(),
        Ok(Value::Content(Some(text))) => text.to_string(),
        _ => String::new(),
    }
}

/// What every track of an `Animator` that plays or still fades out is doing.
pub(crate) fn tracks_of(shared: &Shared, animator: InstanceId) -> Vec<TrackMirror> {
    let players = shared.animation.players.borrow();
    let Some(player) = players.get(&animator) else {
        return Vec::new();
    };
    let model = shared.model.borrow();
    let mut out = Vec::new();
    for handle in &player.handles {
        let Some(track) = player.mixer.track(handle.id).filter(|t| t.is_active()) else {
            continue;
        };
        let animation = match model.get(handle.instance, "Animation") {
            Ok(Value::Instance(Some(animation))) => animation_id(&model, animation),
            _ => String::new(),
        };
        out.push(TrackMirror {
            key: handle.id.number(),
            animation: content_key(&animation),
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

/// The fade, in weight per second, of a mirrored track whose original has ended.
const ENDED_FADE_RATE: f64 = 1.0 / DEFAULT_FADE;

/// Makes an `Animator`'s tracks do what another side's copy of it says its tracks
/// do. A track is loaded for each key not seen before, from the clip its content
/// names; every mirrored track is then put in the state reported, and one no longer
/// reported fades out. `Stopped` fires for a track that stops playing; `Ended`,
/// `DidLoop` and the pose follow from the step, as for any track.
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

    let mut stopped = Vec::new();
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
                    track.playing = report.playing;
                    track.looped = report.looped;
                    track.priority = report.priority;
                    if report.time.is_finite() {
                        track.time = report.time.clamp(0.0, track.length().max(0.0));
                    }
                    if report.speed.is_finite() {
                        track.speed = report.speed;
                    }
                    track.follow_fade(report.weight, report.target, report.fade_rate);
                }
                None => {
                    track.playing = false;
                    let rate = track.fade_rate().max(ENDED_FADE_RATE);
                    track.follow_fade(track.weight, 0.0, rate);
                }
            }
            if was_playing && !track.playing {
                stopped.push(handle.instance);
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
    for instance in stopped {
        fire(shared, instance, TrackEvent::Stopped, None);
    }
}

/// The instance a method of `class` was called on.
fn this(shared: &Shared, args: &Args, class: &str, method: &str) -> mlua::Result<InstanceId> {
    let id = args.this()?;
    if shared.model.borrow().is_a(id, class).unwrap_or(false) {
        Ok(id)
    } else {
        fail(format!(
            "Expected ':' not '.' calling member function {method}"
        ))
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

/// `Animator:LoadAnimation(animation)`: a new `AnimationTrack` for the clip the
/// animation's `AnimationId` names. An unknown name warns and gives an empty track.
fn load(shared: &Shared, animator: InstanceId, animation: InstanceId) -> mlua::Result<InstanceId> {
    let id_text = animation_id(&shared.model.borrow(), animation);
    let known = shared
        .animation
        .clips
        .borrow()
        .get(&content_key(&id_text))
        .cloned();
    let clip = known.unwrap_or_else(|| {
        let text = format!("Animation \"{id_text}\" is not known; its track is empty");
        shared.emit(OutputLevel::Warn, &text);
        Rc::new(Clip::empty(&id_text))
    });

    let mut model = shared.model.borrow_mut();
    let made = model.create_unchecked(TRACK);
    let instance = made.map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
    let priority = priority_value(&model, clip.priority);
    let mut set = |name: &str, value: Value| {
        // A class data without the property simply does not show it.
        let _ = model.set_unchecked(instance, name, value);
    };
    set("Animation", Value::Instance(Some(animation)));
    set("Length", Value::Number(clip.length));
    set("Looped", Value::Bool(clip.looped));
    if let Some(priority) = priority {
        set("Priority", priority);
    }
    let mut players = shared.animation.players.borrow_mut();
    let player = players.entry(animator).or_default();
    let mut handle = Handle {
        id: player.mixer.load(clip),
        instance,
        written_time: 0.0,
    };
    write(&mut model, &player.mixer, &mut handle);
    let mut tracks = shared.animation.tracks.borrow_mut();
    tracks.insert(instance, (animator, handle.id));
    player.handles.push(handle);
    Ok(instance)
}

/// Adds the methods of `Animator` and `AnimationTrack` to the method table the glue
/// wraps, and the development library.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let method =
        |name: &'static str,
         class: &'static str,
         f: fn(&Lua, &Rc<Shared>, InstanceId, &Args) -> mlua::Result<LuaValue>| {
            let s = shared.clone();
            let function = guard(lua, name, move |lua, args| {
                let id = this(&s, &args, class, name)?;
                f(lua, &s, id, &args)
            })?;
            methods.raw_set(name, function)
        };

    method("LoadAnimation", ANIMATOR, |lua, s, animator, args| {
        let animation = match args.optional_instance(1)? {
            Some(animation) if s.model.borrow().is_a(animation, "Animation") == Ok(true) => {
                animation
            }
            Some(_) => return fail("Unable to cast Instance to Animation"),
            None => return fail("Argument 1 missing or nil"),
        };
        let track = load(s, animator, animation)?;
        flush_if_immediate(s);
        s.instance(lua, track)
    })?;
    method(
        "GetPlayingAnimationTracks",
        ANIMATOR,
        |lua, s, animator, _| {
            let playing: Vec<InstanceId> = match s.animation.players.borrow().get(&animator) {
                Some(player) => {
                    let is_playing = |handle: &&Handle| {
                        let track = player.mixer.track(handle.id);
                        track.is_some_and(|track| track.playing)
                    };
                    let handles = player.handles.iter().filter(is_playing);
                    handles.map(|handle| handle.instance).collect()
                }
                None => Vec::new(),
            };
            let table = lua.create_table_with_capacity(playing.len(), 0)?;
            for track in playing {
                table.raw_push(s.instance(lua, track)?)?;
            }
            Ok(LuaValue::Table(table))
        },
    )?;

    method("Play", TRACK, |_, s, track, args| {
        let fade = args.number_or(1, DEFAULT_FADE)?;
        let weight = args.number_or(2, 1.0)?;
        let speed = args.number_or(3, 1.0)?;
        with_track(s, track, |mixer, id| mixer.play(id, fade, weight, speed));
        flush_if_immediate(s);
        Ok(LuaValue::Nil)
    })?;
    method("Stop", TRACK, |_, s, track, args| {
        let fade = args.number_or(1, DEFAULT_FADE)?;
        let stopped = with_track(s, track, |mixer, id| mixer.stop(id, fade));
        flush_if_immediate(s);
        if stopped == Some(true) {
            fire(s, track, TrackEvent::Stopped, None);
        }
        Ok(LuaValue::Nil)
    })?;
    method("AdjustSpeed", TRACK, |_, s, track, args| {
        let speed = args.number_or(1, 1.0)?;
        with_track(s, track, |mixer, id| mixer.adjust_speed(id, speed));
        flush_if_immediate(s);
        Ok(LuaValue::Nil)
    })?;
    method("AdjustWeight", TRACK, |_, s, track, args| {
        let weight = args.number_or(1, 1.0)?;
        let fade = args.number_or(2, DEFAULT_FADE)?;
        with_track(s, track, |mixer, id| mixer.adjust_weight(id, weight, fade));
        flush_if_immediate(s);
        Ok(LuaValue::Nil)
    })?;

    // TEMPORARY, for development only: `PlaceWrightDev.DefaultRig()` gives a new copy
    // of the default rig, with no parent, so a script can show it before characters
    // are spawned by the engine. It goes when spawning is built (M4 slice 9).
    let s = shared.clone();
    let default_rig = guard(lua, "DefaultRig", move |lua, _| {
        let rig =
            bundled::default_rig().map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
        let built = rig.build(&mut s.model.borrow_mut());
        let character = built.map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
        flush_if_immediate(&s);
        s.instance(lua, character)
    })?;
    let library = lua.create_table()?;
    library.raw_set("DefaultRig", default_rig)?;
    libraries.raw_set("PlaceWrightDev", library)
}
