//! `KeyframeSequenceProvider` and `AnimationClipProvider`: an animation a script built
//! gets an id to play it by, and an animation of the game is given as instances.

use std::rc::Rc;

use mlua::{Lua, Table, Thread, Value as LuaValue};
use placewright_core::value::asset::canonical;
use placewright_core::DataModel;
use placewright_rig::build_sequence;

use super::library::{AnimationAsset, Found, Known};
use super::{add, CLIPS, KEYFRAMES};
use crate::runtime::call::{cannot_cast, error_message, fail, guard, missing, or_fail, Args};
use crate::runtime::Shared;

const SEQUENCE: &str = "KeyframeSequence";
const CLIP: &str = "AnimationClip";

/// A thread that asked for an animation, and the class it wants.
pub(crate) struct Waiting {
    thread: Thread,
    class: &'static str,
}

/// Registers the animation given under an id of its own that begins with `scheme`, as
/// it is now: what a script changes in it later does not change what the id plays.
fn register_clip(
    lua: &Lua,
    s: &Rc<Shared>,
    args: &Args,
    class: &str,
    scheme: &str,
) -> mlua::Result<LuaValue> {
    let Some(given) = args.optional_instance(1)? else {
        return missing(1);
    };
    let kept = {
        let model = s.model.borrow();
        if !model.read(given).is(class) {
            return cannot_cast(args.get(1), class);
        }
        let mut kept = DataModel::new(model.class_db().clone());
        let copy = or_fail(kept.copy_from(&model, given))?;
        (Rc::new(kept), copy)
    };
    let library = &s.animation.library;
    let id = library.new_id(scheme);
    let from = kept.0.clone();
    let tree: super::ClipTree = Rc::new(move || {
        let mut out = DataModel::new(from.class_db().clone());
        let copy = out.copy_from(&from, kept.1).ok()?;
        Some((out, copy))
    });
    match AnimationAsset::read(&kept.0, kept.1, Some(tree)) {
        Ok(asset) => library.add(&id, asset),
        Err(why) => return fail(format!("the animation graph cannot be played: {why}")),
    }
    Ok(LuaValue::String(lua.create_string(id)?))
}

/// The animation as new instances in the game's tree, with no parent.
fn instances_of(lua: &Lua, s: &Shared, known: &Known, class: &str) -> mlua::Result<LuaValue> {
    let made = {
        let mut model = s.model.borrow_mut();
        match &known.tree {
            Some(tree) => {
                let Some((from, id)) = tree() else {
                    return fail("the animation's file could not be read again");
                };
                if !from.read(id).is(class) {
                    return fail(format!("the animation is not a {class}"));
                }
                or_fail(model.copy_from(&from, id))?
            }
            None => or_fail(build_sequence(&mut model, &known.clip))?,
        }
    };
    s.instance(lua, made)
}

/// Resumes a thread that waits with what the glue takes: `true` and the animation, or
/// `false` and why not.
fn give(s: &Shared, waiting: &Waiting, found: Found, id: &str) {
    let Some(lua) = s.lua.try_upgrade() else {
        return;
    };
    let made = match found {
        Found::Known(known) => instances_of(&lua, s, &known, waiting.class),
        _ => fail(format!("the game has no animation \"{id}\"")),
    };
    let answer = match made {
        Ok(made) => vec![LuaValue::Boolean(true), made],
        Err(error) => match lua.create_string(error_message(&error)) {
            Ok(text) => vec![LuaValue::Boolean(false), LuaValue::String(text)],
            Err(error) => return s.report(&error),
        },
    };
    s.resume(&waiting.thread, answer);
}

/// Answers the threads that wait for an animation.
pub(super) fn answer(s: &Rc<Shared>, id: &str) {
    let waiting = s.animation.waiting.borrow_mut().remove(id);
    for waiting in waiting.unwrap_or_default() {
        give(s, &waiting, s.animation.library.find(id), id);
    }
}

/// Starts to get an animation for the thread that calls, which the glue then yields.
fn get(lua: &Lua, s: &Rc<Shared>, args: &Args, class: &'static str) -> mlua::Result<()> {
    let id = canonical(&args.cast_string(1)?);
    let waiting = Waiting {
        thread: lua.current_thread(),
        class,
    };
    match s.animation.library.find(&id) {
        Found::Coming => {
            let mut all = s.animation.waiting.borrow_mut();
            all.entry(id).or_default().push(waiting);
        }
        found => {
            // The thread has to have yielded before it is resumed.
            let action: crate::runtime::task::HostAction =
                Box::new(move |s| give(s, &waiting, found, &id));
            s.schedule(
                crate::runtime::task::Task::Host(action),
                |scheduler, task| scheduler.defer(task),
            );
        }
    }
    Ok(())
}

/// Adds the methods that answer at once to the table the glue wraps.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    const HASH: &str = "rbxassetid://hash=";
    const ACTIVE: &str = "active://";
    add(
        lua,
        shared,
        raw,
        &[
            ("RegisterKeyframeSequence", |lua, s, _, args| {
                register_clip(lua, s, args, SEQUENCE, HASH)
            }),
            ("RegisterActiveKeyframeSequence", |lua, s, _, args| {
                register_clip(lua, s, args, SEQUENCE, ACTIVE)
            }),
            ("RegisterAnimationClip", |lua, s, _, args| {
                register_clip(lua, s, args, CLIP, HASH)
            }),
            ("RegisterActiveAnimationClip", |lua, s, _, args| {
                register_clip(lua, s, args, CLIP, ACTIVE)
            }),
            ("GetAnimations", |_, _, _, _| fail(NO_INVENTORY)),
            ("GetAnimationsAsync", |_, _, _, _| fail(NO_INVENTORY)),
        ],
    )
}

const NO_INVENTORY: &str =
    "a user's animations are kept by the platform, which this game is not on";

/// Adds the methods that wait to the table the glue wraps to yield. It comes after the
/// stores, which make that table.
pub(crate) fn register_yielding(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let yielding: Table = raw.raw_get("yielding")?;
    let s = shared.clone();
    yielding.raw_set(
        "GetKeyframeSequenceAsync",
        guard(lua, "GetKeyframeSequenceAsync", move |lua, args| {
            args.this_of(&s, KEYFRAMES)?;
            get(lua, &s, &args, SEQUENCE)
        })?,
    )?;
    let s = shared.clone();
    yielding.raw_set(
        "GetAnimationClipAsync",
        guard(lua, "GetAnimationClipAsync", move |lua, args| {
            args.this_of(&s, CLIPS)?;
            get(lua, &s, &args, CLIP)
        })?,
    )
}
