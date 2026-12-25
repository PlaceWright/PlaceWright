//! What `RunService` calls at a fixed rate: `BindToAnimation`, `BindToSimulation` and
//! their parallel kinds. Its members of prediction answer as a game without server
//! authority: nothing is predicted, so nothing is rolled back.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mlua::{Function, IntoLuaMulti, Lua, MultiValue, Value as LuaValue};
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{cannot_cast, fail, instance_of, missing, Args};
use crate::runtime::running::RunId;
use crate::runtime::services::{nothing, Does, ServiceMethod};
use crate::runtime::signal::ConnectionRef;
use crate::runtime::Shared;
use crate::values::from_lua;

const SERVICE: &str = "RunService";

pub(crate) const METHODS: [ServiceMethod; 6] = [
    (SERVICE, "BindToAnimation", Does::Answers(animation)),
    (
        SERVICE,
        "BindToAnimationParallel",
        Does::Answers(animation_parallel),
    ),
    (SERVICE, "BindToSimulation", Does::Answers(simulation)),
    (
        SERVICE,
        "BindToSimulationParallel",
        Does::Answers(simulation_parallel),
    ),
    (SERVICE, "GetPredictionStatus", Does::Answers(status)),
    (SERVICE, "SetPredictionMode", Does::Answers(set_mode)),
];

/// These never fire.
pub(crate) const SIGNALS: (&str, &[&str]) = (SERVICE, &["Misprediction", "Rollback"]);

/// Times a second, by the number of the `StepFrequency` item.
const RATES: [f64; 6] = [60.0, 30.0, 15.0, 10.0, 5.0, 1.0];
const PRIORITY: f64 = 2000.0;

/// The number of `PredictionStatus.None`.
const NOT_PREDICTED: u32 = 2;

/// The most calls one step makes to one function, however long the step was.
const MOST_AT_ONCE: u32 = 8;

/// When in a step a function is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Before animations are played.
    Animation,
    /// Just before the simulation.
    Simulation,
}

struct Bound {
    id: u64,
    phase: Phase,
    /// The parallel ones come after the rest.
    order: (bool, i64, u64),
    period: f64,
    /// Seconds since the last call.
    since: f64,
    function: Function,
    run: Option<RunId>,
}

#[derive(Default)]
pub(crate) struct Bindings {
    bound: RefCell<Vec<Bound>>,
    last: Cell<u64>,
}

type Given<'a> = (&'a Lua, &'a Rc<Shared>, &'a Args);

fn bind((lua, shared, args): Given, phase: Phase, parallel: bool) -> mlua::Result<MultiValue> {
    if args.get(1).is_nil() {
        return missing(1);
    }
    let function = args.function(1)?;
    let rate = match args.get(2) {
        LuaValue::Nil => RATES[0],
        given => match from_lua(given) {
            Ok(Value::Enum(item)) if &*item.enum_name == "StepFrequency" => {
                RATES.get(item.value as usize).copied().unwrap_or(RATES[0])
            }
            _ => return cannot_cast(given, "StepFrequency"),
        },
    };
    let priority = match args.get(3) {
        LuaValue::Nil => PRIORITY,
        _ => args.cast_number(3)?,
    };
    let run = shared.running.of_function(&function);
    if parallel {
        let model = shared.model.borrow();
        let script = shared.running.current_script();
        if !script.is_some_and(|script| in_actor(&model, script)) {
            return fail("The script must be a descendant of an Actor to bind in parallel");
        }
    }
    let state = &shared.fixed;
    let id = state.last.get() + 1;
    state.last.set(id);
    state.bound.borrow_mut().push(Bound {
        id,
        phase,
        order: (parallel, priority as i64, id),
        period: 1.0 / rate,
        since: 0.0,
        function,
        run,
    });
    lua.create_userdata(ConnectionRef::Bound(id))?
        .into_lua_multi(lua)
}

fn in_actor(model: &DataModel, script: InstanceId) -> bool {
    let mut at = Some(script);
    while let Some(id) = at {
        if model.is_a(id, "Actor") == Ok(true) {
            return true;
        }
        at = model.parent(id).ok().flatten();
    }
    false
}

fn animation(l: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    bind((l, s, args), Phase::Animation, false)
}

fn animation_parallel(
    l: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    bind((l, s, args), Phase::Animation, true)
}

fn simulation(l: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    bind((l, s, args), Phase::Simulation, false)
}

fn simulation_parallel(
    l: &Lua,
    s: &Rc<Shared>,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    bind((l, s, args), Phase::Simulation, true)
}

fn context(args: &Args) -> mlua::Result<()> {
    match args.get(1) {
        LuaValue::Nil => missing(1),
        given if instance_of(given).is_none() => cannot_cast(given, "Object"),
        _ => Ok(()),
    }
}

fn status(lua: &Lua, s: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    context(args)?;
    let none = Value::enum_item("PredictionStatus", NOT_PREDICTED);
    s.to_lua(lua, &none)?.into_lua_multi(lua)
}

fn set_mode(_: &Lua, _: &Rc<Shared>, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    context(args)?;
    match from_lua(args.get(2)) {
        Ok(Value::Enum(item)) if &*item.enum_name == "PredictionMode" => nothing(),
        Ok(_) if args.get(2).is_nil() => missing(2),
        _ => cannot_cast(args.get(2), "PredictionMode"),
    }
}

pub(crate) fn is_bound(s: &Shared, id: u64) -> bool {
    s.fixed.bound.borrow().iter().any(|bound| bound.id == id)
}

pub(crate) fn unbind(s: &Shared, id: u64) {
    s.fixed.bound.borrow_mut().retain(|bound| bound.id != id);
}

/// Calls the functions of a phase that are due, `seconds` after its last turn.
pub(crate) fn step(s: &Shared, lua: &Lua, phase: Phase, seconds: f64) {
    if s.fixed.bound.borrow().is_empty() {
        return;
    }
    let mut due = Vec::new();
    {
        let mut all = s.fixed.bound.borrow_mut();
        all.retain(|bound| !bound.run.is_some_and(|run| s.is_stopped(run)));
        for bound in all.iter_mut().filter(|bound| bound.phase == phase) {
            bound.since += seconds;
            // Steps of a sixtieth do not add up to a tenth to the last digit.
            let times = ((bound.since / bound.period + 1e-6).floor()).max(0.0) as u32;
            if times == 0 {
                continue;
            }
            bound.since = (bound.since - f64::from(times) * bound.period).max(0.0);
            let times = times.min(MOST_AT_ONCE);
            due.push((bound.order, bound.id, bound.period, times));
        }
    }
    due.sort_by_key(|(order, ..)| *order);
    for (_, id, period, times) in due {
        for _ in 0..times {
            let found = {
                let all = s.fixed.bound.borrow();
                let bound = all.iter().find(|bound| bound.id == id);
                bound.map(|bound| (bound.function.clone(), bound.run))
            };
            let Some((function, run)) = found else { break };
            s.call_of_run(lua, run, &function, &[Value::Number(period)]);
        }
    }
}
