//! What a player brings from the place it came from: on a server what `GetJoinData`
//! tells, and on a client the data, the interface shown on the way and the settings.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::remote::Argument;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_roles::Arrival;

use super::{leaf, options, SERVICE};
use crate::remote::carry::Arguments;
use crate::remote::decides;
use crate::remote::session::local_player;
use crate::runtime::call::{cannot_cast, fail, Args, Method};
use crate::runtime::signal::fire;
use crate::runtime::{Runtime, Shared};

pub(super) const PLAYER_METHODS: &[(&str, Method)] = &[("GetJoinData", join_data)];

/// Where a player was teleported from, attached to its `Player`.
#[derive(Default)]
struct JoinData(RefCell<Option<(Arrival, Option<Argument>)>>);

/// An interface on its way between two places: a copy in a tree of its own.
struct Carried {
    model: DataModel,
    root: InstanceId,
}

/// What a client takes along when its player is teleported.
#[derive(Default)]
pub struct Belongings {
    gui: Option<Carried>,
    settings: Vec<(String, Argument)>,
}

impl Belongings {
    /// Whether there is an interface to show on the way.
    pub fn has_gui(&self) -> bool {
        self.gui.is_some()
    }
}

/// A client's side of the state.
#[derive(Default)]
pub(crate) struct ClientSide {
    /// What `SetTeleportGui` was given for the next teleport.
    pub(super) gui: Cell<Option<InstanceId>>,
    settings: RefCell<Vec<(String, Argument)>>,
    /// Whether the player was teleported here and `LocalPlayerArrivedFromTeleport` has
    /// not fired.
    arriving: Cell<bool>,
    data: RefCell<Option<Argument>>,
    /// The interface that was shown on the way.
    arrived_gui: Cell<Option<InstanceId>>,
}

type Answer = mlua::Result<MultiValue>;

fn one(value: LuaValue) -> Answer {
    Ok(MultiValue::from_iter([value]))
}

pub(super) fn set_join_data(
    model: &DataModel,
    player: InstanceId,
    arrival: Arrival,
    data: Option<Argument>,
) {
    if let Ok(kept) = model.attached::<JoinData>(player) {
        *kept.0.borrow_mut() = Some((arrival, data));
    }
}

/// `Player:GetJoinData`. Where from and with what is told only of a teleport that a
/// script of a server asked for; nobody joins by a link or an invitation.
fn join_data(lua: &Lua, shared: &Shared, id: InstanceId, _: &Args) -> Answer {
    let table = lua.create_table()?;
    table.raw_set("LaunchData", "")?;
    let kept = shared.model.borrow().attached::<JoinData>(id);
    let kept = kept.ok().and_then(|kept| kept.0.borrow().clone());
    if let Some((from, data)) = kept.filter(|(from, _)| from.by_server) {
        table.raw_set("SourceGameId", from.game.0 as f64)?;
        table.raw_set("SourcePlaceId", from.place.0 as f64)?;
        if from.members.len() > 1 {
            let members = from.members.iter().map(|user| user.0 as f64);
            table.raw_set("Members", lua.create_sequence_from(members)?)?;
        }
        if !from.access_code.is_empty() {
            table.raw_set("ReservedServerAccessCode", from.access_code.as_str())?;
        }
        table.raw_set("TeleportData", options::to_lua(shared, lua, data.as_ref())?)?;
    }
    one(LuaValue::Table(table))
}

pub(super) fn local_data(lua: &Lua, shared: &Shared, _: InstanceId, _: &Args) -> Answer {
    if decides(shared) && local_player(shared).is_none() {
        return fail("GetLocalPlayerTeleportData can only be called from the client");
    }
    let data = shared.teleport.client.data.borrow().clone();
    one(options::to_lua(shared, lua, data.as_ref())?)
}

pub(super) fn arriving_gui(lua: &Lua, shared: &Shared, _: InstanceId, _: &Args) -> Answer {
    one(match shared.teleport.client.arrived_gui.get() {
        Some(gui) => shared.instance(lua, gui)?,
        None => LuaValue::Nil,
    })
}

pub(super) fn set_gui(_: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let gui = args.optional_instance(1)?;
    if let Some(gui) = gui {
        if shared.model.borrow().is_a(gui, "LayerCollector") != Ok(true) {
            return cannot_cast(args.get(1), "ScreenGui");
        }
    }
    shared.teleport.client.gui.set(gui);
    Ok(MultiValue::new())
}

pub(super) fn setting(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let name = args.cast_string(1)?;
    let settings = shared.teleport.client.settings.borrow().clone();
    let value = settings.iter().find(|(known, _)| *known == name);
    one(options::to_lua(shared, lua, value.map(|(_, value)| value))?)
}

pub(super) fn set_setting(lua: &Lua, shared: &Shared, _: InstanceId, args: &Args) -> Answer {
    let name = args.cast_string(1)?;
    let value = options::data_of(shared, lua, args.get(2))?;
    let mut settings = shared.teleport.client.settings.borrow_mut();
    settings.retain(|(known, _)| *known != name);
    settings.extend(value.map(|value| (name, value)));
    Ok(MultiValue::new())
}

/// The scripts of `ReplicatedFirst` have started: they hear what the player brought.
pub(crate) fn arrived(shared: &Shared) {
    let client = &shared.teleport.client;
    if !client.arriving.replace(false) {
        return;
    }
    let Ok(service) = shared.model.borrow_mut().create_service(SERVICE) else {
        return;
    };
    let gui = client.arrived_gui.get();
    let args = vec![
        gui.map_or(Argument::Nil, |gui| leaf(Value::Instance(Some(gui)))),
        client.data.borrow().clone().unwrap_or(Argument::Nil),
    ];
    let args = Arguments::Remote { player: None, args }.into_value();
    fire(shared, service, "LocalPlayerArrivedFromTeleport", &[args]);
}

/// The interface of the way, while it is still where it was put.
fn waiting_gui(shared: &Shared) -> Option<InstanceId> {
    let gui = shared.teleport.client.arrived_gui.get()?;
    let model = shared.model.borrow();
    let core = model.service("CoreGui");
    (core.is_some() && model.parent(gui) == Ok(core)).then_some(gui)
}

impl Runtime {
    /// On a client that leaves for another server: what it takes along. `gui` is what
    /// the server gave to show on the way; without it that is what a script gave to
    /// `SetTeleportGui`.
    pub fn take_belongings(&self, gui: Option<InstanceId>) -> Belongings {
        let client = &self.shared.teleport.client;
        let gui = gui.or_else(|| client.gui.take());
        let model = self.shared.model.borrow();
        let carry = |gui: InstanceId| {
            let mut own = DataModel::new(Rc::clone(model.class_db()));
            let root = own.copy_from(&model, gui).ok()?;
            Some(Carried { model: own, root })
        };
        Belongings {
            gui: gui.and_then(carry),
            settings: client.settings.borrow().clone(),
        }
    }

    /// On a client that has come from another server, before its scripts start: what it
    /// brought, and whether its player was teleported here with `data`. An interface it
    /// brought is under `CoreGui` until [`arriving_gui_done`](Self::arriving_gui_done).
    pub fn arrive(&self, belongings: Belongings, data: Option<Argument>) {
        let client = &self.shared.teleport.client;
        client.arriving.set(true);
        *client.data.borrow_mut() = data;
        *client.settings.borrow_mut() = belongings.settings;
        let Some(carried) = belongings.gui else {
            return;
        };
        let mut model = self.shared.model.borrow_mut();
        let core = model.create_service("CoreGui");
        let gui = model.copy_from(&carried.model, carried.root);
        if let (Ok(core), Ok(gui)) = (core, gui) {
            let _ = model.set_parent(gui, Some(core));
            client.arrived_gui.set(Some(gui));
        }
    }

    /// Whether the interface that the player brought is shown over the place, which no
    /// script has taken from there.
    pub fn shows_arriving_gui(&self) -> bool {
        waiting_gui(&self.shared).is_some()
    }

    /// The place can be seen: the interface of the way is shown no more, unless a
    /// script has taken it.
    pub fn arriving_gui_done(&self) {
        if let Some(gui) = waiting_gui(&self.shared) {
            let _ = self.shared.model.borrow_mut().set_parent(gui, None);
        }
    }
}
