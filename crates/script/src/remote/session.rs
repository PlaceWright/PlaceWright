//! What a script asks of its connection rather than of the tree: `Player:Kick` and
//! `GetNetworkPing`, whether the game has loaded, the default loading screen, and
//! `DataModel:BindToClose`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use crate::remote::callback::{outcome, run_function};
use crate::remote::{decides, needs};
use crate::runtime::call::{fail, guard};
use crate::runtime::task::Task;
use crate::runtime::{OutputLevel, Runtime, Shared};

pub(crate) const PLAYER: &str = "Player";
pub(crate) const DATA_MODEL: &str = "DataModel";
pub(crate) const REPLICATED_FIRST: &str = "ReplicatedFirst";

/// The most bytes a message to a kicked player may take; with a longer one the player is
/// shown the usual words.
const MOST_MESSAGE: usize = 500;

#[derive(Default)]
pub(crate) struct SessionState {
    /// The players to disconnect, each with the words for it, if a script gave any.
    kicked: RefCell<Vec<(InstanceId, Option<String>)>>,
    /// Each player's round trip in seconds, as last told by the host.
    pings: RefCell<HashMap<InstanceId, f64>>,
    /// Whether the game has loaded, on a client.
    loaded: Cell<bool>,
    screen_removed: Cell<bool>,
    /// The sounds this client's scripts played or stopped, for the server.
    sounds: RefCell<Vec<SoundPlayed>>,
    /// The functions to run before the server stops.
    closers: RefCell<Vec<Function>>,
    /// How many of them have not finished.
    closing: Rc<Cell<usize>>,
}

/// A `Sound` a script of a client played or stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundPlayed {
    pub sound: InstanceId,
    pub playing: bool,
    /// Whether from its start, as `Play` and `Stop` have it.
    pub from_start: bool,
}

/// Whether the place has what a client's scripts play heard by everyone.
fn shares_sounds(shared: &Shared) -> bool {
    let model = shared.model.borrow();
    let Some(service) = model.service("SoundService") else {
        return false;
    };
    model.get(service, "RespectFilteringEnabled") == Ok(Value::Bool(false))
}

/// Notes what a script did to a sound, if the server is to hear of it.
pub(crate) fn sound_played(shared: &Shared, sound: InstanceId, playing: bool, from_start: bool) {
    if shared.remote.carried.get() && !decides(shared) && shares_sounds(shared) {
        let played = SoundPlayed {
            sound,
            playing,
            from_start,
        };
        shared.remote.session.sounds.borrow_mut().push(played);
    }
}

/// The local player, if the tree has one.
pub(crate) fn local_player(shared: &Shared) -> Option<InstanceId> {
    let model = shared.model.borrow();
    model
        .read(model.service("Players")?)
        .instance("LocalPlayer")
}

/// Whether the player is still in the game.
pub(crate) fn is_here(shared: &Shared, player: InstanceId) -> bool {
    let model = shared.model.borrow();
    let players = model.service("Players");
    players.is_some() && model.parent(player) == Ok(players)
}

pub(crate) fn player_left(shared: &Shared, player: InstanceId) {
    let session = &shared.remote.session;
    session.pings.borrow_mut().remove(&player);
    session.kicked.borrow_mut().retain(|(id, _)| *id != player);
}

/// Adds the methods to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, methods: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    let kick = guard(lua, "Kick", move |_, args| {
        let player = args.this_of(&s, PLAYER)?;
        let message = if args.get(1).is_nil() {
            None
        } else {
            Some(args.cast_string(1)?)
        };
        let server = decides(&s);
        if !server && local_player(&s) != Some(player) {
            return fail("Cannot kick a non-local Player from a LocalScript");
        }
        let message = message.filter(|text| !server || text.len() <= MOST_MESSAGE);
        if s.remote.carried.get() {
            let mut kicked = s.remote.session.kicked.borrow_mut();
            // The first word counts: the player is as good as gone.
            if !kicked.iter().any(|(id, _)| *id == player) {
                kicked.push((player, message));
            }
        } else {
            // Nobody holds a connection: the player only leaves the tree.
            let task = Task::Host(Box::new(move |shared: &Rc<Shared>| {
                remove_player(shared, player, ExitReason::CreatorKick);
            }));
            s.schedule(task, |scheduler, task| scheduler.defer(task));
        }
        Ok(())
    })?;
    methods.raw_set("Kick", kick)?;

    let s = shared.clone();
    let ping = guard(lua, "GetNetworkPing", move |_, args| {
        let player = args.this_of(&s, PLAYER)?;
        if !decides(&s) && local_player(&s) != Some(player) {
            return fail("GetNetworkPing can only be called on the local player from a client");
        }
        let pings = s.remote.session.pings.borrow();
        Ok(pings.get(&player).copied().unwrap_or(0.0))
    })?;
    methods.raw_set("GetNetworkPing", ping)?;

    for name in ["IsLoaded", "isLoaded"] {
        let s = shared.clone();
        let loaded = guard(lua, name, move |_, args| {
            args.this_of(&s, DATA_MODEL)?;
            // A server's tree is its own, and was whole before its scripts started.
            Ok(decides(&s) || s.remote.session.loaded.get())
        })?;
        methods.raw_set(name, loaded)?;
    }

    let s = shared.clone();
    let bind = guard(lua, "BindToClose", move |_, args| {
        args.this_of(&s, DATA_MODEL)?;
        needs(decides(&s), "BindToClose", "server")?;
        let LuaValue::Function(function) = args.get(1) else {
            return fail("Argument 1 of BindToClose must be a function");
        };
        s.remote.session.closers.borrow_mut().push(function.clone());
        Ok(())
    })?;
    methods.raw_set("BindToClose", bind)?;

    let s = shared.clone();
    let remove = guard(lua, "RemoveDefaultLoadingScreen", move |_, args| {
        args.this_of(&s, REPLICATED_FIRST)?;
        s.remote.session.screen_removed.set(true);
        Ok(())
    })?;
    methods.raw_set("RemoveDefaultLoadingScreen", remove)
}

/// Why a player left, as `Players.PlayerRemoving` says it: items of `PlayerExitReason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitReason {
    Unknown = 0,
    PlatformKick = 1,
    CreatorKick = 2,
}

/// Why a server stops, as a function bound with `BindToClose` is told: items of
/// `CloseReason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    DeveloperShutdown = 2,
    ServerEmpty = 4,
}

/// Takes a player out of the tree, telling those who listen why.
pub(crate) fn remove_player(shared: &Rc<Shared>, player: InstanceId, reason: ExitReason) {
    let reason = Value::enum_item("PlayerExitReason", reason as u32);
    {
        let server = shared.players.borrow();
        server.player_leaving(&mut shared.model.borrow_mut(), player, reason);
    }
    // The listeners save what is under the player before it is gone.
    crate::runtime::signal::flush_round(shared);
    {
        let mut server = shared.players.borrow_mut();
        server.remove_player(&mut shared.model.borrow_mut(), player);
    }
    crate::remote::player_left(shared, player);
}

/// The game has loaded on this client: `Loaded` fires, once.
pub(crate) fn loaded(shared: &Shared) {
    if !shared.remote.session.loaded.replace(true) {
        let root = shared.model.borrow().root();
        crate::runtime::signal::fire(shared, root, "Loaded", &[]);
    }
}

impl Runtime {
    /// The server is to stop: runs what scripts bound with `BindToClose`, each in a thread
    /// of its own. The host steps on until [`closing`](Self::closing) says no more.
    pub fn close(&self, reason: CloseReason) {
        const NAME: &str = "BindToClose";
        let shared = &self.shared;
        let session = &shared.remote.session;
        let closers = std::mem::take(&mut *session.closers.borrow_mut());
        session.closing.set(session.closing.get() + closers.len());
        for function in closers {
            let left = Rc::clone(&session.closing);
            let weak = Rc::downgrade(shared);
            let finish = move |_: &Lua, values: MultiValue| {
                left.set(left.get().saturating_sub(1));
                if let (Some(shared), Err(why)) = (weak.upgrade(), outcome(NAME, values)) {
                    shared.emit(OutputLevel::Error, &why);
                }
                Ok(())
            };
            let reason = Value::enum_item("CloseReason", reason as u32);
            let stopped = run_function(shared, NAME, function, finish, |lua| {
                Ok(vec![shared.to_lua(lua, &reason)?])
            });
            if stopped.is_some() {
                let left = &session.closing;
                left.set(left.get().saturating_sub(1));
            }
        }
        self.resumption_point();
    }

    /// Whether a function that [`close`](Self::close) started has not finished.
    pub fn closing(&self) -> bool {
        self.shared.remote.session.closing.get() > 0
    }

    /// The players a script kicked since the last time, each with the words it gave for
    /// the player, if any. The host disconnects them.
    pub fn take_kicked(&self) -> Vec<(InstanceId, Option<String>)> {
        std::mem::take(&mut *self.shared.remote.session.kicked.borrow_mut())
    }

    /// What this client's scripts did to sounds since the last time, that the server is to
    /// do too: nothing unless `SoundService.RespectFilteringEnabled` is off.
    pub fn take_sounds_played(&self) -> Vec<SoundPlayed> {
        std::mem::take(&mut *self.shared.remote.session.sounds.borrow_mut())
    }

    /// Does to a sound what a client says its script did, if the place lets clients: every
    /// other client then hears it.
    pub fn play_for_client(&self, played: SoundPlayed) {
        let is_sound = self.shared.model.borrow().is_a(played.sound, "Sound") == Ok(true);
        if is_sound && shares_sounds(&self.shared) {
            let SoundPlayed {
                sound,
                playing,
                from_start,
            } = played;
            crate::playback::sound::set_playing(&self.shared, sound, playing, from_start);
        }
    }

    /// Says how long a message takes to a player's client and back, in seconds, for
    /// `Player:GetNetworkPing`.
    pub fn set_ping(&self, player: InstanceId, seconds: f64) {
        let mut pings = self.shared.remote.session.pings.borrow_mut();
        pings.insert(player, seconds);
    }

    /// Whether a script called `ReplicatedFirst:RemoveDefaultLoadingScreen`.
    pub fn loading_screen_removed(&self) -> bool {
        self.shared.remote.session.screen_removed.get()
    }
}
