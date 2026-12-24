//! The parties of `SocialService`. The platform makes them, and a game of its own has
//! none: every player's `PartyId` is empty, and a party has nobody in it.

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::InstanceId;

use super::finish;
use crate::remote::decides;
use crate::runtime::call::{fail, guard, Args, Method};
use crate::runtime::Shared;

pub(super) const SERVICE: &str = "SocialService";

pub(super) const METHODS: &[(&str, Method)] = &[("GetPlayersByPartyId", by_party)];

fn by_party(lua: &Lua, _: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    args.cast_string(1)?;
    Ok(MultiValue::from_iter([LuaValue::Table(
        lua.create_table()?,
    )]))
}

pub(super) fn register_yielding(
    lua: &Lua,
    shared: &Rc<Shared>,
    yielding: &Table,
) -> mlua::Result<()> {
    let s = shared.clone();
    let party = guard(lua, "GetPartyAsync", move |lua, args| {
        args.this_of(&s, SERVICE)?;
        if !decides(&s) {
            return fail("GetPartyAsync can only be called from the server");
        }
        args.cast_string(1)?;
        let nobody = LuaValue::Table(lua.create_table()?);
        finish(&s, lua.current_thread(), Ok(vec![nobody]));
        Ok(())
    })?;
    yielding.raw_set("GetPartyAsync", party)
}
