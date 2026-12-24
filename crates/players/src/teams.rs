//! Which team each player is on.
//!
//! `Player.Team`, `Player.TeamColor` and `Player.Neutral` say one thing three ways. A
//! script may set any of them; [`Teams::refresh`] sees which it was and brings the
//! others along, and tells the teams who left and who came.

use std::collections::BTreeMap;

use placewright_core::{DataModel, InstanceId, Value};

use crate::touch::{Solid, Touchers};

const PLAYER: &str = "Player";
const TEAM: &str = "Team";

/// What a player's three properties said when they were last looked at.
#[derive(Clone, Debug, PartialEq)]
struct Side {
    team: Option<InstanceId>,
    color: Value,
    neutral: bool,
}

/// The team of each player.
#[derive(Debug, Default)]
pub(crate) struct Teams {
    known: BTreeMap<InstanceId, Side>,
}

/// The teams of the place, in order.
pub fn teams(model: &DataModel) -> Vec<InstanceId> {
    let children = model.service("Teams").map(|teams| model.children(teams));
    let mut teams = children.and_then(Result::ok).unwrap_or_default();
    teams.retain(|team| model.is_a(*team, TEAM) == Ok(true));
    teams
}

/// The players on a team, in the order they joined.
pub fn players_on(model: &DataModel, team: InstanceId) -> Vec<InstanceId> {
    let children = model.service("Players").map(|all| model.children(all));
    let mut players = children.and_then(Result::ok).unwrap_or_default();
    players.retain(|player| team_of(model, *player) == Some(team));
    players
}

/// The team a player is on.
pub fn team_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    if model.is_a(player, PLAYER) != Ok(true) {
        return None;
    }
    model.read(player).instance_of("Team", TEAM)
}

fn color_of(model: &DataModel, team: InstanceId) -> Value {
    model.get(team, "TeamColor").unwrap_or(Value::Nil)
}

/// The team the player who joins goes to: the one with the fewest players among those
/// that take players by themselves.
pub(crate) fn auto_assign(model: &mut DataModel, player: InstanceId) {
    let open = teams(model)
        .into_iter()
        .filter(|team| model.read(*team).flag("AutoAssignable", true));
    if let Some(team) = open.min_by_key(|team| players_on(model, *team).len()) {
        put_on(model, player, Some(team));
    }
}

/// Puts the player on a team, or on none.
fn put_on(model: &mut DataModel, player: InstanceId, team: Option<InstanceId>) {
    let _ = model.set(player, "Team", Value::Instance(team));
    let _ = model.set(player, "Neutral", Value::Bool(team.is_none()));
    if let Some(team) = team {
        let color = color_of(model, team);
        let _ = model.set(player, "TeamColor", color);
    }
}

fn side(model: &DataModel, player: InstanceId) -> Side {
    Side {
        team: team_of(model, player),
        color: model.get(player, "TeamColor").unwrap_or(Value::Nil),
        neutral: model.read(player).flag("Neutral", true),
    }
}

impl Teams {
    /// Looks at every player: what a script changed of its team settles the rest, and
    /// `PlayerRemoved` and `PlayerAdded` fire on the teams. A copy of another side's
    /// tree is told all three, so there only the signals are left to do.
    pub(crate) fn refresh(&mut self, model: &mut DataModel, follows: bool) {
        let children = model.service("Players").map(|all| model.children(all));
        let mut players = children.and_then(Result::ok).unwrap_or_default();
        players.retain(|player| model.is_a(*player, PLAYER) == Ok(true));
        for player in &players {
            let last = self.known.get(player).cloned();
            let mut now = side(model, *player);
            if last.as_ref() == Some(&now) && !self.recolored(model, &now) {
                continue;
            }
            if !follows {
                let was = last.clone().unwrap_or(Side {
                    team: None,
                    color: now.color.clone(),
                    neutral: true,
                });
                let next = if now.team != was.team || self.recolored(model, &now) {
                    now.team
                } else if now.neutral {
                    None
                } else {
                    let of_color = |team: &InstanceId| color_of(model, *team) == now.color;
                    teams(model).into_iter().find(of_color)
                };
                // A colour no team has leaves the player on none, and not neutral.
                if next.is_some() || now.neutral || now.team != was.team {
                    put_on(model, *player, next);
                } else {
                    let _ = model.set(*player, "Team", Value::Instance(None));
                }
                now = side(model, *player);
            }
            let old = last.and_then(|last| last.team);
            if old != now.team {
                let told = [Value::Instance(Some(*player))];
                if let Some(old) = old {
                    model.fire_named(old, "PlayerRemoved", &told);
                }
                if let Some(new) = now.team {
                    model.fire_named(new, "PlayerAdded", &told);
                }
            }
            self.known.insert(*player, now);
        }
        let gone: Vec<InstanceId> = self.known.keys().copied().collect();
        for player in gone.into_iter().filter(|player| !players.contains(player)) {
            let team = self.known.remove(&player).and_then(|side| side.team);
            if let Some(team) = team {
                model.fire_named(team, "PlayerRemoved", &[Value::Instance(Some(player))]);
            }
        }
    }

    /// Whether the player's team has another colour now than the player.
    fn recolored(&self, model: &DataModel, side: &Side) -> bool {
        side.team
            .is_some_and(|team| color_of(model, team) != side.color)
            && self.known.values().any(|known| known == side)
    }
}

/// `Teams:RebalanceTeams`: evens out how many players the teams that take players by
/// themselves have.
pub(crate) fn rebalance(model: &mut DataModel) {
    let mut open = teams(model);
    open.retain(|team| model.read(*team).flag("AutoAssignable", true));
    loop {
        let sizes = open.iter().map(|team| (players_on(model, *team), *team));
        let mut sizes: Vec<_> = sizes.collect();
        sizes.sort_by_key(|(players, _)| players.len());
        let (Some((few, to)), Some((many, _))) = (sizes.first(), sizes.last()) else {
            return;
        };
        match many.last() {
            Some(player) if many.len() > few.len() + 1 => put_on(model, *player, Some(*to)),
            _ => return,
        }
    }
}

/// Puts the player of each character that touches a team's spawn location on that team,
/// if the spawn location allows it.
pub(crate) fn touch_spawns(model: &mut DataModel, touchers: &Touchers) {
    let Some(workspace) = model.service("Workspace") else {
        return;
    };
    let spawns: Vec<(InstanceId, Solid)> = model
        .instances_of("SpawnLocation")
        .filter(|spawn| {
            let read = model.read(*spawn);
            read.flag("AllowTeamChangeOnTouch", false)
                && read.flag("Enabled", true)
                && !read.flag("Neutral", true)
                && model.is_descendant_of(*spawn, workspace) == Ok(true)
        })
        .filter_map(|spawn| Some((spawn, Solid::of(model, spawn)?)))
        .collect();
    for (spawn, solid) in spawns {
        let color = model.get(spawn, "TeamColor").unwrap_or(Value::Nil);
        for toucher in touchers.all(model) {
            if !touchers.touches(model, toucher, spawn, &solid) {
                continue;
            }
            let Some(player) = player_of(model, toucher.character) else {
                continue;
            };
            let there = teams(model)
                .into_iter()
                .find(|team| color_of(model, *team) == color);
            if there.is_some() && team_of(model, player) != there {
                put_on(model, player, there);
            }
        }
    }
}

/// The player whose character that is.
pub fn player_of(model: &DataModel, character: InstanceId) -> Option<InstanceId> {
    let players = model.children(model.service("Players")?).ok()?;
    players.into_iter().find(|player| {
        model.is_a(*player, PLAYER) == Ok(true)
            && model.read(*player).instance("Character") == Some(character)
    })
}
