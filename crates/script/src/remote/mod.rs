//! `RemoteEvent`, `UnreliableRemoteEvent` and `RemoteFunction`, and on one side alone
//! `BindableEvent` and `BindableFunction`.
//!
//! The runtime sends nothing itself: what scripts fire waits in an outbox for the host
//! ([`Runtime::take_remotes`]), and the host hands over what came from the other side
//! ([`Runtime::receive_remote`]). A runtime whose host carries no remotes, and which has
//! a local player, plays both sides, and hands each message to itself.
//!
//! The design is in `.claude/docs/design/remotes.md`.

pub(crate) mod callback;
pub(crate) mod carry;
mod ownership;
pub(crate) mod session;
mod share;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use mlua::chunk::ChunkMode;
use mlua::{Function, Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::remote::{RemoteMessage, RemoteTarget};
use placewright_core::{DataModel, InstanceId, Signal};

pub(crate) use self::callback::callback;
use self::callback::run_callback;
pub(crate) use self::callback::{outcome, run_function, set_callback, set_only, unreadable};
use self::carry::Arguments;
use self::share::{user_of, Running, Shares, Unheard};
use crate::runtime::call::{fail, guard, Args};
use crate::runtime::collecting::{forget, Gone, Keep};
use crate::runtime::signal::{flush_if_immediate, flush_round};
use crate::runtime::task::Task;
use crate::runtime::{OutputLevel, Runtime, Shared, GLUE_NAME};

const BASE_EVENT: &str = "BaseRemoteEvent";
const REMOTE_FUNCTION: &str = "RemoteFunction";
const BINDABLE_EVENT: &str = "BindableEvent";
pub(crate) const BINDABLE_FUNCTION: &str = "BindableFunction";

const ON_SERVER_EVENT: &str = "OnServerEvent";
const ON_CLIENT_EVENT: &str = "OnClientEvent";
const ON_SERVER_INVOKE: &str = "OnServerInvoke";
const ON_CLIENT_INVOKE: &str = "OnClientInvoke";
pub(crate) const ON_INVOKE: &str = "OnInvoke";

/// The methods only these classes have.
pub(crate) const METHODS: [(&str, &str); 14] = [
    ("FireServer", BASE_EVENT),
    ("FireClient", BASE_EVENT),
    ("FireAllClients", BASE_EVENT),
    ("InvokeServer", REMOTE_FUNCTION),
    ("InvokeClient", REMOTE_FUNCTION),
    ("Fire", BINDABLE_EVENT),
    ("Invoke", BINDABLE_FUNCTION),
    ("SetNetworkOwner", ownership::PART),
    ("SetNetworkOwnershipAuto", ownership::PART),
    ("GetNetworkOwner", ownership::PART),
    ("GetNetworkOwnershipAuto", ownership::PART),
    ("CanSetNetworkOwnership", ownership::PART),
    ("Kick", session::PLAYER),
    ("RemoveDefaultLoadingScreen", session::REPLICATED_FIRST),
];

/// The signals fired here.
pub(crate) const SIGNALS: [(&str, &[&str]); 2] = [
    (BASE_EVENT, &[ON_SERVER_EVENT, ON_CLIENT_EVENT]),
    (BINDABLE_EVENT, &["Event"]),
];

/// A script that waits for the other side's answer.
struct Asked {
    thread: Thread,
    /// The player whose client was asked, on a server.
    player: Option<InstanceId>,
}

/// An invocation from the other side that no callback has taken yet.
struct Invocation {
    call: u32,
    arguments: Arguments,
    from: Option<InstanceId>,
    /// What it names, and its share of what may wait, once it waits.
    kept: Option<(Vec<Keep>, Unheard)>,
}

/// An event nothing has heard yet, what it names and its share of what may wait.
type Waiting = (Arguments, Vec<Keep>, Unheard);

/// Which way a message of a remote goes past a [watcher](Runtime::watch_remotes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passing {
    /// Scripts here sent it there.
    To(RemoteTarget),
    /// It came from the client of this player, or with none from the server.
    From(Option<InstanceId>),
}

/// Hears of each message of a remote that passes. It may look at the tree.
pub type RemoteWatcher = Box<dyn FnMut(Passing, &RemoteMessage)>;

/// The remotes' state in one runtime.
#[derive(Default)]
pub(crate) struct RemoteState {
    /// Whether the host carries what is fired to the other side.
    carried: Cell<bool>,
    outbox: RefCell<Vec<(RemoteTarget, RemoteMessage)>>,
    /// Who is told of each message that passes, for a tool that shows them.
    watcher: RefCell<Option<RemoteWatcher>>,
    /// The events that arrived on a remote nothing listened to, oldest first.
    waiting: RefCell<HashMap<InstanceId, VecDeque<Waiting>>>,
    callbacks: RefCell<HashMap<(InstanceId, &'static str), Function>>,
    /// The invocations that arrived before their callback was set.
    invoked: RefCell<HashMap<InstanceId, VecDeque<Invocation>>>,
    /// The threads that invoked a `BindableFunction` before its callback was set.
    unanswered: RefCell<HashMap<InstanceId, Vec<Thread>>>,
    asked: RefCell<HashMap<u32, Asked>>,
    last_call: Cell<u32>,
    /// The remotes a dropped event was reported of.
    told: RefCell<HashSet<InstanceId>>,
    shares: Shares,
    /// The users of whom it was reported that too many callbacks run for them.
    told_busy: RefCell<HashSet<i64>>,
    /// Runs a callback and hands on what came of it; see `remote.luau`.
    runner: OnceCell<Function>,
    pub(crate) session: session::SessionState,
}

impl RemoteState {
    fn passes(&self, way: Passing, message: &RemoteMessage) {
        if let Some(watcher) = self.watcher.borrow_mut().as_mut() {
            watcher(way, message);
        }
    }

    /// Whether a thread waits for the callback of the instance to be set.
    pub(crate) fn is_waited_for(&self, id: InstanceId) -> bool {
        self.unanswered.borrow().contains_key(&id)
    }

    /// Drops what a destroyed `RemoteFunction` would call: the other side does not reach
    /// it any more, and a function that names the instance would hold it for ever.
    pub(crate) fn drop_callbacks(&self, model: &DataModel, id: InstanceId) {
        let mut callbacks = self.callbacks.borrow_mut();
        if !callbacks.is_empty() && model.is_destroyed(id) == Ok(true) {
            for name in [ON_SERVER_INVOKE, ON_CLIENT_INVOKE] {
                callbacks.remove(&(id, name));
            }
        }
    }

    /// Forgets instances that are gone.
    pub(crate) fn forget(&self, gone: &Gone) {
        forget(&self.waiting, gone);
        forget(&self.invoked, gone);
        forget(&self.unanswered, gone);
        let mut told = self.told.borrow_mut();
        for id in gone {
            told.remove(id);
        }
        let mut callbacks = self.callbacks.borrow_mut();
        if !callbacks.is_empty() {
            callbacks.retain(|(id, _), _| !gone.contains(id));
        }
    }
}

/// Whether scripts here are a server's.
pub(crate) fn decides(shared: &Shared) -> bool {
    !shared.players.borrow().follows()
}

/// Whether scripts here are a client's.
pub(crate) fn has_a_player(shared: &Shared) -> bool {
    !decides(shared) || session::local_player(shared).is_some()
}

/// Fails unless the method was called on a side that has it.
pub(crate) fn needs(side: bool, name: &str, what: &str) -> mlua::Result<()> {
    if side {
        return Ok(());
    }
    fail(format!("{name} can only be called from the {what}"))
}

/// Hands a message to the host, or in a runtime that plays both sides to itself.
fn post(shared: &Rc<Shared>, target: RemoteTarget, message: RemoteMessage) {
    if shared.remote.carried.get() {
        shared.remote.passes(Passing::To(target), &message);
        shared.remote.outbox.borrow_mut().push((target, message));
        return;
    }
    let Some(player) = session::local_player(shared) else {
        return;
    };
    let from = match target {
        RemoteTarget::Server => Some(player),
        RemoteTarget::Player(to) if to != player => return,
        RemoteTarget::Player(_) | RemoteTarget::AllPlayers => None,
    };
    let task = Task::Host(Box::new(move |shared: &Rc<Shared>| {
        receive(shared, message, from);
    }));
    shared.schedule(task, |scheduler, task| scheduler.defer(task));
}

/// The player a method that asks one client was given.
fn player_argument(shared: &Shared, args: &Args, name: &str) -> mlua::Result<InstanceId> {
    let model = shared.model.borrow();
    match crate::runtime::call::instance_of(args.get(1)) {
        Some(id) if model.is_a(id, session::PLAYER) == Ok(true) => Ok(id),
        _ => fail(format!("{name}: player argument must be a Player object")),
    }
}

fn is_unreliable(shared: &Shared, remote: InstanceId) -> bool {
    shared.model.borrow().is_a(remote, "UnreliableRemoteEvent") == Ok(true)
}

/// Adds the methods to the tables the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let yielding: Table = raw.raw_get("yielding")?;

    for name in ["FireServer", "FireClient", "FireAllClients"] {
        let s = shared.clone();
        let fire = guard(lua, name, move |lua, args| {
            let remote = args.this_of(&s, BASE_EVENT)?;
            let (target, first) = if name == "FireServer" {
                needs(has_a_player(&s), name, "client")?;
                (RemoteTarget::Server, 1)
            } else {
                needs(decides(&s), name, "server")?;
                if name == "FireClient" {
                    (RemoteTarget::Player(player_argument(&s, &args, name)?), 2)
                } else {
                    (RemoteTarget::AllPlayers, 1)
                }
            };
            let args = carry::remote(&s, lua, &args.rest(first))?;
            let reliable = !is_unreliable(&s, remote);
            let message = RemoteMessage::Event {
                remote,
                reliable,
                args,
            };
            post(&s, target, message);
            Ok(())
        })?;
        methods.raw_set(name, fire)?;
    }

    for name in ["InvokeServer", "InvokeClient"] {
        let s = shared.clone();
        let invoke = guard(lua, name, move |lua, args| {
            let remote = args.this_of(&s, REMOTE_FUNCTION)?;
            let (target, player, first) = if name == "InvokeServer" {
                needs(has_a_player(&s), name, "client")?;
                (RemoteTarget::Server, None, 1)
            } else {
                needs(decides(&s), name, "server")?;
                let player = player_argument(&s, &args, name)?;
                if !session::is_here(&s, player) {
                    return fail(PLAYER_LEFT);
                }
                (RemoteTarget::Player(player), Some(player), 2)
            };
            let args = carry::remote(&s, lua, &args.rest(first))?;
            let call = s.remote.last_call.get().wrapping_add(1);
            s.remote.last_call.set(call);
            let thread = lua.current_thread();
            let asked = Asked { thread, player };
            s.remote.asked.borrow_mut().insert(call, asked);
            post(&s, target, RemoteMessage::Invoke { remote, call, args });
            Ok(())
        })?;
        yielding.raw_set(name, invoke)?;
    }

    let s = shared.clone();
    let fire = guard(lua, "Fire", move |lua, args| {
        let event = args.this_of(&s, BINDABLE_EVENT)?;
        let args = Arguments::local(&s, lua, &args.rest(1))?;
        let _ = s
            .model
            .borrow_mut()
            .fire(event, &Signal::named("Event"), &[args.into_value()]);
        flush_if_immediate(&s);
        Ok(())
    })?;
    methods.raw_set("Fire", fire)?;

    // The two the Luau side of `Invoke` calls.
    let ours = lua.create_table()?;
    ours.raw_set("methods", &methods)?;
    let s = shared.clone();
    ours.raw_set(
        "copy",
        guard(lua, "Invoke", move |lua, args| {
            let copied = Arguments::local(&s, lua, args.all())?;
            let to = s.running.current_actor();
            copied.to_lua(&s, lua, to).map(MultiValue::from_vec)
        })?,
    )?;
    let s = shared.clone();
    ours.raw_set(
        "callback_of",
        guard(lua, "Invoke", move |lua, args| {
            let function = args.this_of(&s, BINDABLE_FUNCTION)?;
            let callback = callback(&s, function, ON_INVOKE);
            if callback.is_none() {
                let mut unanswered = s.remote.unanswered.borrow_mut();
                let threads = unanswered.entry(function).or_default();
                threads.push(lua.current_thread());
            }
            let across = callback.as_ref().is_some_and(|callback| {
                s.running.actor_of(s.running.of_function(callback)) != s.running.current_actor()
            });
            Ok((callback, across))
        })?,
    )?;
    let s = shared.clone();
    ours.raw_set(
        "across",
        guard(lua, "Invoke", move |lua, args| {
            callback::invoke_across(&s, lua, args.function(0)?, &args.rest(1))
        })?,
    )?;
    let runner = lua
        .load(include_str!("remote.luau"))
        .set_name(format!("={GLUE_NAME}"))
        .set_mode(ChunkMode::Text)
        .call(ours)?;
    let _ = shared.remote.runner.set(runner);
    ownership::register(lua, shared, &methods)?;
    session::register(lua, shared, &methods)
}

/// What an `InvokeClient` fails with when its player leaves.
const PLAYER_LEFT: &str = "the player left the game before their client answered";

/// Reports, once for each remote, that what arrived on it was dropped.
fn report_dropped(shared: &Shared, id: InstanceId, handler: &str, what: &str) {
    if !shared.remote.told.borrow_mut().insert(id) {
        return;
    }
    let path = shared.model.borrow().full_name(id).unwrap_or_default();
    shared.emit(
        OutputLevel::Error,
        &format!(
            "Remote event invocation {what} for {path}; did you forget to implement {handler}?"
        ),
    );
}

/// Takes a message from the other side: on a server, from the client of the player
/// `from`; on a client, from the server.
pub(crate) fn receive(shared: &Rc<Shared>, message: RemoteMessage, from: Option<InstanceId>) {
    match message {
        RemoteMessage::Event {
            remote,
            reliable,
            args,
        } => {
            let handler = event_signal(from);
            if shared.model.borrow().is_a(remote, BASE_EVENT) != Ok(true) {
                return;
            }
            let reliable = reliable && !is_unreliable(shared, remote);
            let arguments = Arguments::Remote { player: from, args };
            let signal = Signal::named(handler);
            let listened = shared.model.borrow().is_listened(remote, &signal);
            let mut waiting = shared.remote.waiting.borrow_mut();
            // What waits comes first.
            let behind = waiting.get(&remote).is_some_and(|queue| !queue.is_empty());
            if listened && (!behind || !reliable) {
                drop(waiting);
                let args = [arguments.into_value()];
                let _ = shared.model.borrow_mut().fire(remote, &signal, &args);
                flush_if_immediate(shared);
            } else if !reliable {
                drop(waiting);
                report_dropped(shared, remote, handler, "discarded event");
            } else {
                if !waiting.contains_key(&remote) {
                    let model = shared.model.borrow();
                    waiting.retain(|id, _| model.contains(*id));
                }
                let user = user_of(shared, from);
                let share = shared.remote.shares.wait(remote, user, &arguments);
                let full = share.is_none();
                if let Some(share) = share {
                    let kept = arguments.keep(shared);
                    let queue = waiting.entry(remote).or_default();
                    queue.push_back((arguments, kept, share));
                }
                drop(waiting);
                if full {
                    report_dropped(shared, remote, handler, "queue exhausted");
                }
            }
        }
        RemoteMessage::Invoke { remote, call, args } => {
            let name = if from.is_some() {
                ON_SERVER_INVOKE
            } else {
                ON_CLIENT_INVOKE
            };
            if shared.model.borrow().is_a(remote, REMOTE_FUNCTION) != Ok(true) {
                return;
            }
            let arguments = Arguments::Remote { player: from, args };
            let invocation = Invocation {
                call,
                arguments,
                from,
                kept: None,
            };
            run_callback(shared, remote, name, invocation);
        }
        RemoteMessage::Return { call, result } => {
            let asked = {
                let mut asked = shared.remote.asked.borrow_mut();
                // A client answers only what it was asked itself.
                match asked.get(&call) {
                    Some(call) if call.player == from => {}
                    _ => return,
                }
                asked.remove(&call)
            };
            if let Some(asked) = asked {
                let result = result.map(|args| Arguments::Remote { player: None, args });
                resume_asked(shared, &asked.thread, result);
            }
        }
    }
}

/// Resumes a thread that waits for the other side with its answer, as the glue takes it.
fn resume_asked(shared: &Rc<Shared>, thread: &Thread, result: Result<Arguments, String>) {
    let Some(lua) = shared.lua.try_upgrade() else {
        return;
    };
    let args = match result {
        Ok(arguments) => arguments.to_lua(shared, &lua, None).map(|args| {
            let mut all = vec![LuaValue::Boolean(true)];
            all.extend(args);
            all
        }),
        Err(message) => lua
            .create_string(message)
            .map(|message| vec![LuaValue::Boolean(false), LuaValue::String(message)]),
    };
    match args {
        Ok(args) => {
            shared.resume(thread, args);
        }
        Err(error) => shared.report(&error),
    }
}

/// The signal an event fires here: a client's fires the server's.
fn event_signal(from: Option<InstanceId>) -> &'static str {
    if from.is_some() {
        ON_SERVER_EVENT
    } else {
        ON_CLIENT_EVENT
    }
}

/// Something connected to a signal: what waited for a listener on it is delivered at the
/// next resumption point, one event at a time for as long as anything listens, so that a
/// loop of `Wait` hears each.
pub(crate) fn connected(shared: &Rc<Shared>, id: InstanceId, signal: &Signal) {
    let Signal::Named(name) = signal else {
        return;
    };
    if !shared.remote.waiting.borrow().contains_key(&id) {
        return;
    }
    let signal = Signal::named(name.clone());
    let task = Task::Host(Box::new(move |shared: &Rc<Shared>| {
        deliver_waiting(shared, id, signal);
    }));
    shared.schedule(task, |scheduler, task| scheduler.defer(task));
}

/// Delivers what waited for a listener on a signal, for as long as anything listens. What
/// the host's turn is too short for waits for the next: a loop of `Wait` listens again
/// only once it has run.
fn deliver_waiting(shared: &Rc<Shared>, id: InstanceId, signal: Signal) {
    while shared.model.borrow().is_listened(id, &signal) {
        if shared.turns.is_behind() {
            let later = move |shared: &Rc<Shared>, _: &Lua| deliver_waiting(shared, id, signal);
            return shared.turns.put_off(later);
        }
        let next = {
            let mut waiting = shared.remote.waiting.borrow_mut();
            let next = waiting.get_mut(&id).and_then(VecDeque::pop_front);
            if next.is_none() {
                waiting.remove(&id);
            }
            next
        };
        let Some((arguments, _kept, _share)) = next else {
            return;
        };
        let args = [arguments.into_value()];
        let _ = shared.model.borrow_mut().fire(id, &signal, &args);
        flush_round(shared);
    }
}

/// Fails unless this side has the signal, which `OnServerEvent` and `OnClientEvent` say
/// of themselves.
pub(crate) fn check_side(shared: &Shared, signal: &Signal) -> mlua::Result<()> {
    let Signal::Named(name) = signal else {
        return Ok(());
    };
    match &**name {
        ON_SERVER_EVENT if !decides(shared) => fail("OnServerEvent can only be used on the server"),
        ON_CLIENT_EVENT if !has_a_player(shared) => {
            fail("OnClientEvent can only be used on the client")
        }
        _ => Ok(()),
    }
}

/// A player leaves: every script that waits for its client's answer gets an error, and what
/// it sent that nothing has heard yet is dropped. The callbacks that run for it run on, as
/// one that saves what the player did must, and their answers go nowhere.
pub(crate) fn player_left(shared: &Rc<Shared>, player: InstanceId) {
    let of_it = |from: &Arguments| from.player() == Some(player);
    let waiting = &shared.remote.waiting;
    waiting.borrow_mut().retain(|_, queue| {
        queue.retain(|(arguments, ..)| !of_it(arguments));
        !queue.is_empty()
    });
    let invoked = &shared.remote.invoked;
    invoked.borrow_mut().retain(|_, queue| {
        queue.retain(|invocation| !of_it(&invocation.arguments));
        !queue.is_empty()
    });
    if let Some(user) = user_of(shared, Some(player)) {
        shared.remote.told_busy.borrow_mut().remove(&user);
    }
    let threads: Vec<Thread> = {
        let mut asked = shared.remote.asked.borrow_mut();
        let mut calls: Vec<u32> = asked
            .iter()
            .filter(|(_, asked)| asked.player == Some(player))
            .map(|(call, _)| *call)
            .collect();
        calls.sort_unstable();
        calls
            .into_iter()
            .filter_map(|call| asked.remove(&call))
            .map(|asked| asked.thread)
            .collect()
    };
    for thread in threads {
        resume_asked(shared, &thread, Err(PLAYER_LEFT.to_owned()));
    }
    session::player_left(shared, player);
}

impl Runtime {
    /// Says the host carries remotes between this runtime and the other side: from now
    /// on what scripts fire waits for [`take_remotes`](Self::take_remotes). The host
    /// says so at startup.
    pub fn carry_remotes(&self) {
        self.shared.remote.carried.set(true);
    }

    /// What scripts fired, invoked and returned since the last time, in order, each with
    /// where it goes.
    pub fn take_remotes(&self) -> Vec<(RemoteTarget, RemoteMessage)> {
        std::mem::take(&mut *self.shared.remote.outbox.borrow_mut())
    }

    /// Hands over what came from the other side: on a server, from the client of the
    /// player `from`; on a client, from the server. Its listeners run at the next
    /// [`deliver`](Self::deliver) or step, or at once in immediate mode.
    pub fn receive_remote(&self, message: RemoteMessage, from: Option<InstanceId>) {
        self.shared.remote.passes(Passing::From(from), &message);
        receive(&self.shared, message, from);
    }

    /// Has `watcher` told of each message of a remote that passes from now on, for a tool that
    /// shows them; `None` ends it. Nobody is told until this is called.
    pub fn watch_remotes(&self, watcher: Option<RemoteWatcher>) {
        *self.shared.remote.watcher.borrow_mut() = watcher;
    }

    /// A message of the host's own in the scripts' output.
    pub fn output(&self, level: OutputLevel, text: &str) {
        self.shared.emit(level, text);
    }
}
