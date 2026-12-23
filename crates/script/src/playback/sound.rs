//! Sounds as scripts see them: the methods and signals of a `Sound`, the part of a
//! step that keeps each playing sound's time, and the commands that tell the host's
//! output what to play.
//!
//! The tree decides: a `Sound` plays while its `Playing` is true and it is in the
//! game, whoever set it, a script on this side or the server. Each step compares
//! every `Sound` with what was last told and gives the commands that bring the
//! output in line. A sound's time runs here, by the step, once the host has said
//! how long its clip is; so `Ended` fires on time whether or not anything is heard.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{DataModel, InstanceId, Listener, Signal, Value};
use placewright_sound::{Command, Settings, VoiceId};

use crate::playback::animation::content_key;
use crate::runtime::call::{fail, guard, instance_of, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;

/// The class.
pub(crate) const CLASS: &str = "Sound";

/// The methods only a `Sound` has. `Play` and `Stop` are an `AnimationTrack`'s too.
pub(crate) const METHODS: [(&str, &str); 4] = [
    ("Play", CLASS),
    ("Stop", CLASS),
    ("Pause", CLASS),
    ("Resume", CLASS),
];

/// The signals a `Sound` fires.
pub(crate) const SIGNALS: &[&str] = &[
    "Played", "Paused", "Resumed", "Stopped", "Ended", "DidLoop", "Loaded",
];

/// The loudest a `Volume` plays.
const MAX_VOLUME: f64 = 10.0;

/// What was last told of one `Sound`.
#[derive(Default)]
struct Tracked {
    /// The voice it plays as, while it plays.
    voice: Option<VoiceId>,
    /// The content its `SoundId` names, as told.
    content: String,
    settings: Settings,
    /// Seconds into its clip.
    time: f64,
}

/// Every `Sound` in the game, and the commands not yet taken.
#[derive(Default)]
pub(crate) struct SoundState {
    tracked: RefCell<BTreeMap<InstanceId, Tracked>>,
    /// How long each clip that has loaded is, in seconds, by content.
    lengths: RefCell<HashMap<String, f64>>,
    /// The content each `Load` was given for.
    asked: RefCell<HashSet<String>>,
    commands: RefCell<Vec<Command>>,
    /// Whether the host takes commands. Until it says so none are kept.
    heard: Cell<bool>,
    next_voice: Cell<u64>,
}

impl SoundState {
    fn push(&self, command: Command) {
        if self.heard.get() {
            self.commands.borrow_mut().push(command);
        }
    }

    fn new_voice(&self) -> VoiceId {
        let next = self.next_voice.get() + 1;
        self.next_voice.set(next);
        VoiceId(next)
    }

    fn track(&self, id: InstanceId) {
        self.tracked.borrow_mut().entry(id).or_default();
    }
}

/// What a `Sound` asks for now.
struct Wanted {
    playing: bool,
    /// The content its `SoundId` names, as given.
    id_text: String,
    settings: Settings,
}

fn number(model: &DataModel, id: InstanceId, name: &str, default: f64) -> f64 {
    match model.get(id, name) {
        Ok(Value::Number(n)) if n.is_finite() => n,
        _ => default,
    }
}

fn sound_id(model: &DataModel, id: InstanceId) -> String {
    match model.get(id, "SoundId") {
        Ok(Value::String(text)) => text.to_string(),
        Ok(Value::Content(Some(text))) => text.to_string(),
        _ => String::new(),
    }
}

fn wanted(model: &DataModel, id: InstanceId) -> Wanted {
    Wanted {
        playing: model.get(id, "Playing") == Ok(Value::Bool(true)),
        id_text: sound_id(model, id),
        settings: Settings {
            volume: number(model, id, "Volume", 0.5).clamp(0.0, MAX_VOLUME) as f32,
            speed: number(model, id, "PlaybackSpeed", 1.0).max(0.0) as f32,
            looped: model.get(id, "Looped") == Ok(Value::Bool(true)),
        },
    }
}

/// Whether the instance is in the game: not destroyed, and under the root.
fn in_game(model: &DataModel, id: InstanceId) -> bool {
    model.is_destroyed(id) == Ok(false) && model.is_descendant_of(id, model.root()) == Ok(true)
}

/// Writes a property scripts cannot set, if it changed.
fn write(model: &mut DataModel, id: InstanceId, name: &str, value: Value) {
    if model.get(id, name).ok().as_ref() != Some(&value) {
        let _ = model.set_unchecked(id, name, value);
    }
}

/// Brings what was told of one `Sound` in line with the tree. Returns false for one
/// no longer in the game, which is forgotten.
fn reconcile_one(state: &SoundState, model: &mut DataModel, id: InstanceId) -> bool {
    let mut tracked = state.tracked.borrow_mut();
    let Some(told) = tracked.get_mut(&id) else {
        return false;
    };
    if !model.contains(id) || !in_game(model, id) {
        if let Some(voice) = told.voice.take() {
            state.push(Command::Stop { voice });
            if model.is_destroyed(id) == Ok(false) {
                write(model, id, "IsPlaying", Value::Bool(false));
            }
        }
        tracked.remove(&id);
        return false;
    }
    let now = wanted(model, id);
    let content = content_key(&now.id_text);
    if content != told.content {
        if let Some(voice) = told.voice.take() {
            state.push(Command::Stop { voice });
        }
        told.content = content.clone();
        told.time = 0.0;
        if !content.is_empty() && state.asked.borrow_mut().insert(content.clone()) {
            state.push(Command::Load {
                content: content.clone(),
            });
        }
        let length = state.lengths.borrow().get(&content).copied();
        write(
            model,
            id,
            "TimeLength",
            Value::Number(length.unwrap_or(0.0)),
        );
        write(model, id, "IsLoaded", Value::Bool(length.is_some()));
    }
    let playing = now.playing && !content.is_empty();
    match (playing, told.voice) {
        (true, None) => {
            let voice = state.new_voice();
            told.voice = Some(voice);
            state.push(Command::Play {
                voice,
                content,
                settings: now.settings,
                from: told.time,
            });
        }
        (false, Some(voice)) => {
            told.voice = None;
            state.push(Command::Stop { voice });
        }
        (true, Some(voice)) if now.settings != told.settings => {
            state.push(Command::Set {
                voice,
                settings: now.settings,
            });
        }
        _ => {}
    }
    told.settings = now.settings;
    write(model, id, "IsPlaying", Value::Bool(told.voice.is_some()));
    true
}

/// Brings what was told of every `Sound` in line with the tree.
pub(crate) fn reconcile(shared: &Shared) {
    let ids: Vec<InstanceId> = shared.sound.tracked.borrow().keys().copied().collect();
    let mut model = shared.model.borrow_mut();
    for id in ids {
        reconcile_one(&shared.sound, &mut model, id);
    }
}

fn fire(shared: &Shared, id: InstanceId, name: &str, args: &[Value]) {
    let fired = shared
        .model
        .borrow_mut()
        .fire(id, &Signal::named(name), args);
    if fired.is_ok() {
        flush_if_immediate(shared);
    }
}

/// The sound part of one step: tells what changed, then lets `dt` seconds pass for
/// every sound that plays and whose clip has loaded. One that reaches its end goes
/// round again if it is looped, firing `DidLoop`; otherwise it stops and fires
/// `Ended`.
pub(crate) fn step(shared: &Shared, dt: f64) {
    reconcile(shared);
    let mut events = Vec::new();
    {
        let state = &shared.sound;
        let lengths = state.lengths.borrow();
        let mut tracked = state.tracked.borrow_mut();
        let mut model = shared.model.borrow_mut();
        for (&id, told) in tracked.iter_mut() {
            if told.voice.is_none() {
                continue;
            }
            let Some(&length) = lengths.get(&told.content) else {
                continue;
            };
            told.time += dt * f64::from(told.settings.speed);
            if told.time >= length {
                let id_text = Value::string(sound_id(&model, id));
                if told.settings.looped && length > 0.0 {
                    told.time %= length;
                    events.push((id, "DidLoop", id_text));
                } else {
                    told.time = 0.0;
                    if let Some(voice) = told.voice.take() {
                        state.push(Command::Stop { voice });
                    }
                    let _ = model.set(id, "Playing", Value::Bool(false));
                    write(&mut model, id, "IsPlaying", Value::Bool(false));
                    events.push((id, "Ended", id_text));
                }
            }
            let _ = model.set_quietly(id, "TimePosition", Value::Number(told.time));
        }
    }
    for (id, name, id_text) in events {
        fire(shared, id, name, &[id_text]);
    }
}

/// Starts listening for every `Sound` that enters the game, and takes those already
/// in it. The runtime does it once, as it is made.
pub(crate) fn watch(shared: &Rc<Shared>) {
    let mut model = shared.model.borrow_mut();
    let root = model.root();
    for id in model.descendants(root).unwrap_or_default() {
        if model.is_a(id, CLASS) == Ok(true) {
            shared.sound.track(id);
        }
    }
    let weak = Rc::downgrade(shared);
    let arrived: Listener = Rc::new(move |args: &[Value]| {
        let (Some(shared), Some(Value::Instance(Some(id)))) = (weak.upgrade(), args.first()) else {
            return;
        };
        if shared.model.borrow().is_a(*id, CLASS) == Ok(true) {
            shared.sound.track(*id);
        }
    });
    let _ = model.connect(root, Signal::DescendantAdded, arrived);
}

/// Says the host takes commands from now on.
pub(crate) fn hear(shared: &Shared) {
    shared.sound.heard.set(true);
}

/// The commands given since they were last taken, after a look at every `Sound`.
pub(crate) fn take_commands(shared: &Shared) -> Vec<Command> {
    reconcile(shared);
    std::mem::take(&mut *shared.sound.commands.borrow_mut())
}

/// Says how long the clip `content` names is, now that it has loaded: from then on
/// a sound that plays it keeps time and ends. `TimeLength` and `IsLoaded` are set
/// and `Loaded` fires on each `Sound` that names it.
pub(crate) fn loaded(shared: &Shared, content: &str, seconds: f64) {
    let content = content_key(content);
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    shared
        .sound
        .lengths
        .borrow_mut()
        .insert(content.clone(), seconds);
    let naming: Vec<(InstanceId, Value)> = {
        let tracked = shared.sound.tracked.borrow();
        let mut model = shared.model.borrow_mut();
        let ids = tracked.iter().filter(|(_, told)| told.content == content);
        ids.map(|(&id, _)| {
            write(&mut model, id, "TimeLength", Value::Number(seconds));
            write(&mut model, id, "IsLoaded", Value::Bool(true));
            (id, Value::string(sound_id(&model, id)))
        })
        .collect()
    };
    for (id, id_text) in naming {
        fire(shared, id, "Loaded", &[id_text]);
    }
}

/// The `Sound` a method was called on.
fn this(shared: &Shared, args: &Args, method: &str) -> mlua::Result<InstanceId> {
    let id = args.this()?;
    if shared.model.borrow().is_a(id, CLASS).unwrap_or(false) {
        Ok(id)
    } else {
        fail(format!(
            "Expected ':' not '.' calling member function {method}"
        ))
    }
}

/// Sets `Playing`, and with it the time to start from, then tells the change at once
/// so that commands keep the order of the calls.
fn set_playing(shared: &Shared, id: InstanceId, playing: bool, from_start: bool) {
    let state = &shared.sound;
    state.track(id);
    {
        let mut model = shared.model.borrow_mut();
        {
            let mut tracked = state.tracked.borrow_mut();
            let told = tracked.entry(id).or_default();
            // Resumed while it plays, it plays on.
            if from_start || !playing {
                if let Some(voice) = told.voice.take() {
                    state.push(Command::Stop { voice });
                }
            }
            if from_start {
                told.time = 0.0;
            }
        }
        let _ = model.set(id, "Playing", Value::Bool(playing));
        let time = state
            .tracked
            .borrow()
            .get(&id)
            .map_or(0.0, |told| told.time);
        let _ = model.set_quietly(id, "TimePosition", Value::Number(time));
        reconcile_one(state, &mut model, id);
    }
}

/// Wraps two functions of one method name: `mine` for an instance of `class`,
/// `other` for anything else. Both report failure as the glue expects, so their
/// results pass through as they are.
pub(crate) fn by_class(
    lua: &Lua,
    shared: &Rc<Shared>,
    class: &'static str,
    mine: Function,
    other: Function,
) -> mlua::Result<Function> {
    let s = Rc::downgrade(shared);
    lua.create_function(move |_, args: MultiValue| {
        let is_mine = match (s.upgrade(), args.front().and_then(instance_of)) {
            (Some(shared), Some(id)) => shared.model.borrow().is_a(id, class) == Ok(true),
            _ => false,
        };
        if is_mine {
            mine.call::<MultiValue>(args)
        } else {
            other.call::<MultiValue>(args)
        }
    })
}

/// Adds the methods of `Sound` to the method table the glue wraps. It comes after
/// the animation's, whose `Play` and `Stop` it shares.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    type Method = fn(&Shared, InstanceId);
    let all: [(&'static str, Method); 4] = [
        ("Play", |s, id| {
            set_playing(s, id, true, true);
            let id_text = Value::string(sound_id(&s.model.borrow(), id));
            fire(s, id, "Played", &[id_text]);
        }),
        ("Stop", |s, id| {
            set_playing(s, id, false, true);
            let id_text = Value::string(sound_id(&s.model.borrow(), id));
            fire(s, id, "Stopped", &[id_text]);
        }),
        ("Pause", |s, id| {
            set_playing(s, id, false, false);
            let id_text = Value::string(sound_id(&s.model.borrow(), id));
            fire(s, id, "Paused", &[id_text]);
        }),
        ("Resume", |s, id| {
            set_playing(s, id, true, false);
            let id_text = Value::string(sound_id(&s.model.borrow(), id));
            fire(s, id, "Resumed", &[id_text]);
        }),
    ];
    for (name, method) in all {
        let s = shared.clone();
        let mine = guard(lua, name, move |_, args| {
            let id = this(&s, &args, name)?;
            method(&s, id);
            flush_if_immediate(&s);
            Ok(LuaValue::Nil)
        })?;
        let function = match methods.raw_get::<Option<Function>>(name)? {
            Some(other) => by_class(lua, shared, CLASS, mine, other)?,
            None => mine,
        };
        methods.raw_set(name, function)?;
    }
    Ok(())
}
