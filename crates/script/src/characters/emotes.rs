//! Emotes. What plays one is the `PlayEmote` of the character's own animation script, the
//! engine's or a game's: `Humanoid:PlayEmoteAsync` and the chat's `/emote` ask that.

use std::cell::Cell;
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, ObjectLike, Table, Value as LuaValue};
use placewright_chat::{EmoteAnswer, NoEmote};
use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::value::asset::reference_to;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_players::appearance::{description, DESCRIPTION};

use crate::remote::{has_a_player, run_function, BINDABLE_FUNCTION, ON_INVOKE};
use crate::runtime::call::{fail, guard, not_its_method, or_fail};
use crate::runtime::services::settle;
use crate::runtime::Shared;

/// Those a script finds on a `Humanoid`, which yield.
pub(crate) const WAITING: [(&str, &str); 2] =
    [("PlayEmote", HUMANOID), ("PlayEmoteAsync", HUMANOID)];

/// The emotes every character has, for a body of fifteen parts and for one of six.
const USUAL: [&str; 7] = [
    "wave", "point", "laugh", "cheer", "dance", "dance2", "dance3",
];
const USUAL_OF_SIX: [&str; 7] = [
    "wave", "point", "laugh", "cheer", "dance1", "dance2", "dance3",
];

/// The function that plays emotes on the character of a `Humanoid`, if something set one.
fn player_of(shared: &Shared, humanoid: InstanceId) -> Option<Function> {
    let function = {
        let model = shared.model.borrow();
        let character = model.parent(humanoid).ok()??;
        let animate = model.find_first_child(character, "Animate").ok()??;
        let found = model.find_first_child(animate, "PlayEmote").ok()??;
        (model.is_a(found, BINDABLE_FUNCTION) == Ok(true)).then_some(found)?
    };
    crate::remote::callback(shared, function, ON_INVOKE)
}

/// Has a character play an emote. `then` hears whether it does, however long the function
/// that plays it takes: false too where there is no such function.
fn play(
    shared: &Rc<Shared>,
    humanoid: InstanceId,
    emote: LuaValue,
    then: impl FnOnce(&Lua, bool) + 'static,
) {
    let Some(lua) = shared.lua.try_upgrade() else {
        return;
    };
    let Some(function) = player_of(shared, humanoid) else {
        return then(&lua, false);
    };
    let then = Rc::new(Cell::new(Some(then)));
    let last = Rc::clone(&then);
    let weak = Rc::downgrade(shared);
    let finish = move |lua: &Lua, values: MultiValue| {
        let said = crate::remote::outcome(ON_INVOKE, values);
        if let (Err(problem), Some(shared)) = (&said, weak.upgrade()) {
            shared.emit(crate::runtime::OutputLevel::Error, problem);
        }
        let plays = matches!(said.as_deref(), Ok([LuaValue::Boolean(true), ..]));
        if let Some(then) = then.take() {
            then(lua, plays);
        }
        Ok(())
    };
    let failed = run_function(shared, ON_INVOKE, function, finish, |_| Ok(vec![emote]));
    // One that waits has not answered yet.
    if let Some(then) = failed.and_then(|_| last.take()) {
        then(&lua, false);
    }
}

/// The name and the asset of the first emote of a name in the description a `Humanoid`
/// wears.
fn worn(
    model: &DataModel,
    humanoid: InstanceId,
    is: impl Fn(&str) -> bool,
) -> Option<(String, i64)> {
    let worn = model
        .find_first_child_of_class(humanoid, DESCRIPTION)
        .ok()??;
    let all = description::emotes(model, worn).into_iter();
    let mut named = all.filter(|(name, _)| is(name));
    named.find_map(|(name, ids)| Some((name, *ids.first()?)))
}

/// An `Animation` for an emote of a description.
fn animation(shared: &Shared, lua: &Lua, name: &str, asset: i64) -> mlua::Result<LuaValue> {
    let animation = {
        let mut model = shared.model.borrow_mut();
        let animation = or_fail(model.create("Animation"))?;
        let content = Value::string(reference_to(asset.max(0) as u64));
        or_fail(model.set(animation, "Name", Value::string(name)))?;
        or_fail(model.set(animation, "AnimationId", content))?;
        animation
    };
    shared.give(lua, animation)
}

/// Adds `Humanoid:PlayEmoteAsync`, which plays an emote of the description the `Humanoid`
/// wears, to the methods that yield.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let yielding: Table = raw.raw_get("yielding")?;
    for (method, _) in WAITING {
        let s = Rc::clone(shared);
        let function = guard(lua, method, move |lua, args| {
            let id = args.this()?;
            if s.model.borrow().is_a(id, HUMANOID) != Ok(true) {
                return not_its_method(method);
            }
            let name = args.cast_string(1)?;
            if !has_a_player(&s) {
                return fail("You can only play emotes on the client");
            }
            let found = worn(&s.model.borrow(), id, |own| own == name);
            let Some((name, asset)) = found else {
                return fail(format!("No emote exists with name {name}"));
            };
            let emote = animation(&s, lua, &name, asset)?;
            let (thread, weak) = (lua.current_thread(), Rc::downgrade(&s));
            play(&s, id, emote, move |lua, plays| {
                if let Some(shared) = weak.upgrade() {
                    settle(&shared, lua, thread, Ok(vec![LuaValue::Boolean(plays)]));
                }
            });
            Ok(())
        })?;
        yielding.raw_set(method, function)?;
    }
    Ok(())
}

/// Plays what `/emote` names on the player's own character: one of those every character
/// has, or else one of its description.
pub(crate) fn of_chat(shared: &Rc<Shared>, name: &str, answer: EmoteAnswer) {
    let name = name.to_lowercase();
    let humanoid = {
        let model = shared.model.borrow();
        let character = crate::interface::devices::local_character(&model);
        character.and_then(|character| model.find_first_child_of_class(character, HUMANOID).ok()?)
    };
    let (Some(humanoid), Some(lua)) = (humanoid, shared.lua.try_upgrade()) else {
        return answer(Some(NoEmote::Unknown));
    };
    if name.is_empty() {
        return answer(Some(NoEmote::Unknown));
    }
    let of_six = shared.model.borrow().read(humanoid).item("RigType", 0) == 0;
    // A body of six parts has a dance of each name, and any of them for the plain one.
    let usual = match name.as_str() {
        "dance" if of_six => {
            let random = lua.globals().get::<Table>("math");
            let random = random.and_then(|math| math.call_function::<u8>("random", (1, 3)));
            Some(format!("dance{}", random.unwrap_or(1)))
        }
        name => {
            let all = if of_six { USUAL_OF_SIX } else { USUAL };
            all.contains(&name).then(|| name.to_owned())
        }
    };
    if let Some(usual) = usual {
        if player_of(shared, humanoid).is_none() {
            return answer(Some(NoEmote::NotSupported));
        }
        // One that does not stand plays none, and nobody is told.
        if let Ok(usual) = lua.create_string(usual) {
            play(shared, humanoid, LuaValue::String(usual), |_, _| {});
        }
        return answer(None);
    }
    if of_six {
        return answer(Some(NoEmote::NotOfSixParts));
    }
    let found = worn(&shared.model.borrow(), humanoid, |own| {
        own.to_lowercase() == name
    });
    let Some((name, asset)) = found else {
        return answer(Some(NoEmote::NotOwned));
    };
    match animation(shared, &lua, &name, asset) {
        Ok(emote) => play(shared, humanoid, emote, move |_, plays| {
            answer((!plays).then_some(NoEmote::AnimationPlaying));
        }),
        Err(error) => shared.report(&error),
    }
}
