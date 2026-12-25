//! The motors of gamepads: `HapticService`, and `HapticEffect`.

use std::cell::RefCell;
use std::collections::HashMap;

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::input::{Rumble, MOTORS};
use placewright_core::{InstanceId, Value};

use super::{item, nothing, one, Methods};
use crate::runtime::call::Args;
use crate::runtime::signal::fire;
use crate::runtime::Shared;

pub(super) const SERVICE_METHODS: Methods = (
    "HapticService",
    &[
        ("GetMotor", get_motor),
        ("SetMotor", set_motor),
        ("IsMotorSupported", is_motor_supported),
        ("IsVibrationSupported", is_supported),
    ],
);
pub(super) const EFFECT_METHODS: Methods = (
    "HapticEffect",
    &[
        ("Play", play),
        ("Stop", stop),
        ("GetWaveformKeys", get_keys),
        ("SetWaveformKeys", set_keys),
    ],
);
pub(super) const SIGNALS: &[&str] = &["Ended"];

/// How hard each kind of effect shakes and for how many seconds, by the number of its
/// `HapticEffectType` item. One that is `Custom` says so itself.
const EFFECTS: [(f32, f32); 6] = [
    (0.0, 0.0),
    (0.15, 0.03),
    (0.35, 0.05),
    (0.5, 0.2),
    (1.0, 0.6),
    (0.7, 0.15),
];

/// What shakes.
#[derive(Default)]
pub(crate) struct HapticState {
    /// What scripts set each motor to, by gamepad.
    motors: RefCell<[[f32; 4]; 8]>,
    /// What the host was last told.
    told: RefCell<[[f32; 4]; 8]>,
    /// The effects that play, and for how long each has.
    playing: RefCell<Vec<(InstanceId, f32)>>,
    /// The points of the effects that were given some: when, and how hard.
    keys: RefCell<HashMap<InstanceId, Vec<[f32; 2]>>>,
    /// The same as scripts gave them.
    given: RefCell<HashMap<InstanceId, mlua::Table>>,
}

/// How hard an effect shakes at a time, and how long it lasts.
fn strength(shared: &Shared, id: InstanceId, at: f32) -> (f32, f32) {
    let kind = shared.model.borrow().read(id).item("Type", 2);
    let keys = shared.haptics.keys.borrow();
    match (kind, keys.get(&id)) {
        (0, Some(keys)) => {
            let last = keys.last().map_or(0.0, |key| key[0]);
            let next = keys.iter().position(|key| key[0] >= at);
            let now = match next {
                None => 0.0,
                Some(0) => keys[0][1],
                Some(next) => {
                    let (a, b) = (keys[next - 1], keys[next]);
                    let share = (at - a[0]) / (b[0] - a[0]).max(1e-6);
                    a[1] + (b[1] - a[1]) * share
                }
            };
            (now.clamp(0.0, 1.0), last)
        }
        _ => EFFECTS.get(kind as usize).copied().unwrap_or_default(),
    }
}

/// Goes on with the effects that play. An effect is felt through every gamepad there is.
pub(crate) fn advance(shared: &Shared, seconds: f64) {
    let playing = std::mem::take(&mut *shared.haptics.playing.borrow_mut());
    let mut ended = Vec::new();
    for (id, at) in playing {
        let there = shared.model.borrow().is_destroyed(id) == Ok(false);
        let (_, length) = strength(shared, id, at);
        let at = at + seconds as f32;
        let looped = there && shared.model.borrow().read(id).flag("Looped", false);
        if there && (at < length || looped && length > 0.0) {
            let at = at % length.max(1e-3);
            shared.haptics.playing.borrow_mut().push((id, at));
        } else if there {
            ended.push(id);
        }
    }
    for id in ended {
        fire(shared, id, "Ended", &[]);
    }
}

/// What changed of how hard the motors are to run since this was last asked.
pub(crate) fn take(shared: &Shared) -> Vec<Rumble> {
    let state = &shared.haptics;
    let felt = {
        let playing = state.playing.borrow().clone();
        let strengths = playing.iter().map(|(id, at)| strength(shared, *id, *at).0);
        strengths.fold(0.0, f32::max)
    };
    let motors = state.motors.borrow();
    let mut told = state.told.borrow_mut();
    let pads = shared.devices.pads.borrow();
    let mut changed = Vec::new();
    for (nth, pad) in pads.iter().enumerate() {
        let now = match pad {
            Some(pad) if pad.rumble => {
                let [large, small, left, right] = motors[nth];
                [large.max(felt), small.max(felt), left, right]
            }
            _ => [0.0; 4],
        };
        if std::mem::replace(&mut told[nth], now) != now {
            changed.push(Rumble {
                pad: nth as u8,
                motors: now,
            });
        }
    }
    changed
}

/// The motor an argument names, if a gamepad has such.
fn motor(args: &Args) -> mlua::Result<Option<usize>> {
    let motor = item(args, 2, "VibrationMotor")? as usize;
    Ok((motor < MOTORS.len()).then_some(motor))
}

fn get_motor(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let pad = super::devices::pad_arg(s, args)?;
    let value = match (pad, motor(args)?) {
        (Some((nth, _)), Some(motor)) => s.haptics.motors.borrow()[nth][motor],
        _ => 0.0,
    };
    one(lua, s, &Value::Number(f64::from(value)))
}

fn set_motor(_: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let pad = super::devices::pad_arg(s, args)?;
    let motor = motor(args)?;
    let value = args.cast_number(3)? as f32;
    if let (Some((nth, _)), Some(motor)) = (pad, motor) {
        s.haptics.motors.borrow_mut()[nth][motor] = value.clamp(0.0, 1.0);
    }
    nothing()
}

fn is_supported(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let pad = super::devices::pad_arg(s, args)?;
    one(lua, s, &Value::Bool(pad.is_some_and(|(_, pad)| pad.rumble)))
}

/// The two in the grips; what turns the triggers is on few gamepads and no host here
/// reaches it.
fn is_motor_supported(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let pad = super::devices::pad_arg(s, args)?;
    let grip = motor(args)?.is_some_and(|motor| motor < 2);
    let has = grip && pad.is_some_and(|(_, pad)| pad.rumble);
    one(lua, s, &Value::Bool(has))
}

/// Plays an effect from its beginning.
pub(super) fn start(shared: &Shared, effect: InstanceId) {
    let mut playing = shared.haptics.playing.borrow_mut();
    playing.retain(|(own, _)| *own != effect);
    playing.push((effect, 0.0));
}

fn play(_: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    start(s, id);
    nothing()
}

fn stop(_: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let mut playing = s.haptics.playing.borrow_mut();
    playing.retain(|(own, _)| *own != id);
    nothing()
}

fn get_keys(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let table = match s.haptics.given.borrow().get(&id) {
        Some(given) => given.clone(),
        None => lua.create_table()?,
    };
    Ok(MultiValue::from_iter([LuaValue::Table(table)]))
}

fn set_keys(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let LuaValue::Table(given) = args.get(1) else {
        return args.bad(1, "table").map(|()| MultiValue::new());
    };
    let copy = lua.create_table()?;
    let mut keys = Vec::new();
    for key in given.sequence_values::<LuaValue>() {
        let key = key?;
        // A `FloatCurveKey`, or a table with the same two members.
        let read = |name: &str| -> Option<f32> {
            let found: LuaValue = match &key {
                LuaValue::Table(key) => key.get(name).ok()?,
                LuaValue::UserData(key) => mlua::ObjectLike::get(key, name).ok()?,
                _ => return None,
            };
            found.as_f64().map(|n| n as f32)
        };
        if let (Some(time), Some(value)) = (read("Time"), read("Value")) {
            keys.push([time, value]);
        }
        copy.raw_push(key)?;
    }
    keys.sort_by(|a, b| a[0].total_cmp(&b[0]));
    s.haptics.keys.borrow_mut().insert(id, keys);
    s.haptics.given.borrow_mut().insert(id, copy);
    nothing()
}
