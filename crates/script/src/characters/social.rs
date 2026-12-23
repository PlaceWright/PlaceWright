//! What Roblox's own platform answers about people, answered by a game that has none.
//!
//! The players in the place are known by name and by id, and nobody else is. Nobody has
//! friends, groups or a membership. A question about someone who is not here fails, as
//! it does on the platform when its service is down, so that a script written with
//! `pcall` goes on.

use mlua::{IntoLuaMulti, Lua, MultiValue};
use placewright_core::{InstanceId, Value};

use placewright_players::Ping;

use super::players::{players_of, with_id};
use super::Methods;
use crate::remote::decides;
use crate::remote::session::local_player;
use crate::runtime::call::{cannot_cast, fail, or_fail, Args};
use crate::runtime::Shared;
use crate::values::from_lua;

pub(super) const PLAYERS_METHODS: Methods = (
    "Players",
    &[
        ("GetNameFromUserIdAsync", name_of),
        ("GetUserIdFromNameAsync", id_of),
        ("GetUserThumbnailAsync", no_picture),
        ("GetFriendsAsync", not_here),
        ("GetCharacterAppearanceInfoAsync", not_here),
        ("GetCharacterAppearanceAsync", not_here),
        ("GetHumanoidDescriptionFromOutfitId", not_here),
        ("GetHumanoidDescriptionFromOutfitIdAsync", not_here),
        ("GetProfileConfigurationFromUserIdAsync", not_here),
        ("BanAsync", not_here),
        ("UnbanAsync", not_here),
        ("GetBanHistoryAsync", not_here),
    ],
);

pub(super) const PLAYER_METHODS: Methods = (
    "Player",
    &[
        ("IsFriendsWith", no),
        ("isFriendsWith", no),
        ("IsFriendsWithAsync", no),
        ("IsBestFriendsWith", no),
        ("IsInGroup", no),
        ("IsInGroupAsync", no),
        ("IsVerified", no),
        ("GetRankInGroup", no_rank),
        ("GetRankInGroupAsync", no_rank),
        ("GetRoleInGroup", guest),
        ("GetRoleInGroupAsync", guest),
        ("GetFriendsOnline", nobody),
        ("GetFriendsOnlineAsync", nobody),
        ("GetFriendsInServerAsync", nobody),
        ("GetFriendsInUniverseAsync", nobody),
        ("GetFriendsWhoPlayedAsync", nobody),
        ("GetJoinData", join_data),
        ("WaitForDataReady", yes),
        ("waitForDataReady", yes),
        ("GetNetworkPing", ping),
        ("PromptAgeCheck", nothing_shown),
        ("AddReplicationFocus", nothing_shown),
        ("RemoveReplicationFocus", nothing_shown),
    ],
);

pub(super) const STARTER_METHODS: Methods = (
    "StarterPlayer",
    &[
        ("GetLoadCharacterLayeredClothing", layered),
        ("SetLoadCharacterLayeredClothing", set_layered),
    ],
);

const LAYERED: &str = "LoadCharacterLayeredClothing";

type Answer = mlua::Result<MultiValue>;

fn not_here(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    fail("this game has no platform to ask")
}

fn no(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    false.into_lua_multi(lua)
}

fn yes(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    true.into_lua_multi(lua)
}

fn no_rank(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    0.into_lua_multi(lua)
}

fn guest(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    "Guest".into_lua_multi(lua)
}

fn nobody(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    lua.create_table()?.into_lua_multi(lua)
}

/// A player comes from nowhere in particular: the documented table with nothing in it.
fn join_data(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    let data = lua.create_table()?;
    data.raw_set("LaunchData", "")?;
    data.into_lua_multi(lua)
}

/// The round trip the host measured, in seconds; none for a player on this machine. A
/// client knows its own alone.
fn ping(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    if !decides(shared) && local_player(shared) != Some(id) {
        return fail("GetNetworkPing can only be called on the local player from a client");
    }
    let model = shared.model.borrow();
    let ping = model.attached::<Ping>(id);
    ping.map_or(0.0, |ping| ping.0.get()).into_lua_multi(lua)
}

/// There is no check of anybody's age, and the whole place is always there: nothing is
/// streamed that a focus could change.
fn nothing_shown(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    super::nothing()
}

fn layered(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let now = shared.model.borrow().get(id, LAYERED);
    let now = now.unwrap_or_else(|_| Value::enum_item(LAYERED, 0));
    shared.to_lua(lua, &now)?.into_lua_multi(lua)
}

fn set_layered(_: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let Ok(mode) = from_lua(args.get(1)) else {
        return cannot_cast(args.get(1), LAYERED);
    };
    or_fail(shared.model.borrow_mut().set(id, LAYERED, mode))?;
    super::nothing()
}

/// No picture, and not ready.
fn no_picture(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> Answer {
    ("", false).into_lua_multi(lua)
}

fn name_of(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let user = args.cast_number(1)? as i64;
    let model = shared.model.borrow();
    match with_id(&model, user).and_then(|player| model.name(player).ok()) {
        Some(name) => name.to_string().into_lua_multi(lua),
        None => fail(format!("no player here has the user id {user}")),
    }
}

fn id_of(lua: &Lua, shared: &Shared, id: InstanceId, args: &Args) -> Answer {
    let name = args.cast_string(1)?;
    let model = shared.model.borrow();
    let named = |player: &InstanceId| {
        let own = model.name(*player);
        own.is_ok_and(|own| own.eq_ignore_ascii_case(&name))
    };
    match players_of(&model, id).iter().find(|player| named(player)) {
        Some(player) => model.read(*player).whole("UserId", 0).into_lua_multi(lua),
        None => fail(format!("no player here is named {name}")),
    }
}
