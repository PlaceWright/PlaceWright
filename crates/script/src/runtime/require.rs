//! `require` for ModuleScripts: runs a module once and caches what it returns. A module
//! that yields while it loads makes whoever requires it wait. A module may be named by
//! its path from the script that asks, as well as by the instance.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::thread::ThreadStatus;
use mlua::{Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::{DataModel, InstanceId};

use crate::instance::source_of;
use crate::runtime::call::{fail, guard, instance_of, Args};
use crate::runtime::Shared;

const INVALID_ARGUMENT: &str = "Attempted to call require with invalid argument(s).";
const LOAD_ERROR: &str = "Requested module experienced an error while loading";
const NOT_ONE_VALUE: &str = "Module code did not return exactly one value";

/// Where a module is in its life.
enum Module {
    /// It has begun and not ended. These threads wait for what it returns.
    Loading(Vec<Thread>),
    /// It returned this value.
    Loaded(LuaValue),
    /// It failed. The first to require it is told this, and later ones only that it did.
    Failed(&'static str),
}

/// Every module that was required.
#[derive(Default)]
pub(crate) struct Modules {
    all: RefCell<HashMap<InstanceId, Module>>,
    /// The modules that load now, by the address of their thread. The thread is kept so
    /// that the address stays its own.
    threads: RefCell<HashMap<usize, (Thread, InstanceId)>>,
    /// The module each loading module waits for.
    needs: RefCell<HashMap<InstanceId, InstanceId>>,
}

impl Modules {
    /// Whether `module` waits, itself or through others, for `other` to load.
    fn waits_for(&self, module: InstanceId, other: InstanceId) -> bool {
        let needs = self.needs.borrow();
        let mut at = Some(module);
        while let Some(module) = at {
            if module == other {
                return true;
            }
            at = needs.get(&module).copied();
        }
        false
    }

    fn is_loading(&self, module: InstanceId) -> bool {
        matches!(self.all.borrow().get(&module), Some(Module::Loading(_)))
    }
}

/// Adds `require` to the table the glue wraps. It gives `true` and what the module
/// returned, or `false` once the calling thread is noted to be resumed when that is
/// known: with `true` and the value, or `false` and a message.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let s = shared.clone();
    raw.raw_set(
        "require",
        guard(lua, "require", move |lua, args| {
            let id = asked_for(&s, &args)?;
            if s.model.borrow().is_a(id, "ModuleScript") != Ok(true) {
                return fail(INVALID_ARGUMENT);
            }
            let asker = s
                .running
                .current_script()
                .filter(|asker| s.modules.is_loading(*asker));
            let is_new = !s.modules.all.borrow().contains_key(&id);
            if is_new {
                if let Some(asker) = asker {
                    s.modules.needs.borrow_mut().insert(asker, id);
                }
                begin(lua, &s, id);
            }
            let mut all = s.modules.all.borrow_mut();
            match all.get_mut(&id) {
                Some(Module::Loaded(value)) => Ok((true, value.clone())),
                Some(Module::Failed(message)) => fail(std::mem::replace(message, LOAD_ERROR)),
                Some(Module::Loading(waiting)) => {
                    if let Some(asker) = asker {
                        if s.modules.waits_for(id, asker) {
                            return fail("Requested module was required recursively");
                        }
                        s.modules.needs.borrow_mut().insert(asker, id);
                    }
                    waiting.push(s.waiting_thread(lua));
                    Ok((false, LuaValue::Nil))
                }
                None => fail(LOAD_ERROR),
            }
        })?,
    )
}

/// The module a call names: the instance itself, or the one at a path.
fn asked_for(shared: &Shared, args: &Args) -> mlua::Result<InstanceId> {
    match args.get(0) {
        LuaValue::String(path) => {
            let from = match args.get(1) {
                LuaValue::Table(env) => shared.running.script_in(env),
                _ => shared.running.current_script(),
            };
            at_path(&shared.model.borrow(), from, &path.to_string_lossy())
        }
        // An asset id names a module kept by the platform, which a game that runs by
        // itself cannot reach.
        LuaValue::Integer(_) | LuaValue::Number(_) => fail(
            "require by asset id is not available: put the ModuleScript in the place and \
             require the instance",
        ),
        other => match instance_of(other) {
            Some(id) => Ok(id),
            None => fail(INVALID_ARGUMENT),
        },
    }
}

/// The instance a path leads to from the script that asks.
fn at_path(model: &DataModel, from: Option<InstanceId>, path: &str) -> mlua::Result<InstanceId> {
    let lost = || {
        fail(format!(
            "error requiring module \"{path}\": could not resolve the path"
        ))
    };
    let up = |id: InstanceId| model.parent(id).ok().flatten();
    let (first, rest) = path.split_once('/').unwrap_or((path, ""));
    let start = match first {
        "." => from.and_then(up),
        ".." => from.and_then(up).and_then(up),
        "@self" => from,
        "@game" => Some(model.root()),
        _ => {
            return fail(format!(
                "error requiring module \"{path}\": a path begins with \"./\", \"../\", \
                 \"@self/\" or \"@game/\""
            ))
        }
    };
    let mut at = start;
    for part in rest.split('/').filter(|part| !part.is_empty()) {
        at = match (at, part) {
            (None, _) => break,
            (Some(at), ".") => Some(at),
            (Some(at), "..") => up(at),
            (Some(at), name) => model.find_first_child(at, name).ok().flatten(),
        };
    }
    match at {
        Some(id) => Ok(id),
        None => lost(),
    }
}

/// Starts a module's code. Its state is `Loading` until its thread ends, which may be at
/// once.
fn begin(lua: &Lua, shared: &Rc<Shared>, id: InstanceId) {
    let (name, source) = {
        let model = shared.model.borrow();
        (
            model.full_name(id).unwrap_or_default(),
            source_of(&model, id),
        )
    };
    let modules = &shared.modules;
    match shared.load(lua, &name, &source, Some(id), false) {
        Ok(thread) => {
            let address = thread.to_pointer() as usize;
            modules
                .all
                .borrow_mut()
                .insert(id, Module::Loading(Vec::new()));
            modules
                .threads
                .borrow_mut()
                .insert(address, (thread.clone(), id));
            shared.resume(&thread, Vec::new());
        }
        Err(error) => {
            shared.report(&error);
            modules
                .all
                .borrow_mut()
                .insert(id, Module::Failed(LOAD_ERROR));
        }
    }
}

/// Takes note of a thread the host resumed: if it is a module's and has ended, whoever
/// waits for the module is resumed.
pub(crate) fn thread_ran(shared: &Shared, thread: &Thread, returned: Option<MultiValue>) {
    let modules = &shared.modules;
    let address = thread.to_pointer() as usize;
    if thread.status() == ThreadStatus::Resumable
        || !modules.threads.borrow().contains_key(&address)
    {
        return;
    }
    let Some((_, id)) = modules.threads.borrow_mut().remove(&address) else {
        return;
    };
    let state = match returned.map(MultiValue::into_vec) {
        Some(mut values) => match (values.pop(), values.is_empty()) {
            (Some(value), true) => Module::Loaded(value),
            _ => Module::Failed(NOT_ONE_VALUE),
        },
        None => Module::Failed(LOAD_ERROR),
    };
    let answer = match &state {
        Module::Failed(message) => Err(*message),
        Module::Loaded(value) => Ok(value.clone()),
        Module::Loading(_) => return,
    };
    modules.needs.borrow_mut().retain(|_, needed| *needed != id);
    let before = modules.all.borrow_mut().insert(id, state);
    let Some(Module::Loading(waiting)) = before else {
        return;
    };
    for thread in waiting {
        let args = match &answer {
            Ok(value) => vec![LuaValue::Boolean(true), value.clone()],
            Err(message) => {
                let message = shared.text(message);
                vec![LuaValue::Boolean(false), message]
            }
        };
        shared.resume(&thread, args);
    }
}
