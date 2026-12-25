//! The methods of the services and of the objects they give, each of one class. Two
//! classes may have a method of the same name; which one runs is told by what it was
//! called on.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{guard, not_its_method, or_fail, share_method, Args};
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::Shared;

/// A method that answers at once.
pub(crate) type Answers = fn(&Lua, &Rc<Shared>, InstanceId, &Args) -> mlua::Result<MultiValue>;

/// A method that yields the thread it is given. It must see to it that [`settle`] is
/// called for the thread, unless it fails.
pub(crate) type Waits = fn(&Lua, &Rc<Shared>, InstanceId, &Args, Thread) -> mlua::Result<()>;

/// What a method does.
#[derive(Clone, Copy)]
pub(crate) enum Does {
    Answers(Answers),
    Waits(Waits),
}

/// A class, the name of a method of it and what the method does.
pub(crate) type ServiceMethod = (&'static str, &'static str, Does);

/// The classes that have each method registered here.
#[derive(Default)]
pub(crate) struct ServiceMethods(RefCell<HashMap<&'static str, Vec<&'static str>>>);

impl ServiceMethods {
    /// Whether the instance has the method, or `None` if none of the classes here has
    /// one of the name.
    pub(crate) fn has(&self, model: &DataModel, id: InstanceId, method: &str) -> Option<bool> {
        let classes = self.0.borrow();
        let classes = classes.get(method)?;
        Some(is_any(model, id, classes))
    }
}

fn is_any(model: &DataModel, id: InstanceId, classes: &[&str]) -> bool {
    classes
        .iter()
        .any(|class| model.is_a(id, class) == Ok(true))
}

/// Adds the methods to the tables the glue wraps.
pub(crate) fn register(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    lists: &[&[ServiceMethod]],
) -> mlua::Result<()> {
    let mut by_name: HashMap<&'static str, Vec<(&'static str, Does)>> = HashMap::new();
    for &(class, name, does) in lists.iter().copied().flatten() {
        by_name.entry(name).or_default().push((class, does));
    }
    let answering: Table = raw.raw_get("methods")?;
    let waiting: Table = raw.raw_get("yielding")?;
    for (name, bodies) in by_name {
        let classes: Vec<&'static str> = bodies.iter().map(|(class, _)| *class).collect();
        let waits = matches!(bodies.first(), Some((_, Does::Waits(_))));
        let s = Rc::clone(shared);
        let function = guard(lua, name, move |lua, args| {
            let id = args.this()?;
            let does = {
                let model = s.model.borrow();
                bodies
                    .iter()
                    .find(|(class, _)| model.is_a(id, class) == Ok(true))
                    .map(|(_, does)| *does)
            };
            match does {
                Some(Does::Answers(method)) => method(lua, &s, id, &args),
                Some(Does::Waits(method)) => {
                    method(lua, &s, id, &args, lua.current_thread())?;
                    Ok(MultiValue::new())
                }
                None => not_its_method(name),
            }
        })?;
        let table = if waits { &waiting } else { &answering };
        share_method(lua, shared, table, name, classes.clone(), function)?;
        let mut known = shared.service_methods.0.borrow_mut();
        known.entry(name).or_default().extend(classes);
    }
    Ok(())
}

/// Nothing, as a method gives it.
pub(crate) fn nothing() -> mlua::Result<MultiValue> {
    Ok(MultiValue::new())
}

/// One value, as a method gives it.
pub(crate) fn one(lua: &Lua, value: impl mlua::IntoLua) -> mlua::Result<MultiValue> {
    value.into_lua(lua)?.into_lua_multi(lua)
}

/// Resumes a thread that waits in a method at the next resumption point: with the
/// results, or with an error raised where the script called the method.
pub(crate) fn settle(
    shared: &Shared,
    lua: &Lua,
    thread: Thread,
    outcome: mlua::Result<Vec<LuaValue>>,
) {
    let args = match outcome {
        Ok(mut values) => {
            values.insert(0, LuaValue::Boolean(true));
            values
        }
        Err(error) => {
            let message = crate::runtime::call::error_message(&error);
            let message = match message.split_once("\nstack traceback:\n") {
                Some((message, _)) => message,
                None => &message,
            };
            match lua.create_string(message) {
                Ok(message) => vec![LuaValue::Boolean(false), LuaValue::String(message)],
                Err(error) => return shared.report(&error),
            }
        }
    };
    let task = Task::Thread {
        thread,
        args,
        resume: ResumeWith::Args,
    };
    shared.schedule(task, |scheduler, task| scheduler.defer(task));
}

/// How many loose instances there are before they are first looked through.
const FIRST_SWEEP: usize = 256;

/// The instances handed to scripts outside the tree, such as the key info of a data
/// store. Each is freed once no script holds it.
#[derive(Default)]
pub(crate) struct Loose {
    ids: RefCell<Vec<InstanceId>>,
    sweep_at: std::cell::Cell<usize>,
}

/// Makes an instance outside the tree that is freed once no script holds it, with
/// values for its properties, which scripts may not be able to write.
pub(crate) fn make_loose(
    shared: &Shared,
    class: &str,
    properties: impl IntoIterator<Item = (&'static str, Value)>,
) -> mlua::Result<InstanceId> {
    let mut model = shared.model.borrow_mut();
    let id = or_fail(model.create_unchecked(class))?;
    for (name, value) in properties {
        or_fail(model.set_unchecked(id, name, value))?;
    }
    shared.loose.ids.borrow_mut().push(id);
    Ok(id)
}

/// Takes instances the engine made outside the tree and has no more use for. Each is freed
/// once no script holds it.
pub(crate) fn loosen(shared: &Shared, made: Vec<InstanceId>) {
    shared.loose.ids.borrow_mut().extend(made);
}

/// Frees the loose instances no script holds. Looks through them each time they have
/// doubled. Called between steps, when no host function is making one.
pub(crate) fn sweep(shared: &Shared) {
    let loose = &shared.loose;
    let mut ids = loose.ids.borrow_mut();
    if ids.len() < loose.sweep_at.get().max(FIRST_SWEEP) {
        return;
    }
    let mut model = shared.model.borrow_mut();
    ids.retain(|&id| {
        if model.parent(id) != Ok(None) || shared.is_held(id) {
            return model.contains(id);
        }
        // One with children is left to them.
        model
            .children(id)
            .is_ok_and(|children| !children.is_empty())
            || model.destroy(id).and_then(|()| model.release(id)).is_err()
    });
    loose.sweep_at.set(ids.len() * 2);
}
