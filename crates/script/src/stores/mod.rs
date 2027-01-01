//! The store services: `DataStoreService`, `MemoryStoreService` and
//! `MessagingService`, over the roles the host hands in at startup.
//!
//! Every `...Async` call checks its arguments at once, makes one request of the role
//! and yields the calling thread. Each step the runtime polls the roles; a reply runs
//! what was kept for it, which resumes the thread at that step's resumption point, with
//! the result or with an error raised in the thread. An update reads, has the script's
//! function make the new value, and writes it only if the key is still at the version
//! read; a write that loses runs the function again on what is there now.
//!
//! A runtime given no stores, as a client's is, has the services but refuses their
//! calls. The design is in `.claude/docs/design/store-services.md`.

pub(crate) mod budget;
mod data;
mod lists;
mod memory;
mod messaging;
mod notes;
pub(crate) mod pages;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::thread::ThreadStatus;
use mlua::{Function, Lua, MultiValue, Value as LuaValue, Variadic};
use placewright_core::InstanceId;
use placewright_roles::{
    DataRequest, DataResult, DataStore, GameId, MemoryRequest, MemoryStore, Messaging,
    MessagingRequest, RequestId,
};

use crate::runtime::call::{fail, or_fail};
use crate::runtime::running::RunId;
use crate::runtime::services::ServiceMethod;
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::Shared;

/// The methods of the store services and of what they give.
pub(crate) const METHODS: [&[ServiceMethod]; 6] = [
    data::METHODS,
    lists::METHODS,
    notes::METHODS,
    pages::METHODS,
    memory::METHODS,
    messaging::METHODS,
];

/// The runtime's own seconds, which allowances and waits are counted in.
fn now(shared: &Shared) -> f64 {
    shared.scheduler.borrow().time()
}

/// What is to happen with the answer to a request.
type Then<R> = Box<dyn FnOnce(&Rc<Shared>, &Lua, R)>;

/// The roles behind the store services, handed to a game server's runtime at
/// startup. Each is this server's own handle; the game id is part of every key and
/// topic, so one game never reaches another's.
pub struct Stores {
    pub game: GameId,
    pub data: Box<dyn DataStore>,
    pub messaging: Box<dyn Messaging>,
    pub memory: Box<dyn MemoryStore>,
    /// The machine's clock in milliseconds since the Unix epoch, for when a value was
    /// written and a message was sent.
    pub unix_ms: Box<dyn Fn() -> u64>,
    /// What the server's scripts may reach besides the stores.
    pub outside: crate::Outside,
}

/// The store services' state in one runtime.
#[derive(Default)]
pub(crate) struct StoreState {
    handles: RefCell<Option<Stores>>,
    data: data::DataState,
    memory: memory::MemoryState,
    messaging: messaging::MessagingState,
    last_connection: Cell<u64>,
}

impl StoreState {
    pub(crate) fn set(&self, stores: Stores) {
        *self.handles.borrow_mut() = Some(stores);
    }

    pub(crate) fn game(&self) -> GameId {
        self.handles
            .borrow()
            .as_ref()
            .map_or(GameId(0), |stores| stores.game)
    }

    pub(crate) fn unix_ms(&self) -> u64 {
        self.handles
            .borrow()
            .as_ref()
            .map_or(0, |stores| (stores.unix_ms)())
    }

    /// Runs `ask` on the stores, or says why it could not.
    fn ask(&self, ask: impl FnOnce(&mut Stores) -> RequestId) -> Result<RequestId, String> {
        match self.handles.try_borrow_mut() {
            Ok(mut handles) => handles
                .as_mut()
                .map(ask)
                .ok_or_else(|| "this game was started with no stores".to_owned()),
            Err(_) => Err("the stores cannot be asked from here".to_owned()),
        }
    }

    fn ask_data(&self, request: DataRequest) -> Result<RequestId, String> {
        self.ask(|stores| stores.data.request(request))
    }

    fn ask_memory(&self, request: MemoryRequest) -> Result<RequestId, String> {
        self.ask(|stores| stores.memory.request(request))
    }

    fn ask_messaging(&self, request: MessagingRequest) -> Result<RequestId, String> {
        self.ask(|stores| stores.messaging.request(request))
    }

    /// The number of a new subscription or watcher.
    fn new_connection(&self) -> u64 {
        self.last_connection.set(self.last_connection.get() + 1);
        self.last_connection.get()
    }
}

/// Fails unless this runtime can reach the store behind `service`: a client never
/// can, as on Roblox, and a runtime given no stores cannot either.
fn reachable(shared: &Shared, service: &str) -> mlua::Result<()> {
    if shared.players.borrow().follows() {
        return fail(match service {
            data::SERVICE => "DataStore can't be accessed from client".to_owned(),
            other => format!("{other} can only be executed by game server"),
        });
    }
    if shared.stores.handles.borrow().is_none() {
        return fail(format!(
            "{service} is not available: this game was started with no stores"
        ));
    }
    Ok(())
}

/// Whether there is a data store here.
pub(crate) fn has_data(shared: &Shared) -> bool {
    shared.stores.handles.borrow().is_some()
}

/// Makes a request of the data store for the engine itself, which is counted against no
/// budget of the scripts'.
pub(crate) fn ask_data(
    shared: &Rc<Shared>,
    lua: &Lua,
    request: DataRequest,
    then: impl FnOnce(&Rc<Shared>, &Lua, DataResult) + 'static,
) {
    data::send_uncounted(shared, lua, request, Box::new(then));
}

/// Makes the instance that stands for a store, outside the tree, named as it is. It
/// lasts as long as the runtime.
fn make_instance(shared: &Shared, class: &str, name: &str) -> mlua::Result<InstanceId> {
    let mut model = shared.model.borrow_mut();
    let id = or_fail(model.create_unchecked(class))?;
    let _ = model.set(id, "Name", placewright_core::Value::string(name));
    Ok(id)
}

/// Ends a subscription or a watch: its function is called no more.
pub(crate) fn unsubscribe(shared: &Shared, connection: u64) {
    messaging::unsubscribe(shared, connection);
    data::unwatch(shared, connection);
}

/// Whether the connection of a subscription or a watch is still connected.
pub(crate) fn subscribed(shared: &Shared, connection: u64) -> bool {
    messaging::subscribed(shared, connection) || data::watches(shared, connection)
}

/// Calls a script's function in a thread of its own at the next resumption point,
/// unless the script was stopped.
pub(crate) fn call_later(
    shared: &Shared,
    lua: &Lua,
    run: Option<RunId>,
    function: &Function,
    args: Vec<LuaValue>,
) {
    if run.is_some_and(|run| shared.is_stopped(run)) {
        return;
    }
    match lua.create_thread(function.clone()) {
        Ok(thread) => {
            shared.running.own(&thread, run);
            let task = Task::Thread {
                thread,
                args,
                resume: ResumeWith::Args,
                parallel: false,
            };
            shared.schedule(task, |scheduler, task| scheduler.defer(task));
        }
        Err(error) => shared.report(&error),
    }
}

/// Calls the function of an update in a thread of its own, which may not yield. Gives
/// its results.
fn call_transform(
    shared: &Shared,
    lua: &Lua,
    function: &Function,
    args: Vec<LuaValue>,
) -> mlua::Result<Vec<LuaValue>> {
    let Some(_nested) = shared.enter() else {
        return fail("UpdateAsync is nested too deeply");
    };
    let thread = lua.create_thread(function.clone())?;
    let result = thread.resume::<MultiValue>(MultiValue::from_vec(args));
    if thread.status() == ThreadStatus::Resumable {
        // It yielded. Nothing may resume it now.
        shared.unschedule(&thread);
        let _ = shared.close.call::<Variadic<LuaValue>>(&thread);
        return fail("UpdateAsync's transform function cannot yield");
    }
    Ok(result?.into_vec())
}

/// Has the data store carry out what was asked of it, with no step: what waits for its
/// budget is sent all the same, and each answer that has come resumes its thread at the next
/// resumption point.
pub(crate) fn settle(shared: &Rc<Shared>, lua: &Lua) {
    data::send_all(shared);
    let replies = match shared.stores.handles.borrow_mut().as_mut() {
        Some(stores) => stores.data.poll(),
        None => return,
    };
    data::step(shared, lua, replies);
}

/// Whether nothing asked of the data store is waited for.
pub(crate) fn is_settled(shared: &Shared) -> bool {
    !has_data(shared) || data::is_idle(shared)
}

/// Polls each role and hands what has arrived to whatever waits for it. The threads
/// resume at the next resumption point. The runtime calls this at the start of each
/// step.
pub(crate) fn poll(shared: &Rc<Shared>, lua: &Lua) {
    // Each poll is taken whole before any script code runs, which may ask more.
    let (data, memory, messaging) = {
        let mut handles = shared.stores.handles.borrow_mut();
        let Some(stores) = handles.as_mut() else {
            return;
        };
        (
            stores.data.poll(),
            stores.memory.poll(),
            stores.messaging.poll(),
        )
    };
    data::step(shared, lua, data);
    memory::step(shared, lua, memory);
    messaging::step(shared, lua, messaging);
}
