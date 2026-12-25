//! `UIDragDetector`: the functions scripts give it to have their say on a drag.
//!
//! The function of a detector whose `DragStyle` is `Scriptable` says where the object
//! goes. Then the constraint functions have their say, each given what the one before it
//! made of the motion: the one with the greatest priority last, and of two with the same
//! the later one first.

use std::cell::{Cell, RefCell};

use mlua::{Function, Lua, MultiValue, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_gui::Proposal;

use super::{nothing, one, Methods};
use crate::runtime::call::{cannot_cast, missing, Args};
use crate::runtime::running::RunId;
use crate::runtime::signal::ConnectionRef;
use crate::runtime::Shared;
use crate::values::from_lua;

const CLASS: &str = "UIDragDetector";

pub(super) const METHODS: Methods = (
    CLASS,
    &[
        ("AddConstraintFunction", add_constraint),
        ("SetDragStyleFunction", set_style),
        ("GetReferencePosition", reference_position),
        ("GetReferenceRotation", reference_rotation),
    ],
);

/// The number of `UIDragDetectorDragStyle.Scriptable`.
const SCRIPTABLE: u32 = 3;

struct Say {
    detector: InstanceId,
    function: Function,
    run: Option<RunId>,
}

struct Constraint {
    id: u64,
    priority: i64,
    say: Say,
}

#[derive(Default)]
pub(crate) struct DragState {
    /// In the order they are called.
    constraints: RefCell<Vec<Constraint>>,
    styles: RefCell<Vec<Say>>,
    last: Cell<u64>,
}

fn function(args: &Args, n: usize) -> mlua::Result<Function> {
    match args.get(n) {
        LuaValue::Function(function) => Ok(function.clone()),
        LuaValue::Nil => missing(n),
        given => cannot_cast(given, "Function"),
    }
}

fn add_constraint(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let priority = args.cast_number(1)? as i64;
    let function = function(args, 2)?;
    let state = &s.drags;
    let own = state.last.get() + 1;
    state.last.set(own);
    let run = s.running.of_function(&function);
    {
        let mut all = state.constraints.borrow_mut();
        let at = all.partition_point(|other| other.priority < priority);
        let say = Say {
            detector: id,
            function,
            run,
        };
        let constraint = Constraint {
            id: own,
            priority,
            say,
        };
        all.insert(at, constraint);
    }
    s.gui.gui.borrow_mut().set_scripted_drag(id, true);
    let connection = lua.create_userdata(ConnectionRef::Drag(own))?;
    Ok(MultiValue::from_iter([LuaValue::UserData(connection)]))
}

pub(crate) fn is_bound(s: &Shared, id: u64) -> bool {
    s.drags.constraints.borrow().iter().any(|c| c.id == id)
}

pub(crate) fn unbind(s: &Shared, id: u64) {
    s.drags.constraints.borrow_mut().retain(|c| c.id != id);
}

fn set_style(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let function = function(args, 1)?;
    let run = s.running.of_function(&function);
    let mut styles = s.drags.styles.borrow_mut();
    styles.retain(|say| say.detector != id);
    styles.push(Say {
        detector: id,
        function,
        run,
    });
    nothing()
}

/// What a motion has come to, and how the last function that said so measures it.
struct Motion {
    proposal: Proposal,
    relative: Option<bool>,
    space: Option<u32>,
}

impl Motion {
    /// Takes what a function returned: a position, a rotation, and the relativity and
    /// the space of both. Each that is not given stays. Says whether there was a position.
    fn take(&mut self, given: &[LuaValue]) -> bool {
        let mut moved = false;
        for value in given.iter().filter_map(|value| from_lua(value).ok()) {
            match value {
                Value::UDim2(to) => {
                    self.proposal.position = to;
                    moved = true;
                }
                Value::Number(to) => self.proposal.rotation = to as f32,
                Value::Enum(item) => match &*item.enum_name {
                    "UIDragDetectorDragRelativity" => self.relative = Some(item.value == 1),
                    "UIDragDetectorDragSpace" => self.space = Some(item.value),
                    _ => {}
                },
                _ => {}
            }
        }
        moved
    }
}

/// Lets scripts have their say on the motion that waits for it, and makes it.
pub(super) fn settle(s: &Shared) {
    let proposals = match s.gui.gui.try_borrow_mut() {
        Ok(mut gui) => gui.take_proposals(),
        Err(_) => return,
    };
    if proposals.is_empty() {
        return;
    }
    let going = |say: &Say| {
        !say.run.is_some_and(|run| s.is_stopped(run))
            && s.model.borrow().is_destroyed(say.detector) == Ok(false)
    };
    s.drags.constraints.borrow_mut().retain(|c| going(&c.say));
    s.drags.styles.borrow_mut().retain(going);
    for proposal in proposals {
        make(s, proposal);
    }
}

fn make(s: &Shared, proposal: Proposal) {
    let detector = proposal.detector;
    let of = |say: &Say| (say.detector == detector).then(|| (say.function.clone(), say.run));
    let style = s.model.borrow().read(detector).item("DragStyle", 0);
    let mut motion = Motion {
        proposal,
        relative: None,
        space: None,
    };
    if style == SCRIPTABLE {
        let own = s.drags.styles.borrow().iter().find_map(of);
        let Some((function, run)) = own else {
            return;
        };
        let given = s.ask_of_run(run, &function, &[Value::Vector2(motion.proposal.input)]);
        if !given.is_some_and(|given| motion.take(&given)) {
            return;
        }
    }
    let constraints: Vec<_> = {
        let all = s.drags.constraints.borrow();
        all.iter().filter_map(|c| of(&c.say)).collect()
    };
    let scripted = !constraints.is_empty();
    for (function, run) in constraints {
        let to = [
            Value::UDim2(motion.proposal.position),
            Value::Number(f64::from(motion.proposal.rotation)),
        ];
        if let Some(given) = s.ask_of_run(run, &function, &to) {
            motion.take(&given);
        }
    }
    let mut gui = s.gui.gui.borrow_mut();
    gui.set_scripted_drag(detector, scripted);
    let mut model = s.model.borrow_mut();
    gui.make_proposed(&mut model, &motion.proposal, motion.relative, motion.space);
}

fn reference(s: &Shared, id: InstanceId) -> (placewright_core::value::UDim2, f32) {
    super::gui::refresh(s);
    let gui = s.gui.gui.borrow();
    gui.drag_reference(id).unwrap_or_default()
}

fn reference_position(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::UDim2(reference(s, id).0))
}

fn reference_rotation(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    one(lua, s, &Value::Number(f64::from(reference(s, id).1)))
}
