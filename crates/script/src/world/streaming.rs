//! What scripts ask of a place that streams, and what the host tells them of it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, MultiValue, Thread, Value as LuaValue};
use placewright_core::streaming::{PersistentPlayers, ReplicationFoci, StreamRequests};
use placewright_core::{DataModel, InstanceId, Value};

use crate::remote::decides;
use crate::runtime::call::{cannot_cast, fail, instance_of, missing, number_of, or_fail, Args};
use crate::runtime::services::{nothing, settle, Does, ServiceMethod};
use crate::runtime::{Runtime, Shared};
use crate::values::script_type_name;

const PERSISTENT_LOADED: &str = "PersistentLoaded";
pub(crate) const SIGNALS: (&str, &[&str]) = ("Workspace", &[PERSISTENT_LOADED]);

pub(crate) const METHODS: &[ServiceMethod] = &[
    (
        "Player",
        "RequestStreamAroundAsync",
        Does::Waits(stream_around),
    ),
    ("Player", "AddReplicationFocus", Does::Answers(add_focus)),
    (
        "Player",
        "RemoveReplicationFocus",
        Does::Answers(remove_focus),
    ),
];

/// A script that waits for the place round a point.
struct Waiting {
    thread: Thread,
    player: InstanceId,
    done: Rc<Cell<bool>>,
    until: Option<f64>,
}

#[derive(Default)]
pub(crate) struct StreamState {
    /// Whether the host says what a client has. Otherwise each has the whole place.
    carried: Cell<bool>,
    waiting: RefCell<Vec<Waiting>>,
    /// Whether the client's scripts have started, and who had the persistent models before
    /// they had.
    started: Cell<bool>,
    early: Cell<Option<InstanceId>>,
}

/// `Player:RequestStreamAroundAsync`: ends once the player's client has what is round the
/// point, or when the time is up.
fn stream_around(
    _: &Lua,
    shared: &Rc<Shared>,
    player: InstanceId,
    args: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let position = args.cast_vector3(1)?;
    let seconds = match args.get(2) {
        LuaValue::Nil => None,
        given => match number_of(given) {
            Some(seconds) => Some(seconds),
            None => return cannot_cast(given, "double"),
        },
    };
    let now = shared.scheduler.borrow().time();
    let done = if shared.streaming.carried.get() {
        let model = shared.model.borrow();
        or_fail(model.attached::<StreamRequests>(player))?.ask(position)
    } else {
        Rc::new(Cell::new(true))
    };
    shared.streaming.waiting.borrow_mut().push(Waiting {
        thread,
        player,
        done,
        until: seconds.filter(|s| *s > 0.0).map(|seconds| now + seconds),
    });
    Ok(())
}

/// Resumes those whose place has come, whose time is up or whose player is gone.
pub(crate) fn poll(shared: &Shared, lua: &Lua) {
    let waiting = &shared.streaming.waiting;
    if waiting.borrow().is_empty() {
        return;
    }
    let now = shared.scheduler.borrow().time();
    let over: Vec<Waiting> = {
        let model = shared.model.borrow();
        let is_over = |one: &mut Waiting| {
            one.done.get()
                || one.until.is_some_and(|until| now >= until)
                || model.is_destroyed(one.player) != Ok(false)
        };
        waiting.borrow_mut().extract_if(.., is_over).collect()
    };
    for one in over {
        settle(shared, lua, one.thread, Ok(Vec::new()));
    }
}

/// The part a focus is given or taken as.
fn focus(shared: &Shared, args: &Args, method: &str) -> mlua::Result<InstanceId> {
    if !decides(shared) {
        return fail(format!("{method} should not be called on clients"));
    }
    let given = args.get(1);
    match instance_of(given) {
        Some(part) if shared.model.borrow().is_a(part, "BasePart") == Ok(true) => Ok(part),
        Some(_) => fail("Invalid replication focus"),
        None if given.is_nil() => missing(1),
        None => {
            let kind = script_type_name(given);
            let kind = if kind == "string" { "value" } else { &kind };
            fail(format!("Unable to cast {kind} to Object"))
        }
    }
}

fn add_focus(_: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let part = focus(s, args, "AddReplicationFocus")?;
    or_fail(s.model.borrow().attached::<ReplicationFoci>(id))?.add(part);
    nothing()
}

fn remove_focus(_: &Lua, s: &Rc<Shared>, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let part = focus(s, args, "RemoveReplicationFocus")?;
    or_fail(s.model.borrow().attached::<ReplicationFoci>(id))?.remove(part);
    nothing()
}

/// `Model:AddPersistentPlayer` and `Model:RemovePersistentPlayer`.
pub(crate) fn keep_for_player(
    shared: &Shared,
    model: &DataModel,
    id: InstanceId,
    args: &Args,
    keep: bool,
) -> mlua::Result<()> {
    if !decides(shared) {
        return fail("PersistentPerPlayer API can only be called from the Server.");
    }
    let player = instance_of(args.get(1));
    let Some(player) = player.filter(|player| model.is_a(*player, "Player") == Ok(true)) else {
        return fail("PersistentPerPlayer player not specified.");
    };
    let kept = or_fail(model.attached::<PersistentPlayers>(id))?;
    if keep {
        kept.add(player);
    } else {
        kept.remove(player);
    }
    Ok(())
}

/// `Model:GetPersistentPlayers`.
pub(crate) fn kept_players(model: &DataModel, id: InstanceId) -> Vec<InstanceId> {
    let kept = model.attached::<PersistentPlayers>(id);
    let mut players = kept.map(|kept| kept.all()).unwrap_or_default();
    players.retain(|player| model.is_destroyed(*player) == Ok(false));
    players
}

fn fire_loaded(shared: &Rc<Shared>, player: InstanceId) {
    let workspace = shared.model.borrow().service("Workspace");
    if let Some(workspace) = workspace {
        let player = [Value::Instance(Some(player))];
        crate::runtime::signal::fire(shared, workspace, PERSISTENT_LOADED, &player);
    }
}

/// Fires `Workspace.PersistentLoaded` for a player who has joined a game whose host says
/// nothing of streaming: its client has the whole place.
pub(crate) fn has_all(shared: &Rc<Shared>, player: InstanceId) {
    if !shared.streaming.carried.get() {
        fire_loaded(shared, player);
    }
}

/// The client's scripts have started: they hear that the persistent models came before.
pub(crate) fn started(shared: &Rc<Shared>) {
    shared.streaming.started.set(true);
    if let Some(player) = shared.streaming.early.take() {
        fire_loaded(shared, player);
    }
}

impl Runtime {
    /// Says that the host streams the place to clients, or is one it is streamed to: it
    /// takes what scripts ask of a `Player`'s
    /// [`StreamRequests`](placewright_core::streaming::StreamRequests) and calls
    /// [`persistent_loaded`](Self::persistent_loaded). The host says so at startup.
    pub fn carry_streaming(&self) {
        self.shared.streaming.carried.set(true);
    }

    /// A player's client has the persistent models: `Workspace.PersistentLoaded` fires, on
    /// a client once its scripts have started.
    pub fn persistent_loaded(&self, player: InstanceId) {
        if decides(&self.shared) || self.shared.streaming.started.get() {
            fire_loaded(&self.shared, player);
        } else {
            self.shared.streaming.early.set(Some(player));
        }
    }

    /// Whether no script has anything to do with any of the instances: none holds one,
    /// listens to one or is one that runs. A client that streamed them out may then let go
    /// of them.
    pub fn is_unused(&self, all: &[InstanceId]) -> bool {
        let model = self.shared.model.borrow();
        all.iter().all(|&id| {
            !self.shared.is_held(id)
                && !self.shared.running.is_running(id)
                && model.connection_count(id) <= self.shared.scripts.own_connections(id)
        })
    }
}
