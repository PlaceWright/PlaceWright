//! The script API of `Players` and `Player`.
//!
//! The work itself is the server's, in `placewright_players`: the runtime holds one
//! [`Server`](placewright_players::Server), the methods here call into it, and each
//! step runs it once the simulation has moved the characters.

use mlua::{IntoLuaMulti, Lua, MultiValue, Value as LuaValue};
use placewright_core::humanoid::CLASS as HUMANOID;
use placewright_core::streaming::StreamRequests;
use placewright_core::value::vector::{length, sub};
use placewright_core::{DataModel, InstanceId, Value};

use super::{list, nothing, optional, Methods};
use crate::runtime::call::{fail, missing, Args};
use crate::runtime::Shared;

const PLAYERS: &str = "Players";
const PLAYER: &str = "Player";

pub(super) const PLAYERS_METHODS: Methods = (
    PLAYERS,
    &[
        ("GetPlayers", get_players),
        ("getPlayers", get_players),
        ("players", get_players),
        ("GetPlayerFromCharacter", from_character),
        ("playerFromCharacter", from_character),
        ("GetPlayerByUserId", by_user_id),
    ],
);

pub(super) const PLAYER_METHODS: Methods = (
    PLAYER,
    &[
        ("RequestStreamAroundAsync", stream_around),
        ("LoadCharacter", load_character),
        ("LoadCharacterAsync", load_character),
        ("DistanceFromCharacter", distance),
        ("Move", walk),
        ("HasAppearanceLoaded", has_character),
    ],
);

/// How long a point asked for with `RequestStreamAroundAsync` is streamed round when
/// the script gives no time.
const STREAM_AROUND_SECONDS: f64 = 30.0;

/// The signals the server fires on `Players`, and those that nothing here gives cause
/// for, listed so that a script can connect to them.
pub(crate) const PLAYERS_SIGNALS: &[&str] = &[
    "PlayerAdded",
    "PlayerRemoving",
    "PlayerMembershipChanged",
    "UserSubscriptionStatusChanged",
];

/// The same of a `Player`.
pub(crate) const PLAYER_SIGNALS: &[&str] = &[
    "CharacterAdded",
    "CharacterRemoving",
    "CharacterAppearanceLoaded",
    "Chatted",
    "Idled",
    "OnTeleport",
];

/// The `Player` children of `Players`, in the order they joined.
pub(super) fn players_of(model: &DataModel, service: InstanceId) -> Vec<InstanceId> {
    let mut players = model.children(service).unwrap_or_default();
    players.retain(|id| model.is_a(*id, PLAYER).unwrap_or(false));
    players
}

/// The server's step: health, death and respawning. The runtime calls it in each
/// step once the simulation has run and the jointed parts are placed.
pub(crate) fn step(shared: &Shared, dt: f64) {
    let world = shared.world.host();
    let mut server = shared.players.borrow_mut();
    server.step(&mut shared.model.borrow_mut(), dt, world.as_deref());
    drop(server);
    super::looks::warn(shared);
}

fn get_players(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let players = players_of(&shared.model.borrow(), id);
    list(lua, shared, &players)
}

fn from_character(
    lua: &Lua,
    shared: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let character = args.optional_instance(1)?;
    let owner = character.and_then(|character| {
        placewright_players::teams::player_of(&shared.model.borrow(), character)
    });
    optional(lua, shared, owner)
}

/// The player in the place with that `UserId`.
pub(crate) fn with_id(model: &DataModel, user: i64) -> Option<InstanceId> {
    let service = model.service(PLAYERS)?;
    let mut players = players_of(model, service).into_iter();
    players.find(|player| model.read(*player).whole("UserId", 0) == user)
}

fn by_user_id(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let user = args.cast_number(1)? as i64;
    let player = with_id(&shared.model.borrow(), user);
    optional(lua, shared, player)
}

fn load_character(
    _: &Lua,
    shared: &Shared,
    player: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let mut server = shared.players.borrow_mut();
    let loaded = server.load_character(&mut shared.model.borrow_mut(), player);
    match loaded {
        Ok(_) => nothing(),
        Err(error) => fail(format!("LoadCharacter failed: {error}")),
    }
}

fn stream_around(
    _: &Lua,
    shared: &Shared,
    player: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let given = args.get(1);
    if given.is_nil() {
        return missing(1);
    }
    let Ok(Value::Vector3(position)) = crate::values::from_lua(given) else {
        return fail("Unable to cast value to Vector3");
    };
    // With no time given, or none above zero, the point is kept this long.
    let seconds = match args.get(2) {
        LuaValue::Number(n) if *n > 0.0 => *n,
        LuaValue::Integer(n) if *n > 0 => *n as f64,
        _ => STREAM_AROUND_SECONDS,
    };
    if let Ok(asked) = shared.model.borrow().attached::<StreamRequests>(player) {
        asked.ask(position, seconds);
    }
    nothing()
}

fn character_of(model: &DataModel, player: InstanceId) -> Option<InstanceId> {
    let character = model.read(player).instance("Character")?;
    matches!(model.parent(character), Ok(Some(_))).then_some(character)
}

/// How far a point is from the head of the player's character; zero with no character.
fn distance(
    lua: &Lua,
    shared: &Shared,
    player: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?;
    let model = shared.model.borrow();
    let head = character_of(&model, player)
        .and_then(|character| model.find_first_child(character, "Head").ok()?)
        .and_then(|head| model.read(head).cframe("CFrame"));
    head.map_or(0.0, |head| length(sub(point, head.position)))
        .into_lua_multi(lua)
}

/// `Player:Move`: as its character's `Humanoid:Move`.
fn walk(lua: &Lua, shared: &Shared, player: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let humanoid = {
        let model = shared.model.borrow();
        character_of(&model, player)
            .and_then(|character| model.find_first_child_of_class(character, HUMANOID).ok()?)
    };
    match humanoid {
        Some(humanoid) => super::humanoid::walk(lua, shared, humanoid, args),
        None => nothing(),
    }
}

fn has_character(
    lua: &Lua,
    shared: &Shared,
    player: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    character_of(&shared.model.borrow(), player)
        .is_some()
        .into_lua_multi(lua)
}
