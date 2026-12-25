//! Layouts in an order of a script's own, and the canvas of a `ScrollingFrame`.

use std::cell::RefCell;

use mlua::{Function, Lua, MultiValue, Value as LuaValue};
use placewright_core::{InstanceId, Value};

use super::{nothing, one, Methods};
use crate::runtime::call::{cannot_cast, Args};
use crate::runtime::running::RunId;
use crate::runtime::Shared;

pub(super) const METHODS: Methods = (
    "UIGridStyleLayout",
    &[("SetCustomSortFunction", set_function)],
);
pub(super) const SCROLL_METHODS: Methods = (
    "ScrollingFrame",
    &[
        ("GetScrollVelocity", velocity),
        ("ResetScrollVelocity", rest),
    ],
);

/// The number of `SortOrder.Custom`.
const CUSTOM: u32 = 1;

/// The function a script sorts a layout's objects with, and those it last sorted.
struct Sorter {
    layout: InstanceId,
    function: Function,
    run: Option<RunId>,
    sorted: Option<Vec<InstanceId>>,
}

#[derive(Default)]
pub(crate) struct LayoutState {
    sorters: RefCell<Vec<Sorter>>,
}

fn set_function(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let function = match args.get(1) {
        LuaValue::Function(function) => Some(function.clone()),
        LuaValue::Nil => None,
        other => return cannot_cast(other, "Function"),
    };
    let mut sorters = s.layouts.sorters.borrow_mut();
    sorters.retain(|sorter| sorter.layout != id);
    if let Some(function) = function {
        let run = s.running.of_function(&function);
        sorters.push(Sorter {
            layout: id,
            function,
            run,
            sorted: None,
        });
    }
    nothing()
}

/// Has scripts put the objects of their layouts in order again where some came or went,
/// or, for the layout `again`, in any case.
pub(super) fn sort(s: &Shared, again: Option<InstanceId>) {
    let mut due = Vec::new();
    {
        // One that sorts has a script run, which may come here.
        let Ok(mut sorters) = s.layouts.sorters.try_borrow_mut() else {
            return;
        };
        if sorters.is_empty() {
            return;
        }
        let model = s.model.borrow();
        sorters.retain(|sorter| {
            model.is_destroyed(sorter.layout) == Ok(false)
                && !sorter.run.is_some_and(|run| s.is_stopped(run))
        });
        for sorter in sorters.iter_mut() {
            if model.read(sorter.layout).item("SortOrder", 0) != CUSTOM {
                continue;
            }
            let Some(parent) = model.parent(sorter.layout).ok().flatten() else {
                continue;
            };
            let mut objects = model.children(parent).unwrap_or_default();
            objects.retain(|child| model.is_a(*child, "GuiObject") == Ok(true));
            if again == Some(sorter.layout) || sorter.sorted.as_ref() != Some(&objects) {
                sorter.sorted = Some(objects.clone());
                due.push((sorter.layout, sorter.function.clone(), sorter.run, objects));
            }
        }
    }
    for (layout, function, run, objects) in due {
        let mut order: Vec<InstanceId> = Vec::with_capacity(objects.len());
        for object in objects {
            // After all it does not come before.
            let (mut from, mut to) = (0, order.len());
            while from < to {
                let middle = (from + to) / 2;
                let two = [object, order[middle]].map(|id| Value::Instance(Some(id)));
                let first = s.ask_of_run(run, &function, &two);
                let first = first.and_then(|given| given.into_iter().next());
                match first {
                    None | Some(LuaValue::Nil | LuaValue::Boolean(false)) => from = middle + 1,
                    Some(_) => to = middle,
                }
            }
            order.insert(from, object);
        }
        s.gui.gui.borrow_mut().set_order(layout, order);
    }
}

fn velocity(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let speed = s.gui.gui.borrow().scroll_velocity(id);
    one(lua, s, &Value::Vector2(speed))
}

fn rest(_: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    s.gui.gui.borrow_mut().rest_scroll(id);
    nothing()
}
