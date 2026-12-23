//! More methods of every instance: copying, clearing, and looking up and down the tree.
//! With them the small service methods that act on instances alone: `Debris:AddItem`,
//! and what `RunService` says of the side a script runs on.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use placewright_core::constraint;
use placewright_core::{DataModel, InstanceId};

use crate::runtime::call::{fail, guard, or_fail, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::task::Task;
use crate::runtime::Shared;
use crate::values::from_lua;

/// The methods only some classes have.
pub(crate) const METHODS: [(&str, &str); 14] = [
    ("AddItem", "Debris"),
    ("addItem", "Debris"),
    ("IsClient", "RunService"),
    ("IsServer", "RunService"),
    ("IsStudio", "RunService"),
    ("IsRunning", "RunService"),
    ("IsEdit", "RunService"),
    ("IsRunMode", "RunService"),
    ("IsResimulating", "RunService"),
    ("GetConstraints", constraint::ATTACHMENT),
    ("GetAxis", constraint::ATTACHMENT),
    ("SetAxis", constraint::ATTACHMENT),
    ("GetSecondaryAxis", constraint::ATTACHMENT),
    ("SetSecondaryAxis", constraint::ATTACHMENT),
];

/// Seconds an item given to `Debris` lasts unless the script says otherwise.
const DEBRIS_LIFETIME: f64 = 10.0;

/// The most items `Debris` holds unless its older `MaxItems` says otherwise. One more
/// destroys the oldest.
const DEBRIS_LIMIT: i64 = 1000;

/// What `Debris` is to destroy, oldest first. Each has a number of its own, since one
/// instance may be added twice.
#[derive(Default)]
pub(crate) struct DebrisState {
    items: RefCell<VecDeque<(u64, InstanceId)>>,
    last: RefCell<u64>,
}

/// The instances above `id`, its parent first.
fn ancestors(model: &DataModel, id: InstanceId) -> impl Iterator<Item = InstanceId> + '_ {
    let above = |id: InstanceId| model.parent(id).ok().flatten();
    std::iter::successors(above(id), move |id| above(*id))
}

fn clone(shared: &Shared, id: InstanceId) -> mlua::Result<Option<InstanceId>> {
    let mut model = shared.model.borrow_mut();
    let class = or_fail(model.class_name(id))?;
    let classes = model.class_db().clone();
    let is_service = classes.class(&class).is_some_and(|c| c.tags().service);
    if id == model.root() || is_service {
        return fail(format!("{class} cannot be cloned"));
    }
    or_fail(model.clone_archivable(id))
}

fn add_debris(shared: &Rc<Shared>, args: &Args) -> mlua::Result<()> {
    let Some(item) = args.optional_instance(1)? else {
        return args.bad(1, "Instance");
    };
    let lifetime = args.number_or(2, DEBRIS_LIFETIME)?;
    let state = &shared.debris;
    let number = {
        let mut last = state.last.borrow_mut();
        *last += 1;
        *last
    };
    let oldest = {
        let limit = {
            let model = shared.model.borrow();
            let whole = |id| model.read(id).whole("MaxItems", DEBRIS_LIMIT);
            model.service("Debris").map_or(DEBRIS_LIMIT, whole)
        };
        let mut items = state.items.borrow_mut();
        items.push_back((number, item));
        (items.len() > usize::try_from(limit).unwrap_or(0))
            .then(|| items.pop_front())
            .flatten()
    };
    if let Some((_, oldest)) = oldest {
        let _ = shared.model.borrow_mut().destroy(oldest);
    }
    let task = Task::Host(Box::new(move |shared: &Rc<Shared>| {
        let found = {
            let mut items = shared.debris.items.borrow_mut();
            let at = items.iter().position(|(n, _)| *n == number);
            at.and_then(|at| items.remove(at))
        };
        if let Some((_, item)) = found {
            let _ = shared.model.borrow_mut().destroy(item);
            flush_if_immediate(shared);
        }
    }));
    shared.schedule(task, |scheduler, task| scheduler.delay(lifetime, task));
    Ok(())
}

/// Whether this runtime plays a game for a player at this machine.
fn has_local_player(shared: &Shared) -> bool {
    let model = shared.model.borrow();
    let players = model.service("Players");
    players.is_some_and(|players| model.read(players).instance("LocalPlayer").is_some())
}

/// Adds the methods to the method table the glue wraps.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let changes =
        |name: &'static str, change: fn(&Rc<Shared>, InstanceId, &Args) -> mlua::Result<()>| {
            let s = shared.clone();
            let function = guard(lua, name, move |_, args| {
                change(&s, args.this()?, &args)?;
                flush_if_immediate(&s);
                Ok(())
            })?;
            methods.raw_set(name, function)
        };
    changes("ClearAllChildren", |s, id, _| {
        let mut model = s.model.borrow_mut();
        for child in or_fail(model.children(id))? {
            or_fail(model.destroy(child))?;
        }
        Ok(())
    })?;
    changes("AddItem", |s, _, args| add_debris(s, args))?;
    changes("addItem", |s, _, args| add_debris(s, args))?;

    // The older way to an attachment's axes.
    for (name, property) in [("SetAxis", "Axis"), ("SetSecondaryAxis", "SecondaryAxis")] {
        let s = shared.clone();
        let function = guard(lua, name, move |_, args| {
            let id = args.this()?;
            let axis = from_lua(args.get(1)).or_else(|_| args.bad(1, "Vector3"))?;
            or_fail(s.model.borrow_mut().set(id, property, axis))?;
            flush_if_immediate(&s);
            Ok(())
        })?;
        methods.raw_set(name, function)?;
    }
    for (name, property) in [("GetAxis", "Axis"), ("GetSecondaryAxis", "SecondaryAxis")] {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            let axis = or_fail(s.model.borrow().get(args.this()?, property))?;
            s.to_lua(lua, &axis)
        })?;
        methods.raw_set(name, function)?;
    }
    let s = shared.clone();
    let function = guard(lua, "GetConstraints", move |lua, args| {
        let found = constraint::constraints_of(&s.model.borrow(), args.this()?);
        let table = lua.create_table_with_capacity(found.len(), 0)?;
        for id in found {
            table.raw_push(s.instance(lua, id)?)?;
        }
        Ok(table)
    })?;
    methods.raw_set("GetConstraints", function)?;

    type Find = fn(&Shared, InstanceId, &Args) -> mlua::Result<Option<InstanceId>>;
    let finds: [(&'static str, Find); 5] = [
        ("Clone", |s, id, _| clone(s, id)),
        ("FindFirstAncestor", |s, id, args| {
            let name = args.string(1)?;
            let model = s.model.borrow();
            let found = ancestors(&model, id)
                .find(|above| model.name(*above).is_ok_and(|found| *found == *name));
            Ok(found)
        }),
        ("FindFirstAncestorOfClass", |s, id, args| {
            let class = args.string(1)?;
            let model = s.model.borrow();
            let found = ancestors(&model, id)
                .find(|above| model.class_name(*above).is_ok_and(|found| *found == *class));
            Ok(found)
        }),
        ("FindFirstAncestorWhichIsA", |s, id, args| {
            let class = args.string(1)?;
            let model = s.model.borrow();
            let found = ancestors(&model, id).find(|above| model.is_a(*above, &class) == Ok(true));
            Ok(found)
        }),
        ("FindFirstChildWhichIsA", |s, id, args| {
            let class = args.string(1)?;
            let model = s.model.borrow();
            let among = if matches!(args.get(2), LuaValue::Boolean(true)) {
                or_fail(model.descendants(id))?
            } else {
                or_fail(model.children(id))?
            };
            let is = |child: &InstanceId| model.is_a(*child, &class) == Ok(true);
            Ok(among.into_iter().find(is))
        }),
    ];
    for (name, find) in finds {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            match find(&s, args.this()?, &args)? {
                Some(found) => s.instance(lua, found),
                None => Ok(LuaValue::Nil),
            }
        })?;
        methods.raw_set(name, function)?;
    }

    type Ask = fn(&Shared, InstanceId, &Args) -> mlua::Result<bool>;
    let asks: [(&'static str, Ask); 8] = [
        ("IsAncestorOf", |s, id, args| {
            match args.optional_instance(1)? {
                Some(below) => or_fail(s.model.borrow().is_descendant_of(below, id)),
                None => Ok(false),
            }
        }),
        // A runtime that plays a whole game by itself is both sides of it.
        ("IsServer", |s, _, _| Ok(!s.players.borrow().follows())),
        ("IsClient", |s, _, _| {
            Ok(s.players.borrow().follows() || has_local_player(s))
        }),
        ("IsStudio", |_, _, _| Ok(false)),
        ("IsRunning", |_, _, _| Ok(true)),
        ("IsEdit", |_, _, _| Ok(false)),
        ("IsRunMode", |_, _, _| Ok(false)),
        ("IsResimulating", |_, _, _| Ok(false)),
    ];
    for (name, ask) in asks {
        let s = shared.clone();
        let function = guard(lua, name, move |_, args| ask(&s, args.this()?, &args))?;
        methods.raw_set(name, function)?;
    }
    Ok(())
}
