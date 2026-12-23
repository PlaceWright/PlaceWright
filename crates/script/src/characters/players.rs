//! The script API of `Players` and `Player`, and `Humanoid:TakeDamage`.
//!
//! The work itself is the server's, in `placewright_players`: the runtime holds one
//! [`Server`](placewright_players::Server), the methods here call into it, and each
//! step runs it once the simulation has moved the characters.

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::humanoid::{HumanoidState, CLASS as HUMANOID, ROOT_PART_NAME};
use placewright_core::streaming::StreamRequests;
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;

const PLAYERS: &str = "Players";
const PLAYER: &str = "Player";

/// The methods only these classes have.
pub(crate) const METHODS: [(&str, &str); 6] = [
    ("RequestStreamAroundAsync", PLAYER),
    ("GetPlayers", PLAYERS),
    ("GetPlayerFromCharacter", PLAYERS),
    ("LoadCharacter", PLAYER),
    ("LoadCharacterAsync", PLAYER),
    ("TakeDamage", HUMANOID),
];

/// How long a point asked for with `RequestStreamAroundAsync` is streamed round when
/// the script gives no time.
const STREAM_AROUND_SECONDS: f64 = 30.0;

/// The signals the server fires on `Players`.
pub(crate) const PLAYERS_SIGNALS: &[&str] = &["PlayerAdded", "PlayerRemoving"];

/// The signals the server fires on a `Player`.
pub(crate) const PLAYER_SIGNALS: &[&str] = &[
    "CharacterAdded",
    "CharacterRemoving",
    "CharacterAppearanceLoaded",
];

/// The instance a method was called on, which must be of `class`.
fn this(shared: &Shared, args: &Args, class: &str, method: &str) -> mlua::Result<InstanceId> {
    let id = args.this()?;
    if shared.model.borrow().is_a(id, class).unwrap_or(false) {
        Ok(id)
    } else {
        fail(format!(
            "Expected ':' not '.' calling member function {method}"
        ))
    }
}

/// The `Player` children of `Players`, in the order they joined.
fn players_of(shared: &Shared, service: InstanceId) -> Vec<InstanceId> {
    let model = shared.model.borrow();
    let children = model.children(service).unwrap_or_default();
    children
        .into_iter()
        .filter(|id| model.is_a(*id, PLAYER).unwrap_or(false))
        .collect()
}

/// Whether a `ForceField` protects the `Humanoid`: one beside it, or one in its root
/// part.
fn is_protected(shared: &Shared, humanoid: InstanceId) -> bool {
    let model = shared.model.borrow();
    let Ok(Some(character)) = model.parent(humanoid) else {
        return false;
    };
    let has_field = |id: InstanceId| {
        matches!(
            model.find_first_child_of_class(id, "ForceField"),
            Ok(Some(_))
        )
    };
    has_field(character)
        || matches!(model.find_first_child(character, ROOT_PART_NAME), Ok(Some(root)) if has_field(root))
}

/// The server's step: health, death and respawning. The runtime calls it in each
/// step once the simulation has run and the jointed parts are placed.
pub(crate) fn step(shared: &Shared, dt: f64) {
    let mut server = shared.players.borrow_mut();
    server.step(&mut shared.model.borrow_mut(), dt);
}

/// Adds the methods to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;

    let s = shared.clone();
    methods.raw_set(
        "GetPlayers",
        guard(lua, "GetPlayers", move |lua, args| {
            let service = this(&s, &args, PLAYERS, "GetPlayers")?;
            let players = players_of(&s, service);
            let table = lua.create_table_with_capacity(players.len(), 0)?;
            for player in players {
                table.raw_push(s.instance(lua, player)?)?;
            }
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "GetPlayerFromCharacter",
        guard(lua, "GetPlayerFromCharacter", move |lua, args| {
            let service = this(&s, &args, PLAYERS, "GetPlayerFromCharacter")?;
            let Some(character) = args.optional_instance(1)? else {
                return Ok(LuaValue::Nil);
            };
            let owner = players_of(&s, service).into_iter().find(|player| {
                s.model.borrow().get(*player, "Character") == Ok(Value::Instance(Some(character)))
            });
            match owner {
                Some(player) => s.instance(lua, player),
                None => Ok(LuaValue::Nil),
            }
        })?,
    )?;

    for name in ["LoadCharacter", "LoadCharacterAsync"] {
        let s = shared.clone();
        methods.raw_set(
            name,
            guard(lua, name, move |_, args| {
                let player = this(&s, &args, PLAYER, name)?;
                let loaded = {
                    let mut server = s.players.borrow_mut();
                    server.load_character(&mut s.model.borrow_mut(), player)
                };
                flush_if_immediate(&s);
                match loaded {
                    Ok(_) => Ok(()),
                    Err(error) => fail(format!("{name} failed: {error}")),
                }
            })?,
        )?;
    }

    let s = shared.clone();
    methods.raw_set(
        "RequestStreamAroundAsync",
        guard(lua, "RequestStreamAroundAsync", move |_, args| {
            let player = this(&s, &args, PLAYER, "RequestStreamAroundAsync")?;
            let given = args.get(1);
            if given.is_nil() {
                return fail("Argument 1 missing or nil");
            }
            let Ok(Value::Vector3(position)) = crate::values::from_lua(given) else {
                return fail("Unable to cast value to Vector3");
            };
            // With no time given, or none above zero, the point is kept this long.
            let seconds = match args.get(2) {
                mlua::Value::Number(n) if *n > 0.0 => *n,
                mlua::Value::Integer(n) if *n > 0 => *n as f64,
                _ => STREAM_AROUND_SECONDS,
            };
            if let Ok(asked) = s.model.borrow().attached::<StreamRequests>(player) {
                asked.ask(position, seconds);
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    methods.raw_set(
        "TakeDamage",
        guard(lua, "TakeDamage", move |_, args| {
            let humanoid = this(&s, &args, HUMANOID, "TakeDamage")?;
            let amount = args.number(1)?;
            if is_protected(&s, humanoid) {
                return Ok(());
            }
            let health = {
                let model = s.model.borrow();
                let read = |name: &str| match model.get(humanoid, name) {
                    Ok(Value::Number(n)) => n,
                    _ => 0.0,
                };
                // The dead take no damage and are not healed.
                let state = placewright_core::humanoid::state(&model, humanoid);
                if state == HumanoidState::Dead {
                    return Ok(());
                }
                (read("Health") - amount).clamp(0.0, read("MaxHealth").max(0.0))
            };
            let set = s
                .model
                .borrow_mut()
                .set(humanoid, "Health", Value::Number(health));
            set.map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
            flush_if_immediate(&s);
            Ok(())
        })?,
    )
}
