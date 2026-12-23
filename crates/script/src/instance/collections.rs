//! `CollectionService:CreateCollection`: groups of instances that follow a selector. What a
//! collection does is in `collection.luau`; here is what it asks of the tree, and when it
//! is told to look again.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use mlua::{AnyUserData, Function, Lua, Table, UserData, UserDataFields, UserDataMethods};
use placewright_core::datamodel::{is_motion, Follower};
use placewright_core::{DataModel, InstanceId, TreeChange};

use crate::instance::selector::{is_property_somewhere, Reach, Selector};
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

/// What a collection has yet to look at again.
enum Due {
    /// These instances, in the order they changed. Some may be here twice.
    Some(Vec<InstanceId>),
    /// Everything under its root.
    All,
}

/// What one collection follows.
struct Followed {
    selector: Selector,
    reach: Reach,
    root: InstanceId,
    due: Due,
}

/// More instances than this to look at again are as well looked for afresh.
const MANY: usize = 4096;

impl Followed {
    /// Adds what a change makes it look at again.
    fn changed(&mut self, model: &DataModel, change: &TreeChange) {
        let (id, left) = match change {
            // Where a part is and how it moves is looked at in each step.
            TreeChange::Property { property, .. } if is_motion(property) => return,
            TreeChange::Property { id, .. } => (*id, None),
            TreeChange::Parent { id, from } => (*id, Some(*from)),
        };
        let Due::Some(due) = &mut self.due else {
            return;
        };
        if self.reach >= Reach::Everything || due.len() > MANY {
            self.due = Due::All;
            return;
        }
        due.push(id);
        if left.is_some() || self.reach >= Reach::Below {
            due.extend(model.descendants(id).unwrap_or_default());
        }
        if self.reach >= Reach::Around {
            let above = |id: &InstanceId| model.parent(*id).ok().flatten();
            let now = std::iter::successors(above(&id), above);
            let before = std::iter::successors(left.flatten(), above);
            due.extend(now.chain(before));
        }
    }

    /// The instances to look at again that it matches now, and those it does not. With
    /// `true` it was all of them: whatever is in neither list is not matched.
    fn look(&mut self, model: &DataModel) -> (Vec<InstanceId>, Vec<InstanceId>, bool) {
        match std::mem::replace(&mut self.due, Due::Some(Vec::new())) {
            Due::All => (self.selector.find_any(model, self.root), Vec::new(), true),
            Due::Some(due) => {
                let matches = |id: &InstanceId| self.selector.matches(model, self.root, *id);
                let mut seen = BTreeSet::new();
                let each = due.into_iter().filter(|id| seen.insert(*id));
                let (found, lost) = each.partition(matches);
                (found, lost, false)
            }
        }
    }
}

/// The collections there are, and what each has yet to look at.
#[derive(Default)]
pub(crate) struct CollectionState {
    /// The glue's function that brings every collection up to date.
    update: OnceCell<Function>,
    followed: RefCell<BTreeMap<i64, Followed>>,
    /// The tree's journal for them, while there are any.
    journal: Cell<Option<Follower>>,
    made: Cell<i64>,
    /// The step the ones that follow where parts are last looked in.
    seen: Cell<u64>,
    updating: Cell<bool>,
}

/// Takes what changed in the tree since this was last called to each collection. Returns
/// whether any has something to look at.
fn take_changes(shared: &Shared) -> bool {
    let state = &shared.collections;
    let mut all = state.followed.borrow_mut();
    let model = shared.model.borrow();
    match state
        .journal
        .get()
        .map(|journal| model.changes_for(journal))
    {
        Some(Some(changes)) => {
            for change in &changes {
                all.values_mut().for_each(|one| one.changed(&model, change));
            }
        }
        // They fell too far behind.
        Some(None) => {
            all.values_mut().for_each(|one| one.due = Due::All);
            state.journal.set(Some(model.follow()));
        }
        None => {}
    }
    let step = shared.scheduler.borrow().step_count();
    if state.seen.replace(step) != step {
        let moving = all.values_mut().filter(|one| one.reach == Reach::Anywhere);
        moving.for_each(|one| one.due = Due::All);
    }
    all.values().any(|one| match &one.due {
        Due::Some(due) => !due.is_empty(),
        Due::All => true,
    })
}

/// Brings the collections up to date with the tree, if it changed since they last looked.
pub(crate) fn update(shared: &Shared) {
    let state = &shared.collections;
    if state.updating.get() || state.followed.borrow().is_empty() || !take_changes(shared) {
        return;
    }
    let (Some(update), Some(lua)) = (state.update.get(), shared.lua.try_upgrade()) else {
        return;
    };
    state.updating.set(true);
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
    // `follow(selector, root)`: a number for a new collection.
    let s = shared.clone();
    raw.raw_set(
        "follow",
        guard(lua, "CreateCollection", move |_, args| {
            let selector = Selector::parse(&args.string(0)?).or_else(fail)?;
            let Some(root) = args.optional_instance(1)? else {
                return args.bad(1, "Instance");
            };
            let state = &s.collections;
            let number = state.made.get() + 1;
            state.made.set(number);
            if state.journal.get().is_none() {
                state.journal.set(Some(s.model.borrow().follow()));
            }
            let followed = Followed {
                reach: selector.reach(),
                selector,
                root,
                due: Due::Some(Vec::new()),
            };
            state.followed.borrow_mut().insert(number, followed);
            Ok(number)
        })?,
    )?;
    // `unfollow(number)`: the end of one.
    let s = shared.clone();
    raw.raw_set(
        "unfollow",
        lua.create_function(move |_, number: i64| {
            let mut all = s.collections.followed.borrow_mut();
            all.remove(&number);
            if all.is_empty() {
                if let Some(journal) = s.collections.journal.take() {
                    s.model.borrow().unfollow(journal);
                }
            }
            Ok(())
        })?,
    )?;
    // `look(number)`: what changed of what it matches, or nil if nothing did: those it
    // matches of the instances that changed, those it does not, and whether the first
    // are all there are.
    let s = shared.clone();
    raw.raw_set(
        "look",
        guard(lua, "CreateCollection", move |lua, args| {
            take_changes(&s);
            let looked = {
                let mut all = s.collections.followed.borrow_mut();
                let one = all.get_mut(&(args.number(0)? as i64));
                one.map(|one| one.look(&s.model.borrow()))
            };
            let (found, lost, all) = looked.unwrap_or_default();
            Ok((instances(lua, &s, &found)?, instances(lua, &s, &lost)?, all))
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
