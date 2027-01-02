//! Sounds as scripts see them: `Sound` with its groups and effects, the newer audio
//! instances and their wires, and `SoundService`; and the mix that tells the host's
//! output what is to be heard.
//!
//! The tree decides: what plays, where it is and through what it goes is read from it, and
//! each frame the whole is made into one [`Mix`](placewright_sound::Mix), which the host is
//! given when it differs from the last. A sound's time runs here, by the step, once the
//! host has said how long its clip is; so `Ended` fires on time whether or not anything is
//! heard.
//!
//! - `playing`: what each `Sound` and `AudioPlayer` is doing, and what crosses to clients.
//! - `ranges`: how far each number may be set.
//! - `effects`: what each effect of the tree is to the output.
//! - `space`: where sounds are, how far they carry, and the listener.
//! - `obstacles`: what is between a sound and its listener.
//! - `wiring`: the pins and the wires between them.
//! - `players`: the methods of `AudioPlayer` and of the instances like it.
//! - `service`: the methods of `SoundService`, and the listener a place has by default.
//! - `passing`: sounds that play on without an instance of their own.
//! - `mixing`: the mix.

mod effects;
mod mixing;
mod obstacles;
mod passing;
pub(crate) mod players;
mod playing;
mod ranges;
mod service;
mod space;
pub(crate) mod wiring;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use mlua::{Lua, Table, Thread};
use placewright_core::value::asset::canonical;
use placewright_core::{DataModel, InstanceId, Listener, Signal, Value};
use placewright_sound::{Command, Mix, Reading};

use crate::runtime::collecting::{forget, Gone};
use crate::runtime::Shared;

pub(crate) use playing::{play_for_client, PlayedAs};
pub(crate) use ranges::constrained;
pub(crate) use space::listener;

/// The class.
const SOUND: &str = "Sound";
const PLAYER: &str = "AudioPlayer";
const SERVICE: &str = "SoundService";

/// The signals sounds and wires fire.
pub(crate) const SIGNALS: [(&str, &[&str]); 2] = [
    (
        SOUND,
        &[
            "Played", "Paused", "Resumed", "Stopped", "Ended", "DidLoop", "Loaded",
        ],
    ),
    (PLAYER, &["Ended", "Looped"]),
];

/// The signal of what is wired to an instance.
pub(crate) const WIRING_CHANGED: &str = wiring::CHANGED;

/// Whether an instance fires the signal of that name for what is wired to it.
pub(crate) fn fires_wiring(model: &DataModel, id: InstanceId, name: &str) -> bool {
    name == wiring::CHANGED && wiring::is_wirable(model, id)
}

/// The methods the classes of sound have, each with its class.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    playing::METHODS
        .into_iter()
        .chain(players::methods())
        .chain(service::METHODS)
        .chain(wiring::methods())
}

/// Every sound in the game, and what the host was told and said of them.
#[derive(Default)]
pub(crate) struct SoundState {
    records: RefCell<BTreeMap<InstanceId, playing::Record>>,
    /// The sounds that play on without an instance.
    passing: RefCell<Vec<passing::Passing>>,
    /// How long each clip that has loaded is, in seconds, by content.
    lengths: RefCell<HashMap<String, f64>>,
    /// The content each `Load` was given for.
    asked: RefCell<HashSet<String>>,
    commands: RefCell<Vec<Command>>,
    /// Whether the host takes commands. Until it says so none are kept.
    heard: Cell<bool>,
    /// The mix the host was last given.
    told: RefCell<Mix>,
    numbers: RefCell<mixing::Numbers>,
    /// Counts the times any voice was to go on from another place.
    last_cue: Cell<u64>,
    reading: RefCell<Reading>,
    mixer: Cell<service::Mixer>,
    /// What `SetListener` was given.
    listener: RefCell<Option<(u32, Value)>>,
    /// The instances the default listener is made of.
    default_listener: RefCell<Option<service::DefaultListener>>,
    motion: RefCell<space::Motion>,
    obstacles: RefCell<obstacles::Obstacles>,
    pub(crate) wiring: RefCell<wiring::Wiring>,
    waveforms: RefCell<Vec<(u64, Thread)>>,
    last_ticket: Cell<u64>,
    /// The user ids of each `AudioDeviceInput`'s list.
    access: RefCell<HashMap<InstanceId, Vec<f64>>>,
}

impl SoundState {
    /// Forgets instances that are gone.
    pub(crate) fn forget(&self, gone: &Gone) {
        forget(&self.access, gone);
    }

    /// Whether the instance is what `SetListener` was given.
    pub(crate) fn is_listener(&self, id: InstanceId) -> bool {
        matches!(&*self.listener.borrow(), Some((_, Value::Instance(Some(own)))) if *own == id)
    }

    fn push(&self, command: Command) {
        if self.heard.get() {
            self.commands.borrow_mut().push(command);
        }
    }

    pub(crate) fn next_cue(&self) -> u64 {
        self.last_cue.set(self.last_cue.get() + 1);
        self.last_cue.get()
    }

    fn next_ticket(&self) -> u64 {
        self.last_ticket.set(self.last_ticket.get() + 1);
        self.last_ticket.get()
    }

    /// Asks for a clip, once.
    fn ask(&self, content: &str) {
        if !content.is_empty() && self.asked.borrow_mut().insert(content.to_owned()) {
            self.push(Command::Load {
                content: content.to_owned(),
            });
        }
    }
}

/// Whether the instance is in the game: not destroyed, and under the root.
fn in_game(model: &DataModel, id: InstanceId) -> bool {
    model.is_destroyed(id) == Ok(false) && model.is_descendant_of(id, model.root()) == Ok(true)
}

fn is(model: &DataModel, id: InstanceId, class: &str) -> bool {
    model.is_a(id, class) == Ok(true)
}

/// Whether something of this name is not to be read before the wires were looked at.
pub(crate) fn refresh(shared: &Shared, id: InstanceId, key: &str) {
    if key == "Connected" && is(&shared.model.borrow(), id, wiring::WIRE) {
        wiring::update(shared);
    }
}

/// Does what a property a script set asks for.
pub(crate) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    match property {
        "TimePosition" | "Playing" => playing::was_set(shared, id, property),
        "Parent" | "SourceInstance" | "SourceName" | "TargetInstance" | "TargetName"
            if wiring::matters(shared, id) =>
        {
            wiring::update(shared);
        }
        _ => {}
    }
}

/// What a script reads of a sound that the tree does not keep.
pub(crate) fn worked_out(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    key: &str,
) -> Option<Value> {
    let sound = |class: &str| is(model, id, class);
    match key {
        "TimePosition" if sound(SOUND) || sound(PLAYER) => {
            let records = shared.sound.records.borrow();
            records.get(&id).map(|record| Value::Number(record.time))
        }
        "IsPlaying" if sound(SOUND) => Some(Value::Bool(model.read(id).flag("Playing", false))),
        "IsPaused" if sound(SOUND) => Some(Value::Bool(!model.read(id).flag("Playing", false))),
        "PlaybackLoudness" if sound(SOUND) => {
            let loud = mixing::loudness(&shared.sound, id).unwrap_or(0.0);
            Some(Value::Number((f64::from(loud) * 1000.0).min(1000.0)))
        }
        "PeakLevel" | "RmsLevel" if sound("AudioAnalyzer") => {
            let level = mixing::level(&shared.sound, id, |level| match key {
                "PeakLevel" => level.peak,
                _ => level.rms,
            });
            Some(Value::Number(level.unwrap_or(0.0).into()))
        }
        _ => None,
    }
}

/// The sound part of one step: takes what changed, then lets `dt` seconds pass for every
/// sound that plays and whose clip has loaded.
pub(crate) fn step(shared: &Shared, dt: f64) {
    service::pass_time(&shared.sound, dt);
    service::keep_listener(shared);
    wiring::update(shared);
    playing::reconcile(shared);
    space::follow(shared, dt);
    playing::advance(shared, dt);
    passing::advance(shared, dt);
}

/// Starts listening for every sound that enters the game, and takes those already in it.
/// The runtime does it once, as it is made.
pub(crate) fn watch(shared: &Rc<Shared>) {
    let mut model = shared.model.borrow_mut();
    let root = model.root();
    let mut found = Vec::new();
    for id in model.descendants(root).unwrap_or_default() {
        if playing::Kind::of(&model, id).is_some() {
            found.push(id);
        }
    }
    let weak = Rc::downgrade(shared);
    let arrived: Listener = Rc::new(move |args: &[Value]| {
        let (Some(shared), Some(Value::Instance(Some(id)))) = (weak.upgrade(), args.first()) else {
            return;
        };
        playing::track(&shared, *id);
    });
    let _ = model.connect(root, Signal::DescendantAdded, arrived);
    let weak = Rc::downgrade(shared);
    model.watch_leaving(Rc::new(move |model, leaving| {
        if let Some(shared) = weak.upgrade() {
            passing::left(&shared.sound, model, leaving);
        }
    }));
    drop(model);
    for id in found {
        playing::track(shared, id);
    }
}

/// Says the host takes commands from now on.
pub(crate) fn hear(shared: &Shared) {
    shared.sound.heard.set(true);
}

/// The commands given since they were last taken, after a look at every sound.
pub(crate) fn take_commands(shared: &Shared) -> Vec<Command> {
    wiring::update(shared);
    playing::reconcile(shared);
    let state = &shared.sound;
    if state.heard.get() {
        let mix = mixing::mix(shared);
        if *state.told.borrow() != mix {
            state.told.replace(mix.clone());
            state.push(Command::Mix(mix));
        }
    }
    state.commands.take()
}

/// Says how long the clip `content` names is, now that it has loaded: from then on a
/// sound that plays it keeps time and ends. `TimeLength` and `IsLoaded` are set and
/// `Loaded` fires on each `Sound` that names it.
pub(crate) fn loaded(shared: &Shared, content: &str, seconds: f64) {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    let mut lengths = shared.sound.lengths.borrow_mut();
    lengths.insert(canonical(content), seconds);
    drop(lengths);
    playing::reconcile(shared);
}

/// Takes what the host's output measures of the mix it plays; None from one that plays
/// nothing.
pub(crate) fn measured(shared: &Shared, reading: Option<Reading>) {
    let state = &shared.sound;
    state.mixer.set(state.mixer.get().heard(reading.as_ref()));
    state.reading.replace(reading.unwrap_or_default());
}

/// Takes the answer to a `Waveform`.
pub(crate) fn waveform(shared: &Rc<Shared>, ticket: u64, samples: &[f32]) {
    players::answer(shared, ticket, samples);
}

/// Adds the methods to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    playing::register(lua, shared, raw)?;
    players::register(lua, shared, raw)?;
    service::register(lua, shared, raw)?;
    wiring::register(lua, shared, raw)
}

/// Has the methods that wait do so. It comes after the stores, which make the table of
/// those that do.
pub(crate) fn register_yielding(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    players::register_yielding(lua, shared, raw)
}
