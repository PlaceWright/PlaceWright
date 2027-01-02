//! Wires: the pins each audio instance has, a `VideoPlayer` and a `VideoDisplay` too, which
//! wires carry something between them, and what is said when that changes.

use std::collections::BTreeMap;
use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use placewright_core::{video, DataModel, InstanceId, Value};
use placewright_sound::SPEAKERS;

use super::{in_game, is};
use crate::instance::{instances, set_if_changed};
use crate::runtime::call::{guard, missing, share_method, Args};
use crate::runtime::signal::fire;
use crate::runtime::Shared;

pub(super) const WIRE: &str = "Wire";
/// The signal of an instance whose wires change.
pub(super) const CHANGED: &str = "WiringChanged";
const INPUT: &str = "Input";
const OUTPUT: &str = "Output";
/// The pin of a compressor that it goes by the loudness of.
pub(super) const SIDECHAIN: &str = "Sidechain";

/// The pins an instance has one way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pins {
    None,
    One,
    /// `Input` and `Sidechain`.
    Two,
    /// One for the whole and one for each channel.
    Channels,
}

/// The classes with pins, and those they have: in, then out.
const CLASSES: [(&str, Pins, Pins); 28] = [
    ("AudioAnalyzer", Pins::One, Pins::None),
    ("AudioChannelMixer", Pins::Channels, Pins::One),
    ("AudioChannelSplitter", Pins::One, Pins::Channels),
    ("AudioChorus", Pins::One, Pins::One),
    ("AudioCompressor", Pins::Two, Pins::One),
    ("AudioDeviceInput", Pins::None, Pins::One),
    ("AudioDeviceOutput", Pins::One, Pins::None),
    ("AudioDistortion", Pins::One, Pins::One),
    ("AudioEcho", Pins::One, Pins::One),
    ("AudioEmitter", Pins::One, Pins::None),
    ("AudioEqualizer", Pins::One, Pins::One),
    ("AudioFader", Pins::One, Pins::One),
    ("AudioFilter", Pins::One, Pins::One),
    ("AudioFlanger", Pins::One, Pins::One),
    ("AudioGate", Pins::One, Pins::One),
    ("AudioLimiter", Pins::One, Pins::One),
    ("AudioListener", Pins::None, Pins::One),
    ("AudioPitchShifter", Pins::One, Pins::One),
    ("AudioPlayer", Pins::None, Pins::One),
    ("AudioRecorder", Pins::One, Pins::None),
    ("AudioReverb", Pins::One, Pins::One),
    ("AudioSpeechToText", Pins::One, Pins::None),
    ("AudioStreamReader", Pins::One, Pins::None),
    ("AudioTextToSpeech", Pins::None, Pins::One),
    ("AudioTremolo", Pins::One, Pins::One),
    ("AudioWindSynthesizer", Pins::None, Pins::One),
    (video::DISPLAY, Pins::One, Pins::None),
    (video::PLAYER, Pins::None, Pins::One),
];

/// The methods every one of them has.
const METHODS: [&str; 3] = ["GetConnectedWires", "GetInputPins", "GetOutputPins"];

pub(super) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    METHODS
        .into_iter()
        .flat_map(|name| CLASSES.iter().map(move |(class, ..)| (name, *class)))
}

fn pins_of(model: &DataModel, id: InstanceId) -> Option<(Pins, Pins)> {
    let class = model.class_name(id).ok()?;
    let found = CLASSES.iter().find(|(name, ..)| *name == &*class)?;
    Some((found.1, found.2))
}

pub(super) fn is_wirable(model: &DataModel, id: InstanceId) -> bool {
    pins_of(model, id).is_some()
}

impl Pins {
    /// Their names, in the order of the alphabet. `whole` is the one for all of it.
    fn names(self, whole: &'static str) -> Vec<&'static str> {
        match self {
            Pins::None => Vec::new(),
            Pins::One => vec![whole],
            Pins::Two => vec![whole, SIDECHAIN],
            Pins::Channels => {
                let mut names: Vec<_> = SPEAKERS.iter().map(|speaker| speaker.name()).collect();
                names.push(whole);
                names.sort_unstable();
                names
            }
        }
    }
}

/// Whether a change of an instance may be one of a wire's.
pub(super) fn matters(shared: &Shared, id: InstanceId) -> bool {
    let model = shared.model.borrow();
    is(&model, id, WIRE) || {
        // What was moved may have a wire, or an end of one, under it.
        !shared.sound.wiring.borrow().0.is_empty() || model.instances_of(WIRE).next().is_some()
    }
}

/// What a wire that carries something joins.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Joined {
    pub(super) source: InstanceId,
    pub(super) source_pin: Rc<str>,
    pub(super) target: InstanceId,
    pub(super) target_pin: Rc<str>,
    /// Whether it carries the picture of a video, and not sound.
    shows: bool,
}

/// The wires that carry something.
#[derive(Debug, Default)]
pub(crate) struct Wiring(
    pub(super) BTreeMap<InstanceId, Joined>,
    /// A higher number for each that was joined later.
    BTreeMap<InstanceId, u64>,
);

impl Wiring {
    /// The player each `VideoDisplay` shows: as in Studio, the one that was wired to it
    /// last, whether or not that has a picture.
    pub(crate) fn displays(&self) -> BTreeMap<InstanceId, InstanceId> {
        let mut last: BTreeMap<InstanceId, (u64, InstanceId)> = BTreeMap::new();
        for (wire, joined) in &self.0 {
            if !joined.shows {
                continue;
            }
            let order = self.1.get(wire).copied().unwrap_or_default();
            let found = last.entry(joined.target).or_insert((order, joined.source));
            if order >= found.0 {
                *found = (order, joined.source);
            }
        }
        last.into_iter().map(|(on, (_, of))| (on, of)).collect()
    }
}

/// What a wire is set to join, if that can be.
fn wanted(model: &DataModel, wire: InstanceId) -> Option<Joined> {
    let read = model.read(wire);
    let joined = Joined {
        source: read.instance("SourceInstance")?,
        source_pin: read.text("SourceName")?,
        target: read.instance("TargetInstance")?,
        target_pin: read.text("TargetName")?,
        shows: is(model, read.instance("TargetInstance")?, video::DISPLAY),
    };
    let (_, out) = pins_of(model, joined.source)?;
    let (into, _) = pins_of(model, joined.target)?;
    let has = |pins: Pins, whole, name: &str| pins.names(whole).contains(&name);
    let all_in = [wire, joined.source, joined.target]
        .into_iter()
        .all(|id| in_game(model, id));
    (all_in
        && has(out, OUTPUT, &joined.source_pin)
        && has(into, INPUT, &joined.target_pin)
        // A player has both pictures and sound, and nothing else has pictures.
        && (!joined.shows || is(model, joined.source, video::PLAYER))
        && joined.source != joined.target)
        .then_some(joined)
}

/// Whether sound that leaves `from` gets to `to`.
fn reaches(wires: &BTreeMap<InstanceId, Joined>, from: InstanceId, to: InstanceId) -> bool {
    let mut seen = vec![from];
    let mut next = 0;
    while let Some(&at) = seen.get(next) {
        if at == to {
            return true;
        }
        next += 1;
        for joined in wires.values().filter(|joined| joined.source == at) {
            if !seen.contains(&joined.target) {
                seen.push(joined.target);
            }
        }
    }
    false
}

/// Finds out which wires carry something now, and tells who listens what changed. One that
/// would have sound go round is not joined while the others are.
pub(crate) fn update(shared: &Shared) {
    let mut told: Vec<(InstanceId, Joined, bool)> = Vec::new();
    {
        let mut model = shared.model.borrow_mut();
        let mut wiring = shared.sound.wiring.borrow_mut();
        let all: Vec<InstanceId> = model.instances_of(WIRE).collect();
        if all.is_empty() && wiring.0.is_empty() {
            return;
        }
        let mut now = BTreeMap::new();
        let mut fresh = Vec::new();
        for wire in all {
            match wanted(&model, wire) {
                Some(joined) if wiring.0.get(&wire) == Some(&joined) => {
                    now.insert(wire, joined);
                }
                Some(joined) => fresh.push((wire, joined)),
                None => {}
            }
        }
        for (wire, joined) in fresh {
            if !reaches(&now, joined.target, joined.source) {
                now.insert(wire, joined);
            }
        }
        for (wire, joined) in &wiring.0 {
            if now.get(wire) != Some(joined) {
                told.push((*wire, joined.clone(), false));
            }
        }
        for (wire, joined) in &now {
            if wiring.0.get(wire) != Some(joined) {
                told.push((*wire, joined.clone(), true));
            }
        }
        for (wire, _, on) in &told {
            let on = *on || now.contains_key(wire);
            if model.contains(*wire) {
                set_if_changed(&mut model, *wire, "Connected", Value::Bool(on));
            }
        }
        let Wiring(was, order) = &mut *wiring;
        order.retain(|wire, _| now.get(wire).is_some_and(|new| was.get(wire) == Some(new)));
        let mut last = order.values().max().copied().unwrap_or_default();
        for (wire, _, on) in &told {
            if *on {
                last += 1;
                order.insert(*wire, last);
            }
        }
        *was = now;
    }
    for (wire, joined, on) in told {
        for (id, pin, other) in [
            (joined.source, &joined.source_pin, joined.target),
            (joined.target, &joined.target_pin, joined.source),
        ] {
            let args = [
                Value::Bool(on),
                Value::String(Rc::clone(pin)),
                Value::Instance(Some(wire)),
                Value::Instance(Some(other)),
            ];
            fire(shared, id, CHANGED, &args);
        }
    }
}

fn connected_wires(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let pin = args.cast_string(1)?;
    update(s);
    let wiring = s.sound.wiring.borrow();
    let wires = wiring.0.iter().filter(|(_, joined)| {
        (joined.source == id && *joined.source_pin == *pin)
            || (joined.target == id && *joined.target_pin == *pin)
    });
    let wires: Vec<InstanceId> = wires.map(|(wire, _)| *wire).collect();
    instances(lua, s, &wires)?.into_lua_multi(lua)
}

/// Adds the methods to the method table the glue wraps.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let classes: Vec<&'static str> = CLASSES.iter().map(|(class, ..)| *class).collect();
    for name in METHODS {
        let s = shared.clone();
        let own = classes.clone();
        let function = guard(lua, name, move |lua, args| {
            let id = args.this_of_any(&s, &own)?;
            if name == "GetConnectedWires" {
                return connected_wires(lua, &s, id, &args);
            }
            let pins = pins_of(&s.model.borrow(), id);
            let (into, out) = pins.unwrap_or((Pins::None, Pins::None));
            let names = if name == "GetInputPins" {
                into.names(INPUT)
            } else {
                out.names(OUTPUT)
            };
            lua.create_sequence_from(names)?.into_lua_multi(lua)
        })?;
        share_method(lua, shared, &methods, name, classes.clone(), function)?;
    }
    Ok(())
}
