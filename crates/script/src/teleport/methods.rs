//! The methods of `TeleportService`.

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::remote::Argument;
use placewright_core::InstanceId;
use placewright_roles::{Destination, PlaceId, UserId, MOST_TELEPORTED};

use super::options::{self, data_of, Chosen};
use super::{
    arriving, ask, failed, finish, leave, Leaving, Returns, TeleportAsk, Waiting, Wish, NOT_FOUND,
    NO_COORDINATOR, OPTIONS, PLAYER, SERVICE,
};
use crate::remote::decides;
use crate::remote::session::{is_here, local_player};
use crate::runtime::call::{cannot_cast, fail, guard, instance_of, missing, Args, Method};
use crate::runtime::Shared;

pub(super) const METHODS: &[(&str, Method)] = &[
    ("Teleport", teleport),
    ("TeleportToPlaceInstance", to_server),
    ("TeleportToSpawnByName", to_spawn),
    ("TeleportToPrivateServer", to_private_server),
    ("GetLocalPlayerTeleportData", arriving::local_data),
    ("GetArrivingTeleportGui", arriving::arriving_gui),
    ("SetTeleportGui", arriving::set_gui),
    ("GetTeleportSetting", arriving::setting),
    ("SetTeleportSetting", arriving::set_setting),
];

/// Those that yield.
pub(super) const YIELDING: [&str; 6] = [
    "TeleportAsync",
    "TeleportPartyAsync",
    "ReserveServer",
    "ReserveServerAsync",
    "GetPlayerPlaceInstanceAsync",
    "PromptExperienceDetailsAsync",
];

type Answer = mlua::Result<MultiValue>;

/// The place id argument.
fn place(args: &Args, index: usize) -> mlua::Result<PlaceId> {
    let id = args.cast_number(index)?;
    if id.is_nan() || id < 0.0 {
        return fail("Invalid placeId: it is below 0");
    }
    Ok(PlaceId(id as u64))
}

/// An optional text argument.
fn text(args: &Args, index: usize) -> mlua::Result<String> {
    if args.get(index).is_nil() {
        return Ok(String::new());
    }
    args.cast_string(index)
}

/// Fails unless the method is called on a server.
fn on_server(shared: &Shared, name: &str) -> mlua::Result<()> {
    if decides(shared) {
        return Ok(());
    }
    fail(format!("{name} can only be called from the server"))
}

/// The player argument, which on a client is its own when there is none.
fn player(shared: &Shared, args: &Args, index: usize) -> mlua::Result<InstanceId> {
    let own = local_player(shared);
    let Some(player) = args.optional_instance(index)? else {
        return own.map_or_else(|| missing(index), Ok);
    };
    if shared.model.borrow().is_a(player, PLAYER) != Ok(true) {
        return cannot_cast(args.get(index), PLAYER);
    }
    if !decides(shared) && own != Some(player) {
        return fail("a client can only teleport its own player");
    }
    Ok(player)
}

/// The list of players argument.
fn players(shared: &Shared, args: &Args, index: usize) -> mlua::Result<Vec<InstanceId>> {
    let LuaValue::Table(list) = args.get(index) else {
        if args.get(index).is_nil() {
            return missing(index);
        }
        return cannot_cast(args.get(index), "Objects");
    };
    let mut players = Vec::new();
    for value in list.sequence_values::<LuaValue>() {
        let value = value?;
        let player = instance_of(&value);
        let is_player = |id: &InstanceId| {
            shared.model.borrow().is_a(*id, PLAYER) == Ok(true) && is_here(shared, *id)
        };
        match player.filter(is_player) {
            Some(player) if !players.contains(&player) => players.push(player),
            Some(_) => {}
            None => return fail("List of players instances is incorrect"),
        }
    }
    if players.is_empty() {
        return fail("Players empty: there is nobody to teleport");
    }
    if players.len() > MOST_TELEPORTED {
        return fail(format!(
            "no more than {MOST_TELEPORTED} players can be teleported at once"
        ));
    }
    Ok(players)
}

/// Teleports one player, from whichever side the script is on.
fn one(
    shared: &Shared,
    player: InstanceId,
    place: PlaceId,
    job: String,
    spawn: String,
    data: Option<Argument>,
    gui: Option<InstanceId>,
) -> Answer {
    if decides(shared) {
        let to = match job.is_empty() {
            true => Destination::Public,
            false => Destination::Server(job),
        };
        let leaving = Leaving {
            place,
            to,
            players: vec![player],
            spawn,
            data,
            gui,
            by_server: local_player(shared).is_none(),
            force_public: false,
        };
        leave(shared, leaving, None);
    } else {
        if gui.is_some() {
            shared.teleport.client.gui.set(gui);
        }
        let wish = Wish {
            place,
            job,
            spawn,
            data,
        };
        shared.teleport.wishes.borrow_mut().push(wish);
    }
    Ok(MultiValue::new())
}

fn teleport(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let (place, player) = (place(args, 1)?, player(shared, args, 2)?);
    let data = data_of(shared, lua, args.get(3))?;
    let gui = args.optional_instance(4)?;
    one(
        shared,
        player,
        place,
        String::new(),
        String::new(),
        data,
        gui,
    )
}

fn to_server(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let (place, job) = (place(args, 1)?, args.cast_string(2)?);
    let (player, spawn) = (player(shared, args, 3)?, text(args, 4)?);
    let data = data_of(shared, lua, args.get(5))?;
    one(
        shared,
        player,
        place,
        job,
        spawn,
        data,
        args.optional_instance(6)?,
    )
}

fn to_spawn(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let (place, spawn) = (place(args, 1)?, args.cast_string(2)?);
    let player = player(shared, args, 3)?;
    let data = data_of(shared, lua, args.get(4))?;
    let gui = args.optional_instance(5)?;
    one(shared, player, place, String::new(), spawn, data, gui)
}

fn to_private_server(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    on_server(shared, "TeleportToPrivateServer")?;
    let leaving = Leaving {
        place: place(args, 1)?,
        to: Destination::Code(args.cast_string(2)?),
        players: players(shared, args, 3)?,
        spawn: text(args, 4)?,
        data: data_of(shared, lua, args.get(5))?,
        gui: args.optional_instance(6)?,
        by_server: true,
        force_public: false,
    };
    leave(shared, leaving, None);
    Ok(MultiValue::new())
}

fn teleport_async(shared: &Shared, args: &Args, thread: Thread) -> mlua::Result<()> {
    on_server(shared, "TeleportAsync")?;
    let (place, players) = (place(args, 1)?, players(shared, args, 2)?);
    let options = args.optional_instance(3)?;
    let chosen = match options {
        Some(id) => {
            let model = shared.model.borrow();
            if model.is_a(id, OPTIONS) != Ok(true) {
                return fail("TeleportOptions not of correct type");
            }
            options::read(&model, id)?
        }
        None => Chosen {
            to: Some(Destination::Public),
            ..Chosen::default()
        },
    };
    let leaving = Leaving {
        place,
        to: chosen.to.clone().unwrap_or_default(),
        players,
        spawn: String::new(),
        data: chosen.data,
        gui: None,
        by_server: true,
        force_public: chosen.force_public,
    };
    if chosen.to.is_none() {
        let message = "this game has no private servers of players, so no VipServerId names one";
        for &player in &leaving.players {
            failed(shared, player, &leaving, NOT_FOUND, message);
        }
        finish(shared, thread, Ok(Vec::new()));
        return Ok(());
    }
    // Without options no result is returned.
    let returns = match options {
        Some(_) => Returns::Result,
        None => Returns::Nothing,
    };
    leave(shared, leaving, Some((thread, returns)));
    Ok(())
}

fn party(lua: &Lua, shared: &Shared, args: &Args, thread: Thread) -> mlua::Result<()> {
    on_server(shared, "TeleportPartyAsync")?;
    let leaving = Leaving {
        place: place(args, 1)?,
        to: Destination::Public,
        players: players(shared, args, 2)?,
        spawn: String::new(),
        data: data_of(shared, lua, args.get(3))?,
        gui: args.optional_instance(4)?,
        by_server: true,
        force_public: false,
    };
    leave(shared, leaving, Some((thread, Returns::JobId)));
    Ok(())
}

/// Asks the coordinator something the thread waits for.
fn asks(shared: &Shared, question: TeleportAsk, waiting: Waiting) -> mlua::Result<()> {
    if !shared.teleport.carried.get() {
        return fail(NO_COORDINATOR);
    }
    ask(shared, question, waiting);
    Ok(())
}

pub(super) fn register_yielding(
    lua: &Lua,
    shared: &Rc<Shared>,
    yielding: &Table,
) -> mlua::Result<()> {
    let add = |name: &'static str, start: fn(&Lua, &Shared, &Args, Thread) -> mlua::Result<()>| {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            args.this_of(&s, SERVICE)?;
            start(lua, &s, &args, lua.current_thread())
        })?;
        yielding.raw_set(name, function)
    };
    let reserve = |_: &Lua, shared: &Shared, args: &Args, thread: Thread| {
        on_server(shared, "ReserveServer")?;
        let place = place(args, 1)?;
        asks(
            shared,
            TeleportAsk::Reserve { place },
            Waiting::Reserve(thread),
        )
    };
    add("TeleportAsync", |_, shared, args, thread| {
        teleport_async(shared, args, thread)
    })?;
    add("TeleportPartyAsync", party)?;
    add("ReserveServer", reserve)?;
    add("ReserveServerAsync", reserve)?;
    add("GetPlayerPlaceInstanceAsync", |_, shared, args, thread| {
        on_server(shared, "GetPlayerPlaceInstanceAsync")?;
        let user = UserId(args.cast_number(1)? as i64);
        asks(shared, TeleportAsk::Find { user }, Waiting::Find(thread))
    })?;
    add("PromptExperienceDetailsAsync", |_, _, _, _| {
        fail("this game has no platform to show another experience of")
    })
}
