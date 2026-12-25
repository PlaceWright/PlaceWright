//! `TeleportService`, `TeleportOptions` and what `Player` tells of a teleport.
//!
//! The runtime moves nobody itself. On a server, what scripts ask waits for the host
//! ([`Runtime::take_teleport_asks`]), which puts it to the coordinator and hands the
//! answer back ([`Runtime::teleport_answered`]); what each player's client is to be told
//! waits too ([`Runtime::take_teleport_news`]). On a client, a script's own teleport is a
//! wish the host sends to the server ([`Runtime::take_teleport_wishes`]), and the news
//! that comes back is heard with [`Runtime::teleport_heard`]. A runtime whose host does
//! not carry teleports ([`Runtime::carry_teleports`]) fails each one at once.
//!
//! The design is in `.claude/docs/design/teleports.md`.

mod arriving;
mod methods;
mod options;
mod party;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, Table, Thread, Value as LuaValue};
use placewright_core::remote::{Argument, RemoteLeaf};
use placewright_core::{InstanceId, Value};
use placewright_players::ArriveAt;
use placewright_roles::{
    Arrival, Destination, GameId, JoinAnswer, PlaceId, Refused, ServerReply, Teleported, UserId,
};

pub(crate) use self::arriving::arrived;
pub use self::arriving::Belongings;
use crate::remote::session::is_here;
use crate::runtime::signal::fire;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::{Runtime, Shared};

const SERVICE: &str = "TeleportService";
const OPTIONS: &str = "TeleportOptions";
const RESULT: &str = "TeleportAsyncResult";
const PLAYER: &str = "Player";

/// The methods here, each with its class.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let of = |class: &'static str,
              list: &'static [(&'static str, crate::runtime::call::Method)]| {
        list.iter().map(move |(name, _)| (*name, class))
    };
    of(SERVICE, methods::METHODS)
        .chain(methods::YIELDING.map(|name| (name, SERVICE)))
        .chain(of(OPTIONS, options::METHODS))
        .chain(of(PLAYER, arriving::PLAYER_METHODS))
        .chain(of(party::SERVICE, party::METHODS))
        .chain([("GetPartyAsync", party::SERVICE)])
}

/// The signals fired here.
pub(crate) const SIGNALS: [(&str, &[&str]); 2] = [
    (
        SERVICE,
        &["TeleportInitFailed", "LocalPlayerArrivedFromTeleport"],
    ),
    (PLAYER, &["OnTeleport"]),
];

/// Adds the methods to the tables the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    use crate::runtime::call::add_methods;
    add_methods(lua, shared, raw, SERVICE, methods::METHODS)?;
    add_methods(lua, shared, raw, OPTIONS, options::METHODS)?;
    add_methods(lua, shared, raw, PLAYER, arriving::PLAYER_METHODS)?;
    add_methods(lua, shared, raw, party::SERVICE, party::METHODS)?;
    let yielding: Table = raw.raw_get("yielding")?;
    methods::register_yielding(lua, shared, &yielding)?;
    party::register_yielding(lua, shared, &yielding)
}

/// Which server a runtime's scripts run on, as `game` tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here {
    /// `game.JobId`.
    pub job: String,
    /// `game.GameId`.
    pub game: GameId,
    /// `game.PlaceId`.
    pub place: PlaceId,
    /// `game.PrivateServerId`, empty for a server open to all.
    pub private_server: String,
}

/// Players a script has leave for another server.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaving {
    pub place: PlaceId,
    pub to: Destination,
    pub players: Vec<InstanceId>,
    /// The name of the `SpawnLocation` to arrive at, or empty.
    pub spawn: String,
    pub data: Option<Argument>,
    /// What to show on the way, given by a script of the server.
    pub gui: Option<InstanceId>,
    /// Whether a script of the server asked, and not one of the player's client.
    pub by_server: bool,
    force_public: bool,
}

/// What a server's scripts ask of the coordinator.
#[derive(Clone, Debug, PartialEq)]
pub enum TeleportAsk {
    Leave(Leaving),
    Reserve { place: PlaceId },
    Find { user: UserId },
}

/// What becomes of a player's teleport, for its client.
#[derive(Clone, Debug, PartialEq)]
pub enum TeleportNews {
    /// It has come so far: the number of a `TeleportState` item.
    State {
        state: u32,
        place: PlaceId,
        spawn: String,
    },
    /// The client leaves for the server of the answer.
    Go {
        user: UserId,
        answer: JoinAnswer,
        place: PlaceId,
        data: Option<Argument>,
        gui: Option<InstanceId>,
    },
    /// The player stays: the number of a `TeleportResult` item, and why.
    Failed {
        result: u32,
        message: String,
        place: PlaceId,
        /// The `JobId` to try again with, or empty.
        job: String,
        data: Option<Argument>,
    },
}

/// A teleport a client's script asks for, of its own player.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub place: PlaceId,
    /// The `JobId` of the server to go to, or empty.
    pub job: String,
    pub spawn: String,
    pub data: Option<Argument>,
}

/// The items of `TeleportState` used here.
const REQUESTED: u32 = 0;
const STARTED: u32 = 1;
const WAITING: u32 = 2;
const FAILED: u32 = 3;
const IN_PROGRESS: u32 = 4;

/// The items of `TeleportResult` used here.
const FAILURE: u32 = 1;
const NOT_FOUND: u32 = 2;
const IS_TELEPORTING: u32 = 7;

fn result_of(why: Refused) -> u32 {
    match why {
        Refused::Failure => FAILURE,
        Refused::NotFound => NOT_FOUND,
        Refused::Ended => 3,
        Refused::Full => 4,
        Refused::Unauthorized => 5,
    }
}

/// What the thread that asked for a teleport gets when it is under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Returns {
    Nothing,
    Result,
    JobId,
}

/// What waits for an answer of the coordinator.
enum Waiting {
    Leave(Leaving, Option<(Thread, Returns)>),
    Reserve(Thread),
    Find(Thread),
}

/// The teleport a player is on, attached to its `Player`: what is needed to try again.
#[derive(Default)]
struct Going(RefCell<Option<Leaving>>);

#[derive(Default)]
pub(crate) struct TeleportState {
    carried: Cell<bool>,
    last: Cell<u64>,
    asks: RefCell<Vec<(u64, TeleportAsk)>>,
    waiting: RefCell<HashMap<u64, Waiting>>,
    news: RefCell<Vec<(InstanceId, TeleportNews)>>,
    wishes: RefCell<Vec<Wish>>,
    client: arriving::ClientSide,
}

/// The value a carried argument is fired with.
fn leaf(value: Value) -> Argument {
    Argument::Leaf(RemoteLeaf::Value(value))
}

fn place_value(place: PlaceId) -> Value {
    Value::Int(i64::try_from(place.0).unwrap_or(i64::MAX))
}

/// Resumes a thread that waits, with what it asked for or an error raised in it.
fn finish(shared: &Shared, thread: Thread, outcome: Result<Vec<LuaValue>, String>) {
    let args = match outcome {
        Ok(mut values) => {
            values.insert(0, LuaValue::Boolean(true));
            values
        }
        Err(message) => vec![LuaValue::Boolean(false), shared.text(&message)],
    };
    let task = Task::Thread {
        thread,
        args,
        resume: ResumeWith::Args,
    };
    shared.schedule(task, |scheduler, task| scheduler.defer(task));
}

/// Puts a question to the host.
fn ask(shared: &Shared, ask: TeleportAsk, waiting: Waiting) {
    let number = shared.teleport.last.get() + 1;
    shared.teleport.last.set(number);
    let mut all = shared.teleport.waiting.borrow_mut();
    all.insert(number, waiting);
    shared.teleport.asks.borrow_mut().push((number, ask));
}

/// Tells the scripts here what becomes of a player's teleport.
fn hear(shared: &Shared, player: InstanceId, news: &TeleportNews) {
    let state = |state: u32, place: PlaceId, spawn: &str| {
        let args = [
            Value::enum_item("TeleportState", state),
            place_value(place),
            Value::string(spawn),
        ];
        fire(shared, player, "OnTeleport", &args);
    };
    match news {
        TeleportNews::State {
            state: number,
            place,
            spawn,
        } => state(*number, *place, spawn),
        TeleportNews::Go { .. } => {}
        TeleportNews::Failed { place, .. } => {
            state(FAILED, *place, "");
            let options = options::to_retry(shared, player, news);
            let TeleportNews::Failed {
                result, message, ..
            } = news
            else {
                return;
            };
            let Ok(service) = shared.model.borrow_mut().create_service(SERVICE) else {
                return;
            };
            let args = [
                Value::Instance(Some(player)),
                Value::enum_item("TeleportResult", *result),
                Value::string(message.as_str()),
                place_value(*place),
                Value::Instance(options),
            ];
            fire(shared, service, "TeleportInitFailed", &args);
        }
    }
}

/// Tells the scripts here, and the player's client.
fn tell(shared: &Shared, player: InstanceId, news: TeleportNews) {
    hear(shared, player, &news);
    if shared.teleport.carried.get() {
        shared.teleport.news.borrow_mut().push((player, news));
    }
}

/// A player's teleport came to nothing: it stays, and may be teleported again.
fn failed(shared: &Shared, player: InstanceId, leaving: &Leaving, result: u32, message: &str) {
    if !is_here(shared, player) {
        return;
    }
    let job = match &leaving.to {
        Destination::Server(job) => job.clone(),
        _ => String::new(),
    };
    let news = TeleportNews::Failed {
        result,
        message: message.to_owned(),
        place: leaving.place,
        job,
        data: leaving.data.clone(),
    };
    // One that is on another teleport stays on it.
    let going = shared.model.borrow().attached::<Going>(player);
    let before = match &going {
        Ok(going) => going.0.replace(Some(leaving.clone())),
        Err(_) => None,
    };
    tell(shared, player, news);
    if let Ok(going) = going {
        *going.0.borrow_mut() = before.filter(|_| result == IS_TELEPORTING);
    }
}

/// Has players leave for another server. `waits` is the thread that asked, if it waits
/// for the answer.
fn leave(shared: &Shared, mut leaving: Leaving, waits: Option<(Thread, Returns)>) {
    let on_the_way: Vec<InstanceId> = {
        let model = shared.model.borrow();
        let is_going = |player: &InstanceId| {
            let going = model.attached::<Going>(*player);
            going.is_ok_and(|going| going.0.borrow().is_some())
        };
        leaving.players.iter().copied().filter(is_going).collect()
    };
    for player in &on_the_way {
        let message = "the player is already being teleported";
        failed(shared, *player, &leaving, IS_TELEPORTING, message);
    }
    leaving
        .players
        .retain(|player| !on_the_way.contains(player));
    if leaving.players.is_empty() {
        if let Some((thread, returns)) = waits {
            let outcome = match returns {
                Returns::JobId => Err("every player is already being teleported".to_owned()),
                _ => Ok(Vec::new()),
            };
            finish(shared, thread, outcome);
        }
        return;
    }
    for &player in &leaving.players {
        if let Ok(going) = shared.model.borrow().attached::<Going>(player) {
            *going.0.borrow_mut() = Some(leaving.clone());
        }
        let states = match leaving.by_server {
            true => [REQUESTED, STARTED],
            false => [STARTED, WAITING],
        };
        for state in states {
            let news = TeleportNews::State {
                state,
                place: leaving.place,
                spawn: leaving.spawn.clone(),
            };
            tell(shared, player, news);
        }
    }
    let waiting = Waiting::Leave(leaving.clone(), waits);
    if shared.teleport.carried.get() {
        ask(shared, TeleportAsk::Leave(leaving), waiting);
    } else {
        refused(shared, waiting, FAILURE, NO_COORDINATOR);
    }
}

/// Why a server that has no coordinator teleports nobody.
const NO_COORDINATOR: &str = "this server was started with no coordinator, which finds a \
                              server of another place";

/// What was asked came to nothing.
fn refused(shared: &Shared, waiting: Waiting, result: u32, message: &str) {
    match waiting {
        Waiting::Leave(leaving, waits) => {
            for &player in &leaving.players {
                failed(shared, player, &leaving, result, message);
            }
            if let Some((thread, returns)) = waits {
                let outcome = match returns {
                    Returns::JobId => Err(message.to_owned()),
                    // The failure is told by `TeleportInitFailed`.
                    _ => Ok(Vec::new()),
                };
                finish(shared, thread, outcome);
            }
        }
        Waiting::Reserve(thread) | Waiting::Find(thread) => {
            finish(shared, thread, Err(message.to_owned()));
        }
    }
}

/// The players go: each hears so, and the thread that asked gets what it asked for.
fn sent(
    shared: &Shared,
    lua: &Lua,
    mut leaving: Leaving,
    went: Teleported,
    waits: Option<(Thread, Returns)>,
) {
    leaving.to = match leaving.to {
        Destination::NewReserved => Destination::Code(went.access_code.clone()),
        Destination::Public if leaving.players.len() > 1 => Destination::Server(went.job.clone()),
        other => other,
    };
    for (user, answer) in went.seats {
        let player = {
            let model = shared.model.borrow();
            let of_user = |player: &&InstanceId| {
                model.read(**player).value("UserId") == Some(Value::Int(user.0))
            };
            leaving.players.iter().find(of_user).copied()
        };
        let Some(player) = player else {
            continue;
        };
        if is_here(shared, player) {
            if let Ok(going) = shared.model.borrow().attached::<Going>(player) {
                *going.0.borrow_mut() = Some(leaving.clone());
            }
            let news = TeleportNews::State {
                state: IN_PROGRESS,
                place: went.place,
                spawn: leaving.spawn.clone(),
            };
            tell(shared, player, news);
        }
        // Told even of one who has left meanwhile, for the host to give its seat back.
        let news = TeleportNews::Go {
            user,
            answer,
            place: went.place,
            data: leaving.data.clone(),
            gui: leaving.gui,
        };
        tell(shared, player, news);
    }
    let Some((thread, returns)) = waits else {
        return;
    };
    let outcome = match returns {
        Returns::Nothing => Ok(Vec::new()),
        Returns::JobId => Ok(vec![shared.text(&went.job)]),
        Returns::Result => options::result(shared, lua, &went.private_server, &went.access_code)
            .map(|result| vec![result])
            .map_err(|error| error.to_string()),
    };
    finish(shared, thread, outcome);
}

impl Runtime {
    /// Says which server this is, which `game.JobId`, `GameId`, `PlaceId` and
    /// `PrivateServerId` tell. A server says it before its scripts start, and a client
    /// what its server told it.
    pub fn set_here(&self, here: &Here) {
        let mut model = self.shared.model.borrow_mut();
        let root = model.root();
        let game = i64::try_from(here.game.0).unwrap_or(i64::MAX);
        for (name, value) in [
            ("JobId", Value::string(here.job.as_str())),
            ("GameId", Value::Int(game)),
            ("PlaceId", place_value(here.place)),
            (
                "PrivateServerId",
                Value::string(here.private_server.as_str()),
            ),
            ("VIPServerId", Value::string(here.private_server.as_str())),
        ] {
            // Fails only where the class data has no such property.
            let _ = model.set_unchecked(root, name, value);
        }
    }

    /// Says the host puts teleports to a coordinator, or as a client to its server. The
    /// host says so at startup.
    pub fn carry_teleports(&self) {
        self.shared.teleport.carried.set(true);
    }

    /// On a server: what scripts asked of the coordinator since the last time, each with
    /// the number its answer is given with.
    pub fn take_teleport_asks(&self) -> Vec<(u64, TeleportAsk)> {
        std::mem::take(&mut *self.shared.teleport.asks.borrow_mut())
    }

    /// On a server: the coordinator's answer to the ask of that number.
    pub fn teleport_answered(&self, number: u64, reply: ServerReply) {
        let waiting = self.shared.teleport.waiting.borrow_mut().remove(&number);
        let Some(waiting) = waiting else {
            return;
        };
        let shared = &self.shared;
        match (waiting, reply) {
            (Waiting::Leave(leaving, waits), ServerReply::Teleported(went)) => {
                sent(shared, &self.lua, leaving, went, waits);
            }
            (Waiting::Reserve(thread), ServerReply::Reserved(reserved)) => {
                let values = vec![
                    shared.text(&reserved.access_code),
                    shared.text(&reserved.private_server),
                ];
                finish(shared, thread, Ok(values));
            }
            (Waiting::Find(thread), ServerReply::Found { place, job }) => {
                let here = {
                    let model = shared.model.borrow();
                    let ours = model.read(model.root()).text("JobId");
                    ours.is_some_and(|ours| *ours == *job)
                };
                let values = vec![
                    LuaValue::Boolean(here),
                    shared.text(""),
                    LuaValue::Number(place.0 as f64),
                    shared.text(&job),
                ];
                finish(shared, thread, Ok(values));
            }
            (waiting, ServerReply::Refused(error)) => {
                refused(shared, waiting, result_of(error.why), &error.message);
            }
            (waiting, _) => {
                refused(
                    shared,
                    waiting,
                    FAILURE,
                    "the coordinator gave another answer",
                );
            }
        }
        self.deliver();
    }

    /// On a server: what the players' clients are to be told since the last time.
    pub fn take_teleport_news(&self) -> Vec<(InstanceId, TeleportNews)> {
        std::mem::take(&mut *self.shared.teleport.news.borrow_mut())
    }

    /// On a server: a player that was told to go has not gone. It stays, and its client
    /// is told so.
    pub fn teleport_undone(&self, player: InstanceId, message: &str) {
        let going = self.shared.model.borrow().attached::<Going>(player);
        let leaving = going.ok().and_then(|going| going.0.borrow_mut().take());
        if let Some(leaving) = leaving {
            failed(&self.shared, player, &leaving, FAILURE, message);
            self.deliver();
        }
    }

    /// On a server: a client's script has its own player leave.
    pub fn teleport_wished(&self, player: InstanceId, wish: Wish) {
        let to = match wish.job.is_empty() {
            true => Destination::Public,
            false => Destination::Server(wish.job),
        };
        let leaving = Leaving {
            place: wish.place,
            to,
            players: vec![player],
            spawn: wish.spawn,
            data: wish.data,
            gui: None,
            by_server: false,
            force_public: false,
        };
        leave(&self.shared, leaving, None);
        self.deliver();
    }

    /// On a client: the teleports its scripts asked for since the last time.
    pub fn take_teleport_wishes(&self) -> Vec<Wish> {
        std::mem::take(&mut *self.shared.teleport.wishes.borrow_mut())
    }

    /// On a client: what the server says becomes of its player's teleport.
    pub fn teleport_heard(&self, player: InstanceId, news: &TeleportNews) {
        hear(&self.shared, player, news);
    }

    /// As [`add_player`](Self::add_player), for one who was teleported here: from where
    /// is known before `PlayerAdded` fires, and the first character appears at the
    /// `SpawnLocation` the teleport named. `locale` is what the player's machine is set
    /// to, as [`set_player_locale`](Self::set_player_locale) takes it.
    pub fn add_arriving_player(
        &self,
        user: &placewright_players::User,
        arrival: Option<(Arrival, Option<Argument>)>,
        locale: &str,
    ) -> Result<InstanceId, placewright_players::Error> {
        self.join(user, false, |shared, player| {
            crate::localization::set_player(shared, player, locale);
            let Some((arrival, data)) = arrival else {
                return;
            };
            let model = shared.model.borrow();
            if let Ok(at) = model.attached::<ArriveAt>(player) {
                at.set(&arrival.spawn);
            }
            arriving::set_join_data(&model, player, arrival, data);
        })
    }
}
