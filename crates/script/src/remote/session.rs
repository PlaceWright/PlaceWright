//! What a script asks of its connection rather than of the tree: `Player:Kick` and
//! `GetNetworkPing`, and the default loading screen.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Lua, Table};
use placewright_core::{DataModel, InstanceId, Value};
use placewright_players::Ping;

use crate::playback::sound::PlayedAs;
use crate::remote::decides;
use crate::runtime::call::{fail, guard};
use crate::runtime::task::Task;
use crate::runtime::{Runtime, Shared};

pub(crate) const PLAYER: &str = "Player";
pub(crate) const REPLICATED_FIRST: &str = "ReplicatedFirst";

/// The most bytes a message to a kicked player may take; with a longer one the player is
/// shown the usual words.
const MOST_MESSAGE: usize = 500;

#[derive(Default)]
pub(crate) struct SessionState {
    /// The players to disconnect, each with the words for it, if a script gave any.
    kicked: RefCell<Vec<(InstanceId, Option<String>)>>,
    screen_removed: Cell<bool>,
    /// The sounds this client's scripts played or stopped, for the server.
    sounds: RefCell<Vec<SoundPlayed>>,
}

/// A `Sound` a script of a client played or stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundPlayed {
    pub sound: InstanceId,
    pub playing: bool,
    /// Whether from its start, as `Play` and `Stop` have it.
    pub from_start: bool,
}

impl SoundPlayed {
    fn done(self) -> PlayedAs {
        match (self.playing, self.from_start) {
            (true, true) => PlayedAs::Play,
            (true, false) => PlayedAs::Resume,
            (false, false) => PlayedAs::Pause,
            (false, true) => PlayedAs::Stop,
        }
    }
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
pub(crate) fn sound_played(shared: &Shared, sound: InstanceId, done: PlayedAs) {
    if shared.remote.carried.get() && !decides(shared) && shares_sounds(shared) {
        let played = SoundPlayed {
            sound,
            playing: matches!(done, PlayedAs::Play | PlayedAs::Resume),
            from_start: matches!(done, PlayedAs::Play | PlayedAs::Stop),
        };
        shared.remote.session.sounds.borrow_mut().push(played);
    }
}

/// The local player, if the tree has one.
pub(crate) fn local_player(shared: &Shared) -> Option<InstanceId> {
    local_player_in(&shared.model.borrow())
}

/// As [`local_player`], in a tree that is borrowed already.
pub(crate) fn local_player_in(model: &DataModel) -> Option<InstanceId> {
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

impl Runtime {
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
    /// other client then hears it. `player` is whose client it was, which has done it
    /// already.
    pub fn play_for_client(&self, player: InstanceId, played: SoundPlayed) {
        if shares_sounds(&self.shared) {
            let user = self.shared.model.borrow().read(player).whole("UserId", 0);
            let done = played.done();
            crate::playback::sound::play_for_client(&self.shared, played.sound, done, user);
        }
    }

    /// Says how long a message takes to a player's client and back, in seconds, for
    /// `Player:GetNetworkPing`.
    pub fn set_ping(&self, player: InstanceId, seconds: f64) {
        if let Ok(ping) = self.shared.model.borrow().attached::<Ping>(player) {
            ping.0.set(seconds);
        }
    }

    /// Says what the time on the server is now, in seconds since the start of 1970, for a
    /// client's `Workspace:GetServerTimeNow`.
    pub fn hear_server_time(&self, time: f64) {
        self.shared.hear_server_time(time);
    }

    /// The time on the server, in seconds since the start of 1970, as scripts are told it.
    pub fn server_time(&self) -> f64 {
        self.shared.server_time()
    }

    /// Whether a script called `ReplicatedFirst:RemoveDefaultLoadingScreen`.
    pub fn loading_screen_removed(&self) -> bool {
        self.shared.remote.session.screen_removed.get()
    }
}
