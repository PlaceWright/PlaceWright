//! The methods of the newer audio instances: playing an `AudioPlayer`, by the mixer's time
//! too; the curves of emitters and listeners and who hears whom; what an analyzer and a
//! filter say; and those of speech and the microphone, which this engine has no service
//! for.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::value::asset::canonical;
use placewright_core::{video, DataModel, InstanceId, Value};
use placewright_sound::mix::Shape;
use placewright_sound::{gain_at, Command};

use super::playing::{act, track, Plan, PlayedAs};
use super::space::{self, Curve};
use super::{is, mixing, PLAYER, SOUND};
use crate::instance::{instances, set_if_changed};
use crate::runtime::call::{add_methods, cannot_cast, fail, guard, instance_of, listed, missing};
use crate::runtime::call::{Args, Method, Methods};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::Shared;
use crate::values::from_lua;

const EMITTER: &str = "AudioEmitter";
const LISTENER: &str = "AudioListener";
const SPEECH: &str = "AudioTextToSpeech";
const MICROPHONE: &str = "AudioDeviceInput";

/// How far from now a time of the mixer's may be, in seconds.
const FAR: f64 = 86_400.0;
/// The most samples a waveform is asked for in.
const MOST_SAMPLES: i64 = 1 << 20;

const PLAYS: [(&str, Method); 3] = [("Play", play), ("Stop", stop), ("Cancel", cancel)];
const CARRIES: [(&str, Method); 5] = [
    ("GetAngleAttenuation", |lua, s, id, _| {
        curve(lua, s, id, ANGLE)
    }),
    ("GetDistanceAttenuation", |lua, s, id, _| {
        curve(lua, s, id, DISTANCE)
    }),
    ("SetAngleAttenuation", |_, s, id, args| {
        set_curve(s, id, args, ANGLE)
    }),
    ("SetDistanceAttenuation", |_, s, id, args| {
        set_curve(s, id, args, DISTANCE)
    }),
    ("GetAudibilityFor", audibility),
];
const SPEAKS: [(&str, Method); 3] = [("Play", nothing), ("Pause", nothing), ("Unload", nothing)];
const HEARS: [(&str, Method); 2] = [
    ("GetUserIdAccessList", access_list),
    ("SetUserIdAccessList", set_access_list),
];
const MEASURES: [(&str, Method); 1] = [("GetSpectrum", spectrum)];
const FILTERS: [(&str, Method); 1] = [("GetGainAt", filter_gain)];
const INTERACTS: [(&str, &str, Method); 2] = [
    (EMITTER, "GetInteractingListeners", interacting),
    (LISTENER, "GetInteractingEmitters", interacting),
];

/// Each class with its methods.
const ALL: [Methods; 7] = [
    (PLAYER, &PLAYS),
    (EMITTER, &CARRIES),
    (LISTENER, &CARRIES),
    (SPEECH, &SPEAKS),
    (MICROPHONE, &HEARS),
    ("AudioAnalyzer", &MEASURES),
    ("AudioFilter", &FILTERS),
];

/// The methods that yield the thread that calls them, and whose they are.
const YIELDING: [(&str, &[&str]); 2] = [
    ("GetWaveformAsync", &[PLAYER, SPEECH]),
    ("LoadAsync", &[SPEECH, video::PLAYER]),
];

pub(super) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let plain = listed(&ALL);
    let two = INTERACTS.iter().map(|(class, name, _)| (*name, *class));
    let yielding = YIELDING
        .iter()
        .flat_map(|(name, classes)| classes.iter().map(move |class| (*name, *class)));
    plain.chain(two).chain(yielding)
}

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    for (class, list) in ALL {
        add_methods(lua, shared, raw, class, list)?;
    }
    for (class, name, method) in INTERACTS {
        add_methods(lua, shared, raw, class, &[(name, method)])?;
    }
    Ok(())
}

fn nothing(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    Ok(MultiValue::new())
}

/// The time `Play` or `Stop` was asked for at, if one was: none for one that has passed.
fn time_asked(s: &Shared, args: &Args, method: &str) -> mlua::Result<Option<f64>> {
    if args.get(1).is_nil() {
        return Ok(None);
    }
    let at = args.cast_number(1)?;
    let now = s.sound.mixer.get().now();
    let far = (at - now).abs();
    if far.is_nan() || far >= FAR {
        return fail(format!(
            "AudioPlayer:{method}(atTime) can only use times based on SoundService:GetMixerTime()"
        ));
    }
    Ok(Some(at))
}

/// Has the player play or stop at a time, and gives the number the plan goes by.
fn plan(s: &Shared, id: InstanceId, plays: bool, at: f64) -> i64 {
    track(s, id);
    let ticket = s.sound.next_ticket() as i64;
    let mut model = s.model.borrow_mut();
    let mut records = s.sound.records.borrow_mut();
    if let Some(record) = records.get_mut(&id) {
        record.plans.push(Plan { ticket, plays, at });
        record.plans.sort_by(|a, b| a.at.total_cmp(&b.at));
        if plays && !record.playing {
            record.wait_from_here(&s.sound);
        }
        record.tell_playing(&mut model, id);
    }
    ticket
}

fn play_or_stop(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
    plays: bool,
) -> mlua::Result<MultiValue> {
    let (method, done) = if plays {
        ("Play", PlayedAs::Play)
    } else {
        ("Stop", PlayedAs::Stop)
    };
    let at = time_asked(s, args, method)?;
    let given = match at {
        Some(at) if at > s.sound.mixer.get().now() => {
            LuaValue::Number(plan(s, id, plays, at) as f64)
        }
        at => {
            // What was planned before is given up.
            if let Some(record) = s.sound.records.borrow_mut().get_mut(&id) {
                record.plans.clear();
            }
            act(s, id, done, 0);
            match at {
                Some(_) => LuaValue::Number(s.sound.next_ticket() as f64),
                None => LuaValue::Nil,
            }
        }
    };
    flush_if_immediate(s);
    given.into_lua_multi(lua)
}

fn play(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    play_or_stop(lua, s, id, args, true)
}

fn stop(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    play_or_stop(lua, s, id, args, false)
}

fn cancel(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let found = if args.get(1).is_nil() {
        false
    } else {
        let ticket = args.cast_number(1)? as i64;
        let mut model = s.model.borrow_mut();
        let mut records = s.sound.records.borrow_mut();
        records.get_mut(&id).is_some_and(|record| {
            let before = record.plans.len();
            record.plans.retain(|plan| plan.ticket != ticket);
            record.tell_playing(&mut model, id);
            record.plans.len() < before
        })
    };
    flush_if_immediate(s);
    found.into_lua_multi(lua)
}

/// A curve's property, the furthest its keys go, and the method that sets it.
type Kind = (&'static str, f32, &'static str);
const ANGLE: Kind = ("AngleAttenuation", 180.0, "SetAngleAttenuation");
const DISTANCE: Kind = ("DistanceAttenuation", f32::MAX, "SetDistanceAttenuation");

fn curve(lua: &Lua, s: &Shared, id: InstanceId, (property, ..): Kind) -> mlua::Result<MultiValue> {
    let curve = Curve::read(&s.model.borrow(), id, property);
    let table = lua.create_table()?;
    for [x, y] in curve.points() {
        table.raw_set(*x, *y)?;
    }
    table.into_lua_multi(lua)
}

fn set_curve(
    s: &Shared,
    id: InstanceId,
    args: &Args,
    (property, furthest, method): Kind,
) -> mlua::Result<MultiValue> {
    let mut points = Vec::new();
    // Anything but a table puts it back as it was at first.
    if let LuaValue::Table(table) = args.get(1) {
        let class = s.model.borrow().class_name(id).unwrap_or_default();
        for pair in table.pairs::<LuaValue, LuaValue>() {
            let (key, value) = pair?;
            let number = |value: &LuaValue| match value {
                LuaValue::Integer(n) => Some(*n as f32),
                LuaValue::Number(n) => Some(*n as f32),
                _ => None,
            };
            let Some(x) = number(&key) else {
                return fail(format!("{class}:{method}: numeric key expected."));
            };
            let Some(y) = number(&value) else {
                return fail(format!("{class}:{method}: numeric value expected."));
            };
            points.push([x.clamp(0.0, furthest), y.clamp(0.0, 1.0)]);
        }
    }
    let mut model = s.model.borrow_mut();
    set_if_changed(&mut model, id, property, Curve::of(points).write());
    Ok(MultiValue::new())
}

/// An emitter and a listener, given either and then the other.
fn in_order(model: &DataModel, id: InstanceId, other: InstanceId) -> (InstanceId, InstanceId) {
    if is(model, id, EMITTER) {
        (id, other)
    } else {
        (other, id)
    }
}

fn audibility(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let given = args.get(1);
    let model = s.model.borrow();
    let wanted = if is(&model, id, EMITTER) {
        LISTENER
    } else {
        EMITTER
    };
    let Some(other) = instance_of(given).filter(|other| is(&model, *other, wanted)) else {
        return if given.is_nil() {
            missing(1)
        } else {
            cannot_cast(given, wanted)
        };
    };
    let (emitter, listener) = in_order(&model, id, other);
    let place = space::audible(&model, emitter, listener);
    place
        .map_or(0.0, |place| f64::from(place.gain))
        .into_lua_multi(lua)
}

fn interacting(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let found: Vec<InstanceId> = {
        let model = s.model.borrow();
        let class = if is(&model, id, EMITTER) {
            LISTENER
        } else {
            EMITTER
        };
        let all = model.instances_of(class);
        all.filter(|other| {
            let (emitter, listener) = in_order(&model, id, *other);
            super::in_game(&model, *other) && space::interact(&model, emitter, listener)
        })
        .collect()
    };
    instances(lua, s, &found)?.into_lua_multi(lua)
}

fn spectrum(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let on = s.model.borrow().read(id).flag("SpectrumEnabled", true);
    let levels = mixing::level(&s.sound, id, |level| level.spectrum.clone());
    let levels = levels.filter(|_| on).unwrap_or_default();
    lua.create_sequence_from(levels)?.into_lua_multi(lua)
}

fn filter_gain(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let at = args.cast_number(1)? as f32;
    let model = s.model.borrow();
    let read = model.read(id);
    let number = |name: &str| read.number(name, 0.0);
    let shape = Shape::numbered(read.item("FilterType", 0));
    let gain = gain_at(shape, number("Frequency"), number("Gain"), number("Q"), at);
    f64::from(gain).into_lua_multi(lua)
}

fn access_list(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let list = s.sound.access.borrow().get(&id).cloned();
    lua.create_sequence_from(list.unwrap_or_default())?
        .into_lua_multi(lua)
}

fn set_access_list(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let LuaValue::Table(table) = args.get(1) else {
        return args.bad(1, "table");
    };
    let list: Vec<f64> = table.sequence_values().collect::<mlua::Result<_>>()?;
    s.sound.access.borrow_mut().insert(id, list);
    Ok(MultiValue::new())
}

/// Has a thread go on in the next step with a value.
pub(crate) fn go_on(lua: &Lua, s: &Shared, value: LuaValue) {
    let task = Task::Thread {
        thread: lua.current_thread(),
        args: vec![LuaValue::Boolean(true), value],
        resume: ResumeWith::Args,
        parallel: false,
    };
    s.schedule(task, |scheduler, task| scheduler.wait(0.0, task));
}

pub(super) fn register_yielding(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let yielding: Table = raw.raw_get("yielding")?;
    let s = Rc::clone(shared);
    let waveform = guard(lua, "GetWaveformAsync", move |lua, args| {
        let id = args.this_of_any(&s, &[PLAYER, SPEECH])?;
        let given = args.get(1);
        let range = match from_lua(given) {
            Ok(Value::NumberRange(range)) => range,
            Ok(Value::Nil) => return missing(1),
            _ => return cannot_cast(given, "NumberRange"),
        };
        let samples = args.cast_number(2)? as i64;
        let content = {
            let model = s.model.borrow();
            canonical(&model.read(id).content_id("AudioContent"))
        };
        let state = &s.sound;
        let any = samples > 0 && !content.is_empty() && range.max > range.min;
        if !any || !state.heard.get() {
            go_on(lua, &s, LuaValue::Table(lua.create_table()?));
            return Ok(());
        }
        let ticket = state.next_ticket();
        state
            .waveforms
            .borrow_mut()
            .push((ticket, s.waiting_thread(lua)));
        state.ask(&content);
        state.push(Command::Waveform {
            ticket,
            content,
            from: range.min.into(),
            to: range.max.into(),
            samples: samples.min(MOST_SAMPLES) as usize,
        });
        Ok(())
    })?;
    yielding.raw_set("GetWaveformAsync", waveform)?;
    let s = Rc::clone(shared);
    // Speech is made by a service of the platform's, which there is none of here.
    let load = guard(lua, "LoadAsync", move |lua, args| {
        let id = args.this_of_any(&s, &[SPEECH, video::PLAYER])?;
        if is(&s.model.borrow(), id, video::PLAYER) {
            return crate::playback::video::load(lua, &s, id);
        }
        let status = Value::enum_item("AssetFetchStatus", crate::playback::video::FAILURE);
        go_on(lua, &s, s.to_lua(lua, &status)?);
        Ok(())
    })?;
    yielding.raw_set("LoadAsync", load)
}

/// Gives a waveform to the thread that waits for it.
pub(super) fn answer(shared: &Rc<Shared>, ticket: u64, samples: &[f32]) {
    let mut waiting = shared.sound.waveforms.borrow_mut();
    let Some(at) = waiting.iter().position(|(number, _)| *number == ticket) else {
        return;
    };
    let (_, thread) = waiting.remove(at);
    drop(waiting);
    let table = shared
        .lua
        .try_upgrade()
        .and_then(|lua| lua.create_sequence_from(samples.iter().copied()).ok());
    if let Some(table) = table {
        let args = [LuaValue::Boolean(true), LuaValue::Table(table)];
        shared.resume(&thread, args.into_iter().collect());
    }
}

/// The sound `PlayLocalSound` is given.
pub(super) fn sound_given(s: &Shared, args: &Args) -> Option<InstanceId> {
    instance_of(args.get(1)).filter(|id| is(&s.model.borrow(), *id, SOUND))
}
