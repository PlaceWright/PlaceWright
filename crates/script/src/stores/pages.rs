//! The pages a listing gives: an instance that holds one page at a time and asks the
//! store for the next when it is told to go on.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use crate::runtime::call::{fail, or_fail, Args};
use crate::runtime::services::{make_loose, one, settle, Does, ServiceMethod};
use crate::runtime::Shared;

const PAGES: &str = "Pages";

pub(super) const METHODS: &[ServiceMethod] = &[
    (PAGES, "GetCurrentPage", Does::Answers(current)),
    (PAGES, "AdvanceToNextPageAsync", Does::Waits(advance)),
];

/// Asks for a page and shows it in the pages it is given, then resumes the thread.
type Next = Rc<dyn Fn(&Rc<Shared>, Thread, Target) -> mlua::Result<()>>;

/// Where a page that arrives goes: to new pages of a class, which the call that asked
/// returns, or to those a script holds.
#[derive(Clone, Copy)]
pub(super) enum Target {
    New(&'static str),
    Held(InstanceId),
}

/// What pages show, attached to them.
#[derive(Default)]
struct Shown {
    items: RefCell<Option<Table>>,
    next: RefCell<Option<Next>>,
}

/// One page as it arrived.
pub(super) struct Page {
    pub(super) items: Table,
    /// Where the next page starts, for the pages that say. Empty after the last.
    pub(super) cursor: String,
    pub(super) next: Option<Next>,
}

/// Puts a page where it goes and resumes the thread that asked for it.
pub(super) fn show(
    shared: &Rc<Shared>,
    lua: &Lua,
    thread: Thread,
    target: Target,
    page: mlua::Result<Page>,
) {
    let shown = page.and_then(|page| {
        let finished = page.next.is_none();
        let id = match target {
            Target::New(class) => make_loose(shared, class, [])?,
            Target::Held(id) => id,
        };
        let mut model = shared.model.borrow_mut();
        or_fail(model.set_unchecked(id, "IsFinished", Value::Bool(finished)))?;
        let has_cursor = model
            .class_db()
            .property(&or_fail(model.class_name(id))?, "Cursor")
            .is_some();
        if has_cursor {
            or_fail(model.set_unchecked(id, "Cursor", Value::string(page.cursor)))?;
        }
        let kept = or_fail(model.attached::<Shown>(id))?;
        *kept.items.borrow_mut() = Some(page.items);
        *kept.next.borrow_mut() = page.next;
        drop(model);
        match target {
            Target::New(_) => Ok(vec![shared.instance(lua, id)?]),
            Target::Held(_) => Ok(Vec::new()),
        }
    });
    settle(shared, lua, thread, shown);
}

fn current(lua: &Lua, shared: &Rc<Shared>, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let shown = or_fail(shared.model.borrow().attached::<Shown>(id))?;
    // A copy, so what a script does to its page does not change the next one's.
    let copy = lua.create_table()?;
    if let Some(items) = &*shown.items.borrow() {
        for item in items.sequence_values::<LuaValue>() {
            copy.raw_push(item?)?;
        }
    }
    one(lua, copy)
}

fn advance(
    _: &Lua,
    shared: &Rc<Shared>,
    id: InstanceId,
    _: &Args,
    thread: Thread,
) -> mlua::Result<()> {
    let shown = or_fail(shared.model.borrow().attached::<Shown>(id))?;
    let next = shown.next.borrow().clone();
    match next {
        Some(next) => next(shared, thread, Target::Held(id)),
        None => fail("No pages to advance to."),
    }
}
