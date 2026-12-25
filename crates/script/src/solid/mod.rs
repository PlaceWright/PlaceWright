//! Solid modelling and meshes as scripts make them: the methods of `GeometryService` and
//! `BasePart`, the swapping of one part's mesh for another's, and `AssetService`'s
//! parts of a mesh.

pub(crate) mod assets;
mod batches;
mod decals;
pub(crate) mod editable;
mod editing;
mod facs;
mod image;
mod operations;
mod platform;
mod transfers;

pub(crate) use editable::content_field;

use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Thread, Value as LuaValue};
use placewright_core::classdb::EnumKey;
use placewright_core::made::Made;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_solid::Options;

use crate::runtime::call::{cannot_cast, error_message, fail, guard, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::task::Task;
use crate::runtime::Shared;
use crate::values::from_lua;

const PART: &str = "BasePart";
const GEOMETRY: &str = "GeometryService";
const ASSETS: &str = "AssetService";
const INSERTS: &str = "InsertService";

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let known = operations::METHODS.iter().chain(assets::METHODS);
    let known = known.chain(decals::METHODS).chain(platform::METHODS);
    let edits = editing::methods().chain(image::methods());
    let transfers = transfers::METHODS.iter().copied();
    known.copied().chain(edits).chain(transfers)
}

/// The content that shows what an `EditableImage` or an `EditableMesh` is of.
pub(crate) fn content_of(s: &Shared, id: InstanceId) -> Value {
    match image::name_of(s, id) {
        Some(name) => Value::Content(Some(name)),
        None => placewright_classdata::Record::ContentObject(id).into(),
    }
}

/// Lets go of what a destroyed `EditableImage` or `EditableMesh` kept, so that what
/// showed it shows nothing. Other instances keep nothing here.
pub(crate) fn destroyed(s: &Shared, id: InstanceId) {
    image::destroyed(s, id);
    editable::destroyed(s, id);
}

/// Adds the methods that answer at once to the table the glue wraps, and those that wait
/// to the one it wraps to yield. It comes after the stores, which make that table.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    operations::register(lua, shared, raw)?;
    assets::register(lua, shared, raw)?;
    decals::register(lua, shared, raw)?;
    platform::register(lua, shared, raw)?;
    image::register(lua, shared, raw)?;
    transfers::register(lua, shared, raw)?;
    editing::register(lua, shared, raw)
}

/// What a property worked out from a part's mesh reads as: the size it was made at, and
/// where in the part it is.
pub(crate) fn worked_out(model: &DataModel, id: InstanceId, key: &str) -> Option<Value> {
    match key {
        "MeshSize" => {
            let of = model.read(id);
            (of.is("MeshPart") || of.is(placewright_core::union::CLASS)).then(|| {
                let size = placewright_solid::mesh_size(model, id);
                Value::Vector3(size.unwrap_or_default())
            })
        }
        "ExtentsCFrame" => {
            let of = model.read(id);
            let middle = placewright_core::made::middle_of(of);
            let frame = of.cframe("CFrame").filter(|_| middle != [0.0; 3])?;
            let at = frame.point_to_world(middle);
            Some(Value::CFrame(frame.with_position(at)))
        }
        _ => None,
    }
}

/// How long a script waits for a mesh where nothing fetches any, in seconds.
const PATIENCE: f64 = 5.0;

/// One try at what a method is to give: `None` while it waits for a mesh.
pub(crate) type Try = Box<dyn Fn(&Lua, &Rc<Shared>) -> mlua::Result<Option<MultiValue>>>;

/// What reads the arguments of a method that waits, and gives what it is to try.
type Start = fn(&Shared, InstanceId, &Args) -> mlua::Result<Try>;

/// A try at one value.
pub(crate) fn single(
    attempt: impl Fn(&Lua, &Rc<Shared>) -> mlua::Result<Option<LuaValue>> + 'static,
) -> Try {
    Box::new(move |lua, s| {
        let made = attempt(lua, s)?;
        Ok(made.map(|made| MultiValue::from_vec(vec![made])))
    })
}

/// A thread that waits for what a method makes.
struct Waiting {
    thread: Thread,
    since: f64,
    attempt: Try,
}

/// Starts what a method makes for the thread that calls, which the glue then yields.
fn begin(lua: &Lua, s: &Rc<Shared>, attempt: Try) {
    let waiting = Waiting {
        thread: lua.current_thread(),
        since: s.scheduler.borrow().time(),
        attempt,
    };
    // The thread has to have yielded before it is resumed.
    let task = Task::Host(Box::new(move |s| turn(s, waiting)));
    s.schedule(task, |scheduler, task| scheduler.defer(task));
}

fn turn(s: &Rc<Shared>, waiting: Waiting) {
    let Some(lua) = s.lua.try_upgrade() else {
        return;
    };
    let answer = (waiting.attempt)(&lua, s).and_then(|made| {
        let waited = s.scheduler.borrow().time() - waiting.since;
        if made.is_none() && waited > PATIENCE && !Made::of(&s.model.borrow()).is_fed() {
            return fail("the meshes and images of the game cannot be read here");
        }
        Ok(made)
    });
    let answer = match answer {
        Ok(None) => {
            let task = Task::Host(Box::new(move |s| turn(s, waiting)));
            s.schedule(task, |scheduler, task| scheduler.wait(0.0, task));
            return;
        }
        Ok(Some(mut made)) => {
            made.push_front(LuaValue::Boolean(true));
            made.into_vec()
        }
        Err(error) => vec![LuaValue::Boolean(false), s.text(&error_message(&error))],
    };
    flush_if_immediate(s);
    s.resume(&waiting.thread, answer);
}

/// Adds a method that waits, which instances of any of `classes` have.
pub(crate) fn add_waiting(
    lua: &Lua,
    shared: &Rc<Shared>,
    raw: &Table,
    name: &'static str,
    classes: &'static [&'static str],
    start: Start,
) -> mlua::Result<()> {
    let yielding: Table = raw.raw_get("yielding")?;
    let s = shared.clone();
    let function = guard(lua, name, move |lua, args| {
        let id = args.this_of_any(&s, classes)?;
        begin(lua, &s, start(&s, id, &args)?);
        Ok(())
    })?;
    yielding.raw_set(name, function)
}

/// The item of an enum an argument or an option is, `None` for nil.
fn item(s: &Shared, given: &LuaValue, of: &str) -> mlua::Result<Option<Value>> {
    let model = s.model.borrow();
    let find = |key: EnumKey<'_>| model.class_db().enum_item(of, key).map(|item| item.value);
    let found = match from_lua(given) {
        Ok(Value::Nil) => return Ok(None),
        Ok(Value::Enum(item)) if &*item.enum_name == of => Some(item.value),
        Ok(Value::Number(n)) if n >= 0.0 => find(EnumKey::Number(n as u32)),
        Ok(Value::String(name)) => find(EnumKey::Name(&name)),
        _ => None,
    };
    match found {
        Some(value) => Ok(Some(Value::enum_item(of, value))),
        None => cannot_cast(given, of),
    }
}

/// An argument that is a table of options or nil.
fn table(given: &LuaValue) -> mlua::Result<Option<&Table>> {
    match given {
        LuaValue::Nil => Ok(None),
        LuaValue::Table(table) => Ok(Some(table)),
        other => cannot_cast(other, "Dictionary"),
    }
}

fn flag(table: &Table, name: &str, otherwise: bool) -> mlua::Result<bool> {
    match table.raw_get::<LuaValue>(name)? {
        LuaValue::Nil => Ok(otherwise),
        LuaValue::Boolean(flag) => Ok(flag),
        other => cannot_cast(&other, "bool"),
    }
}

fn number(table: &Table, name: &str) -> mlua::Result<Option<f64>> {
    match table.raw_get::<LuaValue>(name)? {
        LuaValue::Nil => Ok(None),
        LuaValue::Integer(n) => Ok(Some(n as f64)),
        LuaValue::Number(n) => Ok(Some(n)),
        other => cannot_cast(&other, "float"),
    }
}

/// The options every method that makes parts takes.
fn options(s: &Shared, given: &LuaValue) -> mlua::Result<Options> {
    let mut options = Options::default();
    let Some(table) = table(given)? else {
        return Ok(options);
    };
    let fidelity = |name: &str| item(s, &table.raw_get(name)?, name);
    options.collision = fidelity("CollisionFidelity")?;
    options.render = fidelity("RenderFidelity")?;
    options.fluid = fidelity("FluidFidelity")?;
    options.split = flag(table, "SplitApart", true)?;
    options.in_place = flag(table, "UseOffCenterCoordinates", true)?;
    Ok(options)
}
