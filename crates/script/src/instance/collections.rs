//! `CollectionService:CreateCollection`: groups of instances that follow a selector. What a
//! collection does is in `collection.luau`; here is what it asks of the tree, and when it
//! is told to look again.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use mlua::{AnyUserData, Function, Lua, Table, UserData, UserDataFields, UserDataMethods};
use placewright_core::DataModel;

use crate::instance::selector::{is_property_somewhere, Selector};
use crate::instance::{instances, signal_named, SERVICE_SIGNALS};
use crate::runtime::call::{fail, guard};
use crate::runtime::signal::SignalRef;
use crate::runtime::Shared;
use crate::values::glue_meta;

/// A collection as a script holds it. The glue keeps what is in it.
pub(crate) struct CollectionRef;

impl UserData for CollectionRef {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        glue_meta(
            fields,
            "collection",
            "Collection",
            &["__index", "__newindex"],
        );
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method("__tostring", |_, _, ()| Ok("Collection"));
    }
}

pub(crate) fn is_collection(data: &AnyUserData) -> bool {
    data.is::<CollectionRef>()
}

/// When the collections last looked at the tree.
#[derive(Default)]
pub(crate) struct CollectionState {
    /// The glue's function that brings every collection up to date.
    update: OnceCell<Function>,
    /// How many collections there are, and how many follow where parts are.
    alive: Cell<usize>,
    follow_motion: Cell<usize>,
    /// The revision of the tree and the step they saw.
    seen: Cell<(u64, u64)>,
    updating: Cell<bool>,
}

fn now(shared: &Shared) -> (u64, u64) {
    let step = match shared.collections.follow_motion.get() {
        0 => 0,
        _ => shared.scheduler.borrow().step_count(),
    };
    (shared.model.borrow().revision(), step)
}

/// Brings the collections up to date with the tree, if it changed since they last looked.
pub(crate) fn update(shared: &Shared) {
    let state = &shared.collections;
    if state.alive.get() == 0 || state.updating.get() || state.seen.get() == now(shared) {
        return;
    }
    let (Some(update), Some(lua)) = (state.update.get(), shared.lua.try_upgrade()) else {
        return;
    };
    state.updating.set(true);
    state.seen.set(now(shared));
    shared.call_in_thread(&lua, update, &[]);
    state.updating.set(false);
}

/// Takes the function the glue made.
pub(crate) fn set_update(shared: &Shared, update: Function) {
    let _ = shared.collections.update.set(update);
}

/// Whether any class has an event of the name.
fn is_event_somewhere(name: &str) -> bool {
    let of_every = [
        "Changed",
        "ChildAdded",
        "ChildRemoved",
        "DescendantAdded",
        "DescendantRemoving",
        "AncestryChanged",
        "Destroying",
    ];
    let mut all = SERVICE_SIGNALS.iter().chain(crate::interface::gui::SIGNALS);
    of_every.contains(&name) || all.any(|(_, names)| names.contains(&name))
}

/// Adds what the glue asks of the tree for its collections.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    // `query(selector, root)`: what it matches now.
    let s = shared.clone();
    raw.raw_set(
        "query",
        guard(lua, "CreateCollection", move |lua, args| {
            let selector = Selector::parse(&args.string(0)?).or_else(fail)?;
            let Some(root) = args.optional_instance(1)? else {
                return args.bad(1, "Instance");
            };
            let found = {
                let model = s.model.borrow();
                let alive = model.is_destroyed(root) == Ok(false);
                alive.then(|| selector.find(&model, root))
            };
            instances(lua, &s, &found.unwrap_or_default())
        })?,
    )?;
    // `collection(selector, by)`: a new one, or the end of one, for `by` of 1 or -1.
    let s = shared.clone();
    raw.raw_set(
        "collection",
        guard(lua, "CreateCollection", move |_, args| {
            let follows = Selector::parse(&args.string(0)?)
                .or_else(fail)?
                .follows_motion();
            let state = &s.collections;
            let count = |cell: &Cell<usize>| match args.number(1) {
                Ok(by) if by < 0.0 => cell.set(cell.get().saturating_sub(1)),
                _ => cell.set(cell.get() + 1),
            };
            count(&state.alive);
            if follows {
                count(&state.follow_motion);
            }
            Ok(())
        })?,
    )?;
    // Whether the script a function is of still runs.
    let s = shared.clone();
    raw.raw_set(
        "is_live",
        lua.create_function(move |_, function: Function| {
            let run = s.running.of_function(&function);
            Ok(!run.is_some_and(|run| s.is_stopped(run)))
        })?,
    )?;
    raw.raw_set(
        "new_collection",
        lua.create_function(|lua, ()| lua.create_userdata(CollectionRef))?,
    )?;
    raw.raw_set(
        "is_event",
        lua.create_function(|_, name: String| Ok(is_event_somewhere(&name)))?,
    )?;
    let s = shared.clone();
    raw.raw_set(
        "is_property",
        lua.create_function(move |_, name: String| {
            let model: &DataModel = &s.model.borrow();
            Ok(is_property_somewhere(model, &name))
        })?,
    )?;
    // The instance's event of a name, or nil if it has none.
    let s = shared.clone();
    raw.raw_set(
        "event_of",
        guard(lua, "event_of", move |lua, args| {
            let id = args.this()?;
            let signal = signal_named(&s.model.borrow(), id, &args.string(1)?);
            let signal = signal.map(|signal| lua.create_userdata(SignalRef { id, signal }));
            signal.transpose()
        })?,
    )
}
