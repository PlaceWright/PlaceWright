//! `Debris`: instances destroyed after a while, whatever becomes of the script that
//! asked.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Value as LuaValue};
use placewright_core::InstanceId;

use crate::runtime::call::{cannot_cast, fail, instance_of, Args};
use crate::runtime::services::{nothing, Does, ServiceMethod};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::task::Task;
use crate::runtime::Shared;

const SERVICE: &str = "Debris";

pub(super) const METHODS: &[ServiceMethod] = &[
    (SERVICE, "AddItem", Does::Answers(add)),
    (SERVICE, "addItem", Does::Answers(add)),
    (SERVICE, "SetLegacyMaxItems", Does::Answers(legacy)),
];

/// Seconds an item lasts unless the script says otherwise.
const LIFETIME: f64 = 10.0;

/// The most items held unless the older `MaxItems` says otherwise. One more destroys the
/// oldest.
const MOST: i64 = 1000;

/// What is to be destroyed, oldest first. Each has a number of its own, since one
/// instance may be added twice.
#[derive(Default)]
pub(crate) struct DebrisState {
    items: RefCell<VecDeque<(u64, InstanceId)>>,
    last: Cell<u64>,
}

fn add(_: &Lua, shared: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let item = match args.get(1) {
        LuaValue::Nil => return nothing(),
        given => match instance_of(given) {
            Some(item) => item,
            None => return fail("Unable to cast value to Object"),
        },
    };
    let lifetime = match args.get(2) {
        LuaValue::Nil => LIFETIME,
        _ => args.cast_number(2)?,
    };
    let state = &shared.services.debris;
    let number = state.last.get() + 1;
    state.last.set(number);
    let oldest = {
        let most = {
            let model = shared.model.borrow();
            let whole = |id| model.read(id).whole("MaxItems", MOST);
            model.service(SERVICE).map_or(MOST, whole)
        };
        let mut items = state.items.borrow_mut();
        items.push_back((number, item));
        (items.len() > usize::try_from(most).unwrap_or(0))
            .then(|| items.pop_front())
            .flatten()
    };
    if let Some((_, oldest)) = oldest {
        let _ = shared.model.borrow_mut().destroy(oldest);
    }
    let task = Task::Host(Box::new(move |shared: &Rc<Shared>| {
        let found = {
            let mut items = shared.services.debris.items.borrow_mut();
            let at = items.iter().position(|(n, _)| *n == number);
            at.and_then(|at| items.remove(at))
        };
        if let Some((_, item)) = found {
            let _ = shared.model.borrow_mut().destroy(item);
            flush_if_immediate(shared);
        }
    }));
    shared.schedule(task, |scheduler, task| scheduler.delay(lifetime, task));
    nothing()
}

/// The older way to have a limit, which there always is.
fn legacy(_: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    match args.get(1) {
        LuaValue::Boolean(_) => nothing(),
        other => cannot_cast(other, "bool"),
    }
}
