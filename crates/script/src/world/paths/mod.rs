//! Finding ways: `PathfindingService` and the `Path` it makes. The search is
//! `placewright-path`'s; here it is fed from the tree and the host's world, spread over
//! steps, and its answers are given to scripts.

mod feed;
mod ground;
mod keeper;

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_classdata::Record;
use placewright_core::classdb::EnumKey;
use placewright_core::{InstanceId, Value};
use placewright_path::{Action, Costs, Outcome};

use crate::runtime::call::{add_methods, cannot_cast, fail, guard, or_fail, Args, Method};
use crate::runtime::signal::{fire, flush_if_immediate};
use crate::runtime::task::{ResumeWith, Task};
use crate::runtime::Shared;
use crate::values::from_lua;

pub(crate) use keeper::PathState;
use keeper::{Answer, Job, Kind, Making};

const SERVICE: &str = "PathfindingService";
const PATH: &str = "Path";

/// The signals a path has.
pub(crate) const SIGNALS: (&str, &[&str]) = (PATH, &["Blocked", "Unblocked"]);

/// Where a path is computed no further than, by the older methods.
const FURTHEST: f64 = 512.0;

/// The items of `Enum.PathStatus` that are given.
const SUCCESS: u32 = 0;
const OUT_OF_RANGE: u32 = 2;
const NO_PATH: u32 = 5;

const SERVICE_METHODS: [(&str, Method); 1] = [("CreatePath", create_path)];

const PATH_METHODS: [(&str, Method); 2] = [
    ("GetWaypoints", waypoints),
    ("GetPointCoordinates", coordinates),
];

/// Those that yield the thread that calls them.
const WAITING: [(&str, &str, Start); 5] = [
    ("ComputeAsync", PATH, compute),
    ("CheckOcclusionAsync", PATH, check_occlusion),
    ("FindPathAsync", SERVICE, find_path),
    ("ComputeRawPathAsync", SERVICE, find_near_path),
    ("ComputeSmoothPathAsync", SERVICE, find_smooth_path),
];

/// Starts what a method that yields does.
type Start = fn(&Shared, InstanceId, &Args) -> mlua::Result<Kind>;

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let service = SERVICE_METHODS.iter().map(|(name, _)| (*name, SERVICE));
    let path = PATH_METHODS.iter().map(|(name, _)| (*name, PATH));
    let waiting = WAITING.iter().map(|(name, class, _)| (*name, *class));
    service.chain(path).chain(waiting)
}

/// Adds the methods. It comes after the stores, which make the table of those that
/// yield.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, SERVICE, &SERVICE_METHODS)?;
    add_methods(lua, shared, raw, PATH, &PATH_METHODS)?;
    let yielding: Table = raw.raw_get("yielding")?;
    for (name, class, start) in WAITING {
        let s = Rc::clone(shared);
        let function = guard(lua, name, move |lua, args| {
            let id = args.this_of(&s, class)?;
            let kind = start(&s, id, &args)?;
            s.paths.add(Job::new(lua.current_thread(), kind));
            Ok(())
        })?;
        yielding.raw_set(name, function)?;
    }
    Ok(())
}

/// What a key of the agent's parameters is given as, `None` if it is left out.
fn field<T>(
    table: &Table,
    name: &str,
    kind: &str,
    read: impl Fn(&LuaValue) -> Option<T>,
) -> mlua::Result<Option<T>> {
    let given: LuaValue = table.get(name)?;
    match read(&given) {
        Some(value) => Ok(Some(value)),
        None if given.is_nil() => Ok(None),
        None => cannot_cast(&given, kind),
    }
}

fn number(given: &LuaValue) -> Option<f32> {
    match given {
        LuaValue::Integer(n) => Some(*n as f32),
        LuaValue::Number(n) => Some(*n as f32),
        _ => None,
    }
}

/// `CreatePath`: a path for an agent, still to be computed.
fn create_path(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let mut making = Making::default();
    match args.get(1) {
        LuaValue::Nil => {}
        LuaValue::Table(given) => {
            let agent = &mut making.agent;
            let least = |n: f32| if n.is_nan() { 0.0 } else { n.max(0.0) };
            if let Some(radius) = field(given, "AgentRadius", "float", number)? {
                agent.radius = least(radius);
            }
            if let Some(height) = field(given, "AgentHeight", "float", number)? {
                agent.height = least(height);
            }
            if let Some(jumps) = field(given, "AgentCanJump", "bool", LuaValue::as_boolean)? {
                agent.jumps = jumps;
            }
            if let Some(climbs) = field(given, "AgentCanClimb", "bool", LuaValue::as_boolean)? {
                agent.climbs = climbs;
            }
            if let Some(spacing) = field(given, "WaypointSpacing", "float", number)? {
                making.spacing = spacing;
            }
            let table = |given: &LuaValue| given.as_table().cloned();
            if let Some(costs) = field(given, "Costs", "Dictionary", table)? {
                making.costs = read_costs(s, &costs)?;
            }
        }
        other => return cannot_cast(other, "Dictionary"),
    }
    let id = new_path(s, making)?;
    s.instance(lua, id).map(one)
}

/// The costs by name. A material may be given as its enum item too.
fn read_costs(s: &Shared, given: &Table) -> mlua::Result<Costs> {
    let mut costs = Costs::default();
    for pair in given.pairs::<LuaValue, LuaValue>() {
        let (key, cost) = pair?;
        let name = match (&key, from_lua(&key)) {
            (LuaValue::String(name), _) => name.to_string_lossy(),
            (_, Ok(Value::Enum(item))) if &*item.enum_name == "Material" => {
                let model = s.model.borrow();
                let found = model
                    .class_db()
                    .enum_item("Material", EnumKey::Number(item.value));
                found.map(|item| item.name.to_string()).unwrap_or_default()
            }
            _ => return cannot_cast(&key, "string"),
        };
        match number(&cost) {
            Some(cost) => costs.set(&name, cost),
            None => return cannot_cast(&cost, "float"),
        }
    }
    Ok(costs)
}

fn one(value: LuaValue) -> MultiValue {
    MultiValue::from_vec(vec![value])
}

/// Makes a `Path` that nothing was computed for.
fn new_path(s: &Shared, making: Making) -> mlua::Result<InstanceId> {
    let id = {
        let mut model = s.model.borrow_mut();
        let id = or_fail(model.create_unchecked(PATH))?;
        let status = Value::enum_item("PathStatus", NO_PATH);
        or_fail(model.set_unchecked_quietly(id, "Status", status))?;
        id
    };
    s.paths.made(id, making);
    Ok(id)
}

fn waypoints(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let points = s.paths.points(id);
    let list = lua.create_table_with_capacity(points.len(), 0)?;
    for point in points {
        let action = match point.action {
            Action::Walk => 0,
            Action::Jump => 1,
            Action::Custom => 2,
        };
        let record = Record::PathWaypoint {
            position: point.position,
            action,
            label: point.label.to_string(),
        };
        list.raw_push(s.to_lua(lua, &record.into())?)?;
    }
    Ok(one(LuaValue::Table(list)))
}

fn coordinates(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let list = lua.create_table()?;
    for point in s.paths.points(id) {
        list.raw_push(s.to_lua(lua, &Value::Vector3(point.position))?)?;
    }
    Ok(one(LuaValue::Table(list)))
}

fn compute(s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<Kind> {
    let (start, goal) = (args.cast_vector3(1)?, args.cast_vector3(2)?);
    Ok(Kind::search(
        s.paths.making(id),
        start,
        goal,
        Some(id),
        None,
    ))
}

fn find_path(_: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Kind> {
    let (start, goal) = (args.cast_vector3(1)?, args.cast_vector3(2)?);
    Ok(Kind::search(Making::default(), start, goal, None, None))
}

fn within(args: &Args, spacing: f32) -> mlua::Result<Kind> {
    let (start, goal) = (args.cast_vector3(1)?, args.cast_vector3(2)?);
    let far = args.cast_number(3)?;
    if far > FURTHEST {
        return fail("MaxDistance is too large");
    }
    let making = Making {
        spacing,
        ..Making::default()
    };
    Ok(Kind::search(making, start, goal, None, Some(far as f32)))
}

fn find_near_path(_: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Kind> {
    within(args, Making::default().spacing)
}

/// The same path with points only where it turns.
fn find_smooth_path(_: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Kind> {
    within(args, f32::INFINITY)
}

fn check_occlusion(s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<Kind> {
    let from = args.cast_number(1)?;
    if !(from >= 0.0 && from <= s.paths.points(id).len() as f64) {
        return fail("start is out of range");
    }
    Ok(Kind::Occlusion {
        path: id,
        from: from as usize,
    })
}

/// Goes on with the searches and looks after the paths that are listened to. It runs
/// once a step, before the scripts.
pub(crate) fn step(s: &Rc<Shared>) {
    if s.paths.is_idle() {
        return;
    }
    let (answers, changes) = {
        let Some(host) = s.world.host() else {
            for job in s.paths.take_all() {
                give(s, job, Answer::none());
            }
            return;
        };
        let model = s.model.borrow();
        s.paths.go_on(&model, &*host, |id| s.is_held(id))
    };
    for change in changes {
        let name = if change.blocked {
            "Blocked"
        } else {
            "Unblocked"
        };
        fire(
            s,
            change.path,
            name,
            &[Value::Number(change.waypoint as f64)],
        );
    }
    for (job, answer) in answers {
        give(s, job, answer);
    }
}

/// Gives a thread what it waited for, in this step.
fn give(s: &Rc<Shared>, job: Job, answer: Answer) {
    let results = match results(s, &job, answer) {
        Ok(mut results) => {
            results.insert(0, LuaValue::Boolean(true));
            results
        }
        Err(error) => {
            let message = crate::runtime::call::error_message(&error);
            vec![LuaValue::Boolean(false), s.text(&message)]
        }
    };
    let task = Task::Thread {
        thread: job.thread,
        args: results,
        resume: ResumeWith::Args,
    };
    s.schedule(task, |scheduler, task| scheduler.defer(task));
}

fn results(s: &Rc<Shared>, job: &Job, answer: Answer) -> mlua::Result<Vec<LuaValue>> {
    let (path, making) = match &job.kind {
        Kind::Occlusion { .. } => {
            let index = answer.closed.map_or(-1, |index| index as i64);
            return Ok(vec![LuaValue::Number(index as f64)]);
        }
        Kind::Search { path, making, .. } => (*path, making),
    };
    let status = match (answer.found.outcome, answer.is_cut) {
        (Outcome::Found, false) => SUCCESS,
        (Outcome::Found, true) => OUT_OF_RANGE,
        (Outcome::None, _) => NO_PATH,
    };
    let id = match path {
        Some(id) => id,
        None => new_path(s, making.clone())?,
    };
    s.paths.computed(id, answer.found);
    let set =
        s.model
            .borrow_mut()
            .set_unchecked(id, "Status", Value::enum_item("PathStatus", status));
    // One that was destroyed meanwhile has nothing to be told.
    drop(set);
    flush_if_immediate(s);
    if path.is_some() {
        return Ok(Vec::new());
    }
    let Some(lua) = s.lua.try_upgrade() else {
        return Ok(Vec::new());
    };
    Ok(vec![s.instance(&lua, id)?])
}
