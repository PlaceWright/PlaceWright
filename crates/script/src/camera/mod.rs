//! What scripts ask of a `Camera`: where a point is seen, which way a pixel looks, and the
//! older ways of moving one. Which camera is drawn is in `world::camera`.

pub(crate) mod lens;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use mlua::{Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::value::vector::{length, sub};
use placewright_core::value::CFrame;
use placewright_core::workspace::current_camera;
use placewright_core::world::Filter;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_gui::INSET;

use crate::instance::set_if_changed;
use crate::runtime::call::{add_methods, cannot_cast, fail, instance_of, missing, Args, Method};
use crate::runtime::signal::fire;
use crate::runtime::{OutputLevel, Shared};
use crate::values::from_lua;
use crate::values::small_types::ray;
pub(crate) use lens::Lens;

const CLASS: &str = "Camera";

const METHODS: &[(&str, Method)] = &[
    ("WorldToViewportPoint", world_to_viewport),
    ("WorldToScreenPoint", world_to_screen),
    ("ViewportPointToRay", viewport_to_ray),
    ("ScreenPointToRay", screen_to_ray),
    ("GetPartsObscuringTarget", get_obscuring),
    ("GetLargestCutoffDistance", get_cutoff),
    ("GetRenderCFrame", get_render_cframe),
    ("GetRoll", get_roll),
    ("SetRoll", set_roll),
    ("GetPanSpeed", no_speed),
    ("GetTiltSpeed", no_speed),
    ("PanUnits", pan_units),
    ("TiltUnits", tilt_units),
    ("SetCameraPanMode", set_pan_mode),
    ("Interpolate", interpolate),
    ("ZoomToExtents", zoom_to_extents),
];

pub(crate) const SIGNALS: (&str, &[&str]) = (CLASS, &["InterpolationFinished"]);

/// The number of `CameraType.Scriptable`.
const SCRIPTABLE: u32 = 6;

/// The narrowest and the widest field of view, in degrees.
const NARROWEST: f32 = 1.0;
const WIDEST: f32 = 120.0;

/// How far up or down `TiltUnits` goes, in degrees.
const TILT_LIMIT: f64 = 81.05;

/// A part this transparent does not cut a camera off.
const CLEAR: f32 = 0.95;

/// A camera on its way.
#[derive(Clone, Copy, Debug)]
struct Travel {
    camera: InstanceId,
    from: CFrame,
    to: CFrame,
    focus: [CFrame; 2],
    seconds: f64,
    passed: f64,
}

/// What a camera keeps that is no property.
#[derive(Default)]
pub(crate) struct CameraState {
    rolls: RefCell<HashMap<InstanceId, f32>>,
    travels: RefCell<Vec<Travel>>,
    /// The subject each camera was last given.
    subjects: RefCell<HashMap<InstanceId, InstanceId>>,
}

/// Each method only cameras have, with their class.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    METHODS.iter().map(|(name, _)| (*name, CLASS))
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, CLASS, METHODS)
}

fn roll_of(shared: &Shared, camera: InstanceId) -> f32 {
    let rolls = shared.camera.rolls.borrow();
    rolls.get(&camera).copied().unwrap_or(0.0)
}

pub(crate) fn lens(shared: &Shared, model: &DataModel, camera: InstanceId) -> Lens {
    Lens::of(model, camera, roll_of(shared, camera))
}

// ----- Properties -----

/// How many times further than up the picture reaches along what each of the three
/// fields of view measures.
fn reaches(model: &DataModel, camera: InstanceId) -> [f32; 3] {
    let [wide, high] = model.read(camera).pair("ViewportSize").unwrap_or([1.0; 2]);
    let aspect = wide.max(1.0) / high.max(1.0);
    [1.0, aspect.hypot(1.0), aspect.max(1.0)]
}

/// The three fields of view, in the order of the `FieldOfViewMode` items.
const FIELDS: [&str; 3] = ["FieldOfView", "DiagonalFieldOfView", "MaxAxisFieldOfView"];

fn half(degrees: f32) -> f32 {
    (degrees / 2.0).to_radians().tan()
}

/// The three fields of view of a camera whose own, up and down, is `up`.
fn fields(up: f32, reaches: [f32; 3]) -> [f32; 3] {
    let up = up.clamp(NARROWEST, WIDEST);
    // The first is `up` itself, to the digit.
    let wider = |reach: f32| 2.0 * (half(up) * reach).atan().to_degrees();
    [up, wider(reaches[1]), wider(reaches[2])]
}

/// Sets the field of view so that the one of `FIELDS` at `pinned` is `degrees`, and the
/// others with it.
fn agree(model: &mut DataModel, camera: InstanceId, pinned: usize, degrees: f32) {
    let reach = reaches(model, camera);
    let up = match pinned {
        0 => degrees,
        _ => {
            2.0 * (half(degrees.clamp(0.01, 179.9)) / reach[pinned])
                .atan()
                .to_degrees()
        }
    };
    for (name, degrees) in FIELDS.iter().zip(fields(up, reach)) {
        // One that was right already keeps every digit it was given.
        if (model.read(camera).number(name, 0.0) - degrees).abs() > 1e-3 {
            let degrees = Value::Number(f64::from(degrees));
            set_if_changed(model, camera, name, degrees);
        }
    }
}

/// Gives the picture another size. The field of view the camera holds on to stays.
pub(crate) fn resize(model: &mut DataModel, camera: InstanceId, size: [f32; 2]) {
    if model.read(camera).pair("ViewportSize") == Some(size) {
        return;
    }
    let pinned = model.read(camera).item("FieldOfViewMode", 0).min(2) as usize;
    let up = model.read(camera).number(FIELDS[0], 70.0);
    let held = fields(up, reaches(model, camera))[pinned];
    let _ = model.set_unchecked(camera, "ViewportSize", Value::Vector2(size));
    agree(model, camera, pinned, held);
}

/// A script set a property of a camera, or gave the workspace another camera.
pub(crate) fn was_set(shared: &Shared, id: InstanceId, property: &str) {
    let mut model = shared.model.borrow_mut();
    if property == "CurrentCamera" {
        if model.is_a(id, "Workspace") == Ok(true) {
            only_current(&mut model, id);
        }
        return;
    }
    if model.is_a(id, CLASS) != Ok(true) {
        return;
    }
    match property {
        "FieldOfView" | "DiagonalFieldOfView" | "MaxAxisFieldOfView" => {
            let pinned = FIELDS.iter().position(|name| *name == property);
            let given = model.read(id).number(property, 70.0);
            agree(&mut model, id, pinned.unwrap_or(0), given);
        }
        "ViewStretch" => {
            let stretch = model.read(id).number(property, 1.0);
            let stretch = Value::Number(f64::from(stretch.clamp(0.5, 2.0)));
            set_if_changed(&mut model, id, property, stretch);
        }
        "CameraType" => {
            if model.read(id).item(property, 0) != SCRIPTABLE {
                shared.camera.rolls.borrow_mut().remove(&id);
                shared
                    .camera
                    .travels
                    .borrow_mut()
                    .retain(|t| t.camera != id);
            }
        }
        "CameraSubject" => {
            let mut subjects = shared.camera.subjects.borrow_mut();
            match model.read(id).instance(property) {
                Some(subject) => {
                    subjects.insert(id, subject);
                }
                // A camera is not left without one.
                None => {
                    let before = subjects.get(&id).copied();
                    let before = before.filter(|before| model.is_destroyed(*before) == Ok(false));
                    if before.is_some() {
                        let _ = model.set(id, property, Value::Instance(before));
                    }
                }
            }
        }
        _ => {}
    }
}

/// The workspace has no camera beside its current one.
fn only_current(model: &mut DataModel, workspace: InstanceId) {
    let Some(current) = current_camera(model) else {
        return;
    };
    for other in model.children(workspace).unwrap_or_default() {
        if other != current && model.is_a(other, CLASS) == Ok(true) {
            let _ = model.destroy(other);
        }
    }
}

pub(crate) fn worked_out(model: &DataModel, id: InstanceId, key: &str) -> Option<Value> {
    let field = FIELDS.iter().position(|name| *name == key);
    let field = field.filter(|at| *at > 0);
    if (key != "NearPlaneZ" && field.is_none()) || model.is_a(id, CLASS) != Ok(true) {
        return None;
    }
    Some(Value::Number(match field {
        // A file has only the first of them.
        Some(at) => {
            let up = model.read(id).number(FIELDS[0], 70.0);
            f64::from(fields(up, reaches(model, id))[at])
        }
        None => -0.5,
    }))
}

/// Moves on the cameras that `Interpolate` set on their way.
pub(crate) fn advance(shared: &Shared, seconds: f64) {
    let travels = std::mem::take(&mut *shared.camera.travels.borrow_mut());
    for mut travel in travels {
        travel.passed += seconds;
        let share = if travel.seconds > 0.0 {
            (travel.passed / travel.seconds).min(1.0)
        } else {
            1.0
        };
        {
            let mut model = shared.model.borrow_mut();
            if model.is_destroyed(travel.camera) != Ok(false) {
                continue;
            }
            let focus = travel.focus[0].lerp(&travel.focus[1], share);
            let at = travel.from.lerp(&travel.to, share);
            let looks = length(sub(focus.position, at.position)) > 1e-4;
            let at = if looks {
                CFrame::look_at(at.position, focus.position, [0.0, 1.0, 0.0])
            } else {
                at
            };
            let _ = model.set(travel.camera, "CFrame", Value::CFrame(at));
            let _ = model.set(travel.camera, "Focus", Value::CFrame(focus));
        }
        if share < 1.0 {
            shared.camera.travels.borrow_mut().push(travel);
        } else {
            fire(shared, travel.camera, "InterpolationFinished", &[]);
        }
    }
}

// ----- Methods -----

fn results(lua: &Lua, s: &Shared, values: &[Value]) -> mlua::Result<MultiValue> {
    let values: mlua::Result<Vec<LuaValue>> = values.iter().map(|v| s.to_lua(lua, v)).collect();
    Ok(MultiValue::from_vec(values?))
}

fn seen(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
    inset: f32,
) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?;
    let lens = lens(s, &s.model.borrow(), id);
    let ([x, y], depth, inside) = lens.project(point);
    let seen = Value::Vector3([x, y - inset, depth]);
    results(lua, s, &[seen, Value::Bool(inside)])
}

fn world_to_viewport(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    seen(lua, s, id, args, 0.0)
}

fn world_to_screen(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    seen(lua, s, id, args, INSET)
}

fn line(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
    inset: f32,
) -> mlua::Result<MultiValue> {
    let [x, y] = [args.cast_number(1)? as f32, args.cast_number(2)? as f32];
    let depth = match args.get(3) {
        LuaValue::Nil => 0.0,
        _ => args.cast_number(3)? as f32,
    };
    let lens = lens(s, &s.model.borrow(), id);
    let (from, direction) = lens.ray([x, y + inset], depth);
    // No number is a negative zero.
    let [from, direction] = [from, direction].map(|v| v.map(|n| n + 0.0));
    results(lua, s, &[ray(from, direction)])
}

fn viewport_to_ray(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    line(lua, s, id, args, 0.0)
}

fn screen_to_ray(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    line(lua, s, id, args, INSET)
}

/// The instances of a list argument.
fn ignored(args: &Args, n: usize) -> mlua::Result<Vec<InstanceId>> {
    match args.get(n) {
        LuaValue::Table(list) => {
            let mut found = Vec::new();
            for value in list.sequence_values::<LuaValue>() {
                let value = value?;
                match instance_of(&value) {
                    Some(id) => found.push(id),
                    None => return cannot_cast(&value, "Instance"),
                }
            }
            Ok(found)
        }
        LuaValue::Nil => missing(n),
        other => cannot_cast(other, "Objects"),
    }
}

/// Whether an instance is one of a list, or in one.
fn is_within(model: &DataModel, id: InstanceId, list: &[InstanceId]) -> bool {
    let inside =
        |other: &InstanceId| *other == id || model.is_descendant_of(id, *other) == Ok(true);
    list.iter().any(inside)
}

fn get_obscuring(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let LuaValue::Table(points) = args.get(1) else {
        return args.bad(1, "table");
    };
    let mut targets = Vec::new();
    for point in points.sequence_values::<LuaValue>() {
        let point = point?;
        match from_lua(&point) {
            Ok(Value::Vector3(point)) => targets.push(point),
            _ => return cannot_cast(&point, "Vector3"),
        }
    }
    let ignore = ignored(args, 2)?;
    let mut found: Vec<InstanceId> = Vec::new();
    if let Some(world) = s.world.host() {
        let model = s.model.borrow();
        let from = model.read(id).cframe("CFrame").unwrap_or(CFrame::IDENTITY);
        for target in targets {
            let mut passed: Vec<InstanceId> = Vec::new();
            loop {
                let hit = {
                    let skip = |part| passed.contains(&part) || is_within(&model, part, &ignore);
                    let way = sub(target, from.position);
                    world.cast(&model, from.position, way, &Filter::past(&skip, true))
                };
                match hit {
                    // The ground hides what is behind it, and is no part.
                    Some(hit) if model.is_a(hit.part, "Terrain") != Ok(true) => {
                        passed.push(hit.part);
                    }
                    _ => break,
                }
            }
            passed.retain(|part| !found.contains(part));
            found.extend(passed);
        }
    }
    let table = crate::instance::instances(lua, s, &found)?;
    Ok(MultiValue::from_iter([LuaValue::Table(table)]))
}

fn get_cutoff(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let ignore = ignored(args, 1)?;
    let mut cut = 0.0;
    if let Some(world) = s.world.host() {
        let model = s.model.borrow();
        let of = model.read(id);
        let at = |name: &str| of.cframe(name).map_or([0.0; 3], |at| at.position);
        let (from, to) = (at("Focus"), at("CFrame"));
        let skip = |part| {
            let of = model.read(part);
            of.number("Transparency", 0.0) > CLEAR || is_within(&model, part, &ignore)
        };
        let filter = Filter {
            by_can_collide: true,
            ..Filter::past(&skip, true)
        };
        let way = sub(to, from);
        if let Some(hit) = world.cast(&model, from, way, &filter) {
            cut = (length(way) - hit.distance).max(0.0);
        }
    }
    results(lua, s, &[Value::Number(f64::from(cut))])
}

fn get_render_cframe(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let at = lens(s, &s.model.borrow(), id).cframe;
    results(lua, s, &[Value::CFrame(at)])
}

fn get_roll(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    results(lua, s, &[Value::Number(f64::from(roll_of(s, id)))])
}

fn is_scriptable(s: &Shared, id: InstanceId) -> bool {
    s.model.borrow().read(id).item("CameraType", 0) == SCRIPTABLE
}

fn set_roll(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let roll = args.cast_number(1)? as f32;
    if is_scriptable(s, id) {
        s.camera.rolls.borrow_mut().insert(id, roll);
    } else {
        s.emit(
            OutputLevel::Warn,
            "Camera:SetRoll works only while CameraType is Scriptable",
        );
    }
    Ok(MultiValue::new())
}

/// The speeds are said to be broken, and are.
fn no_speed(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    results(lua, s, &[Value::Number(0.0)])
}

/// Turns the camera about its focus to a yaw and a pitch, in radians.
fn turn_about_focus(s: &Shared, id: InstanceId, change: impl Fn(f64, f64) -> (f64, f64)) {
    let mut model = s.model.borrow_mut();
    let of = model.read(id);
    let (Some(at), Some(focus)) = (of.cframe("CFrame"), of.cframe("Focus")) else {
        return;
    };
    let away = length(sub(at.position, focus.position));
    let [pitch, yaw, roll] = at.to_euler_yxz_radians();
    let (yaw, pitch) = change(yaw, pitch);
    let mut turned = CFrame::from_euler_yxz_radians([pitch, yaw, roll]);
    // It goes on looking at its focus from as far away.
    let back = turned.back_vector();
    turned.position = [0, 1, 2].map(|i| focus.position[i] + back[i] * away);
    let _ = model.set(id, "CFrame", Value::CFrame(turned));
}

fn pan_units(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let units = args.cast_number(1)?.trunc();
    turn_about_focus(s, id, |yaw, pitch| {
        (yaw + (units * 45.0).to_radians(), pitch)
    });
    Ok(MultiValue::new())
}

fn tilt_units(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let units = args.cast_number(1)?.trunc();
    let constrained = std::cell::Cell::new(false);
    turn_about_focus(s, id, |yaw, pitch| {
        let wanted = pitch.to_degrees() + units * 10.0;
        let given = wanted.clamp(-TILT_LIMIT, TILT_LIMIT);
        constrained.set(given != wanted);
        (yaw, given.to_radians())
    });
    results(lua, s, &[Value::Bool(constrained.get())])
}

/// It never did anything on a computer, and the panning it chose for phones is gone.
fn set_pan_mode(_: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    Ok(MultiValue::new())
}

fn interpolate(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (to, focus) = (args.cast_cframe(1)?, args.cast_cframe(2)?);
    let seconds = args.cast_number(3)?;
    if !is_scriptable(s, id) {
        return fail("Camera:Interpolate works only while CameraType is Scriptable");
    }
    let (from, before) = {
        let model = s.model.borrow();
        let at = |name: &str| model.read(id).cframe(name).unwrap_or(CFrame::IDENTITY);
        (at("CFrame"), at("Focus"))
    };
    let mut travels = s.camera.travels.borrow_mut();
    travels.retain(|travel| travel.camera != id);
    travels.push(Travel {
        camera: id,
        from,
        to,
        focus: [before, focus],
        seconds,
        passed: 0.0,
    });
    Ok(MultiValue::new())
}

fn zoom_to_extents(_: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (middle, size) = (args.cast_cframe(1)?, args.cast_vector3(2)?);
    let mut at = lens(s, &s.model.borrow(), id);
    let position = at.fitting(&middle, size);
    let mut model = s.model.borrow_mut();
    if let Some(own) = model.read(id).cframe("CFrame") {
        at.cframe = own;
        at.cframe.position = position;
        let _ = model.set(id, "CFrame", Value::CFrame(at.cframe));
    }
    Ok(MultiValue::new())
}
