//! What scripts call on an `Animator`, on the `Humanoid` or `AnimationController` that
//! holds one, and on an `AnimationTrack`.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::{InstanceId, Signal, Value};
use placewright_rig::{bundled, DEFAULT_FADE};

use super::{add, instances, nothing, tracks};
use crate::runtime::call::{cannot_cast, fail, guard, instance_of, missing, or_fail, Args};
use crate::runtime::signal::{flush_if_immediate, SignalRef};
use crate::runtime::{OutputLevel, Shared};
use crate::values::from_lua;

fn load(lua: &Lua, s: &Rc<Shared>, holder: InstanceId, args: &Args) -> mlua::Result<LuaValue> {
    let animation = match args.optional_instance(1)? {
        Some(animation) if s.model.borrow().is_a(animation, "Animation") == Ok(true) => animation,
        Some(_) => return fail("Unable to cast Instance to Animation"),
        None => return missing(1),
    };
    let animator = tracks::animator_of(s, holder)?;
    let track = tracks::load(s, animator, animation)?;
    s.instance(lua, track)
}

/// The joints in a table, or the one joint given.
fn joints(args: &Args) -> mlua::Result<Vec<InstanceId>> {
    match args.get(1) {
        LuaValue::Table(table) => {
            let mut out = Vec::new();
            for item in table.sequence_values::<LuaValue>() {
                let item = item?;
                match instance_of(&item) {
                    Some(id) => out.push(id),
                    None => return cannot_cast(&item, "Instance"),
                }
            }
            Ok(out)
        }
        LuaValue::Nil => missing(1),
        one => match instance_of(one) {
            Some(id) => Ok(vec![id]),
            None => cannot_cast(one, "Array"),
        },
    }
}

/// Adds the methods to the table the glue wraps, and the development library.
pub(super) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    libraries: &Table,
) -> mlua::Result<()> {
    add(
        lua,
        shared,
        raw,
        &[
            ("LoadAnimation", load),
            ("loadAnimation", load),
            ("GetPlayingAnimationTracks", |lua, s, holder, _| {
                let animator = tracks::animator_of(s, holder)?;
                instances(lua, s, &tracks::playing(s, animator))
            }),
            (
                "GetTrackByAnimationId",
                |lua, s, animator, args| match tracks::track_by_id(
                    s,
                    animator,
                    &args.cast_string(1)?,
                ) {
                    Some(track) => s.instance(lua, track),
                    None => nothing(),
                },
            ),
            ("ApplyJointVelocities", |_, s, animator, args| {
                tracks::apply_joint_velocities(s, animator, &joints(args)?);
                nothing()
            }),
            ("StepAnimations", |_, s, animator, args| {
                tracks::step_one(s, animator, args.cast_number(1)?);
                nothing()
            }),
            ("Play", |_, s, track, args| {
                let fade = args.number_or(1, DEFAULT_FADE)?;
                let weight = args.number_or(2, 1.0)?;
                let speed = args.number_or(3, 1.0)?;
                tracks::play(s, track, fade, weight, speed);
                nothing()
            }),
            ("Stop", |_, s, track, args| {
                tracks::stop(s, track, args.number_or(1, DEFAULT_FADE)?);
                nothing()
            }),
            ("AdjustSpeed", |_, s, track, args| {
                tracks::adjust_speed(s, track, args.number_or(1, 1.0)?);
                nothing()
            }),
            ("AdjustWeight", |_, s, track, args| {
                let weight = args.number_or(1, 1.0)?;
                let fade = args.number_or(2, DEFAULT_FADE)?;
                tracks::adjust_weight(s, track, weight, fade);
                nothing()
            }),
            ("GetMarkerReachedSignal", |lua, _, id, args| {
                let signal = Signal::named(tracks::marker_signal(&args.cast_string(1)?));
                let signal = lua.create_userdata(SignalRef { id, signal })?;
                Ok(LuaValue::UserData(signal))
            }),
            ("GetTimeOfKeyframe", |_, s, track, args| {
                let name = args.cast_string(1)?;
                match tracks::time_of_keyframe(s, track, &name) {
                    Some(time) => Ok(LuaValue::Number(time)),
                    None => fail(format!("Could not find a keyframe by that name: {name}")),
                }
            }),
            ("GetParameter", |lua, s, track, args| {
                let value = tracks::parameter(s, track, &args.cast_string(1)?);
                s.to_lua(lua, &value)
            }),
            ("SetParameter", |_, s, track, args| {
                let key = args.cast_string(1)?;
                let mut value = match from_lua(args.get(2)) {
                    Ok(value) => value,
                    Err(_) => return cannot_cast(args.get(2), "Variant"),
                };
                if matches!(value, Value::Number(n) if !n.is_finite()) {
                    let text =
                        format!("SetParameter \"{key}\": the number is not finite; 0 is used");
                    s.emit(OutputLevel::Warn, &text);
                    value = Value::Number(0.0);
                }
                tracks::set_parameter(s, track, key, value);
                nothing()
            }),
            // Only an animation graph has any.
            ("GetParameterDefaults", |lua, s, track, _| {
                let table = lua.create_table()?;
                for (name, value) in tracks::graph_defaults(s, track) {
                    table.raw_set(name, s.to_lua(lua, &value)?)?;
                }
                Ok(LuaValue::Table(table))
            }),
        ],
    )?;

    // TEMPORARY, for development only: `PlaceWrightDev.DefaultRig()` gives a new copy
    // of the default rig, with no parent, so a script can show one that is no player's
    // character.
    let s = shared.clone();
    let default_rig = guard(lua, "DefaultRig", move |lua, _| {
        let rig = or_fail(bundled::default_rig())?;
        let built = rig.build(&mut s.model.borrow_mut());
        let character = or_fail(built)?;
        flush_if_immediate(&s);
        s.instance(lua, character)
    })?;
    let library = lua.create_table()?;
    library.raw_set("DefaultRig", default_rig)?;
    libraries.raw_set("PlaceWrightDev", library)
}
