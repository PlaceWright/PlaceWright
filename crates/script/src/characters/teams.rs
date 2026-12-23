//! The script API of `Teams` and `Team`.

use mlua::{Lua, MultiValue};
use placewright_core::InstanceId;
use placewright_players::teams;

use super::{list, nothing, Methods};
use crate::runtime::call::Args;
use crate::runtime::Shared;

pub(super) const TEAM_METHODS: Methods = ("Team", &[("GetPlayers", get_players)]);

pub(super) const TEAMS_METHODS: Methods = (
    "Teams",
    &[("GetTeams", get_teams), ("RebalanceTeams", rebalance)],
);

/// The signals the server fires on a `Team`.
pub(super) const SIGNALS: &[&str] = &["PlayerAdded", "PlayerRemoved"];

fn get_players(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let players = teams::players_on(&shared.model.borrow(), id);
    list(lua, shared, &players)
}

fn get_teams(lua: &Lua, shared: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let teams = teams::teams(&shared.model.borrow());
    list(lua, shared, &teams)
}

fn rebalance(_: &Lua, shared: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let mut server = shared.players.borrow_mut();
    server.rebalance_teams(&mut shared.model.borrow_mut());
    nothing()
}
