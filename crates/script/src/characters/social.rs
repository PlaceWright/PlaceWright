//! What Roblox's own platform answers about people, answered by a game that has none.
//!
//! The players in the place are known by name and by id, and nobody else is. Nobody has
//! friends, groups or a membership. A question about someone who is not here fails, as
//! it does on the platform when its service is down, so that a script written with
//! `pcall` goes on.

use mlua::{IntoLuaMulti, Lua, MultiValue};
use placewright_core::InstanceId;

use super::players::{players_of, with_id};
use super::Methods;
use crate::runtime::call::{fail, Args};
use crate::runtime::Shared;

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
    ],
);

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
