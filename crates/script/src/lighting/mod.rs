//! The `Lighting` service's methods, and its `LightingChanged` signal.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use placewright_core::lighting::{moon_direction, sun_direction, MOON_PHASE, SERVICE};
use placewright_core::{DataModel, InstanceId, Listener, Signal, Value};

use crate::instance::set_any;
use crate::runtime::call::{add_methods, Args, Method};
use crate::runtime::signal::fire;
use crate::runtime::Shared;

const CHANGED: &str = "LightingChanged";
const MINUTES_IN_DAY: f64 = 24.0 * 60.0;

/// The methods this module adds, and the class each belongs to.
pub(crate) const METHODS: [(&str, &str); 7] = [
    ("GetMinutesAfterMidnight", SERVICE),
    ("getMinutesAfterMidnight", SERVICE),
    ("SetMinutesAfterMidnight", SERVICE),
    ("setMinutesAfterMidnight", SERVICE),
    ("GetSunDirection", SERVICE),
    ("GetMoonDirection", SERVICE),
    ("GetMoonPhase", SERVICE),
];

pub(crate) const SIGNALS: (&str, &[&str]) = (SERVICE, &[CHANGED]);

/// The properties of `Lighting` whose change fires nothing. `ClockTime` is a view of
/// `TimeOfDay`, which has fired for both.
const QUIET: [&str; 6] = [
    "GlobalShadows",
    "FogColor",
    "FogStart",
    "FogEnd",
    "ClockTime",
    "Technology",
];

fn hours(model: &DataModel, id: InstanceId) -> f64 {
    model.read(id).wide_number("ClockTime", 0.0)
}

fn get_minutes(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    (hours(&s.model.borrow(), id) * 60.0).into_lua_multi(lua)
}

/// Minutes past a day's end, or before its start, are of another day.
fn set_minutes(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let minutes = args.cast_number(1)?.rem_euclid(MINUTES_IN_DAY);
    let hours = Value::Number(minutes / 60.0);
    set_any(&mut s.model.borrow_mut(), id, "ClockTime", hours)?;
    ().into_lua_multi(lua)
}

fn direction(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    of: fn(f64, f64) -> [f32; 3],
) -> mlua::Result<MultiValue> {
    let towards = {
        let model = s.model.borrow();
        let latitude = model.read(id).wide_number("GeographicLatitude", 0.0);
        of(hours(&model, id), latitude)
    };
    s.to_lua(lua, &Value::Vector3(towards))?.into_lua_multi(lua)
}

fn get_sun(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    direction(lua, s, id, sun_direction)
}

fn get_moon(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    direction(lua, s, id, moon_direction)
}

fn get_phase(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    MOON_PHASE.into_lua_multi(lua)
}

/// Adds the service's methods to the method table.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let list: &[(&'static str, Method)] = &[
        ("GetMinutesAfterMidnight", get_minutes),
        ("getMinutesAfterMidnight", get_minutes),
        ("SetMinutesAfterMidnight", set_minutes),
        ("setMinutesAfterMidnight", set_minutes),
        ("GetSunDirection", get_sun),
        ("GetMoonDirection", get_moon),
        ("GetMoonPhase", get_phase),
    ];
    add_methods(lua, shared, raw, SERVICE, list)
}

/// Has `LightingChanged` fire as the service, its `Sky` and its `Atmosphere` change,
/// from now if there is a `Lighting` and otherwise from when it comes.
pub(crate) fn watch(shared: &Rc<Shared>) {
    let (root, service) = {
        let model = shared.model.borrow();
        (model.root(), model.service(SERVICE))
    };
    if let Some(service) = service {
        attend(shared, service);
        return;
    }
    listen(shared, root, Signal::ChildAdded, |shared, args| {
        if let Some(Value::Instance(Some(id))) = args.first() {
            if shared.model.borrow().class_name(*id).as_deref() == Ok(SERVICE) {
                attend(shared, *id);
            }
        }
    });
}

fn listen(
    shared: &Rc<Shared>,
    id: InstanceId,
    signal: Signal,
    then: impl Fn(&Rc<Shared>, &[Value]) + 'static,
) {
    let weak = Rc::downgrade(shared);
    let listener: Listener = Rc::new(move |args: &[Value]| {
        if let Some(shared) = weak.upgrade() {
            then(&shared, args);
        }
    });
    // Fails only for an instance already gone, which changes no more.
    let _ = shared.model.borrow_mut().connect(id, signal, listener);
}

/// Listens to the service and to each `Sky` and `Atmosphere` it has or is given.
fn attend(shared: &Rc<Shared>, service: InstanceId) {
    listen(shared, service, Signal::Changed, move |shared, args| {
        if let Some(name) = property(shared, service, args) {
            if !QUIET.contains(&name.as_str()) {
                tell(shared, service, false);
            }
        }
    });
    let held = shared.model.borrow().children(service).unwrap_or_default();
    for child in held {
        attend_child(shared, service, child);
    }
    listen(shared, service, Signal::ChildAdded, move |shared, args| {
        if let Some(Value::Instance(Some(child))) = args.first() {
            attend_child(shared, service, *child);
            if is(shared, *child, "Sky") {
                tell(shared, service, true);
            }
        }
    });
    listen(
        shared,
        service,
        Signal::ChildRemoved,
        move |shared, args| {
            if let Some(Value::Instance(Some(child))) = args.first() {
                if is(shared, *child, "Sky") {
                    tell(shared, service, true);
                }
            }
        },
    );
}

fn is(shared: &Shared, id: InstanceId, class: &str) -> bool {
    shared.model.borrow().is_a(id, class) == Ok(true)
}

fn attend_child(shared: &Rc<Shared>, service: InstanceId, child: InstanceId) {
    let sky = is(shared, child, "Sky");
    if !sky && !is(shared, child, "Atmosphere") {
        return;
    }
    // One that is taken out and put back is listened to already.
    if !shared.lighting.attended.borrow_mut().insert(child) {
        return;
    }
    listen(shared, child, Signal::Changed, move |shared, args| {
        let inside = shared.model.borrow().parent(child) == Ok(Some(service));
        if let Some(name) = property(shared, child, args).filter(|_| inside) {
            // Turning the sky does not make another of it.
            tell(shared, service, sky && name != "SkyboxOrientation");
        }
    });
}

/// The property a `Changed` tells of, unless every instance has it.
fn property(shared: &Shared, id: InstanceId, args: &[Value]) -> Option<String> {
    let Some(Value::String(name)) = args.first() else {
        return None;
    };
    let model = shared.model.borrow();
    let db = model.class_db();
    let own = db.property("Instance", name).is_none();
    (own && db.property(&model.class_name(id).ok()?, name).is_some()).then(|| name.to_string())
}

fn tell(shared: &Rc<Shared>, service: InstanceId, sky: bool) {
    fire(shared, service, CHANGED, &[Value::Bool(sky)]);
}

/// The skies and atmospheres that are listened to.
#[derive(Default)]
pub(crate) struct LightingState {
    attended: std::cell::RefCell<std::collections::HashSet<InstanceId>>,
}
