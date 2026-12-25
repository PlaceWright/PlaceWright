//! The methods of a `Player` that yield the thread that calls them: those that load a
//! character. The character is there as soon as one is called, and what goes wrong is
//! raised at once; the thread goes on in the next step, after the listeners of
//! `CharacterAdded` and its kin. One whose look names models that have not come waits for
//! them first.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::InstanceId;
use placewright_players::appearance::DESCRIPTION;

use super::method_of;
use crate::assets::models::when;
use crate::runtime::call::{guard, instance_of, not_its_method, Args};
use crate::runtime::services::settle;
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::Shared;

const WAITING: [&str; 4] = [
    "LoadCharacter",
    "LoadCharacterAsync",
    "LoadCharacterWithHumanoidDescription",
    "LoadCharacterWithHumanoidDescriptionAsync",
];

/// The models the character waits for: those of the description a call gives, or of how
/// the player looks.
fn needs(shared: &Shared, player: InstanceId, args: &Args) -> Vec<i64> {
    let mut server = shared.players.borrow_mut();
    let mut model = shared.model.borrow_mut();
    let given = instance_of(args.get(1));
    match given.filter(|given| model.is_a(*given, DESCRIPTION) == Ok(true)) {
        Some(given) => server.needs(&model, given),
        None if server.follows() => Vec::new(),
        None => server.needs_to_load(&mut model, player),
    }
}

/// Has each of them yield. It comes after the stores, which make the table of those
/// that do.
pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let yielding: Table = raw.raw_get("yielding")?;
    for name in WAITING {
        let s = Rc::clone(shared);
        let function = guard(lua, name, move |lua, args| {
            let id = args.this()?;
            let Some(method) = method_of(&s.model.borrow(), id, name) else {
                return not_its_method(name);
            };
            let needs = needs(&s, id, &args);
            if !needs.is_empty() {
                let thread = lua.current_thread();
                when(&s, lua, needs, move |shared, lua| {
                    let loaded = method(lua, shared, id, &args);
                    settle(shared, lua, thread, loaded.map(|_| Vec::new()));
                });
                return Ok(());
            }
            method(lua, &s, id, &args)?;
            flush_if_immediate(&s);
            let task = Task::Thread {
                thread: lua.current_thread(),
                args: vec![LuaValue::Boolean(true)],
                resume: ResumeWith::Args,
            };
            s.schedule(task, |scheduler, task| scheduler.wait(0.0, task));
            Ok(())
        })?;
        yielding.raw_set(name, function)?;
    }
    Ok(())
}
