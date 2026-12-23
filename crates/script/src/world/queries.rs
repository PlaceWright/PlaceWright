//! What `Workspace` and a `WorldModel` say of where parts are: rays and shapes cast,
//! and what is in a place, with the older calls that did the same.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::value::vector::{add, length, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::world::{Overlap, PartHit, Probe, Sending};
use placewright_core::{InstanceId, Value};
use rbx_types::Variant;

use crate::runtime::call::{add_methods, cannot_cast, fail, missing, or_fail, Args, Method};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::values::region::{region3_of, variant};
use crate::world::params::{listed, Kind, Params, ResultRef};

const CLASS: &str = "WorldRoot";

/// The furthest a shape may be cast, in studs.
const FURTHEST: f32 = 1024.0;

/// How much the parts of an older call may overlap and not count as touching, in studs.
const OVERLAP_IGNORED: f64 = 0.0002;

/// The parts the older region calls give unless told another number.
const OLDER_MOST: f64 = 20.0;

const LIST: [(&str, Method); 17] = [
    ("Raycast", raycast),
    ("Blockcast", blockcast),
    ("Spherecast", spherecast),
    ("Shapecast", shapecast),
    ("GetPartBoundsInBox", in_box),
    ("GetPartBoundsInRadius", in_radius),
    ("GetPartsInPart", in_part),
    ("ArePartsTouchingOthers", touching_others),
    ("BulkMoveTo", bulk_move),
    ("FindPartOnRay", on_ray),
    ("findPartOnRay", on_ray),
    ("FindPartOnRayWithIgnoreList", on_ray_past),
    ("FindPartOnRayWithWhitelist", on_ray_among),
    ("FindPartsInRegion3", in_region),
    ("findPartsInRegion3", in_region),
    ("FindPartsInRegion3WithIgnoreList", in_region_past),
    ("FindPartsInRegion3WithWhiteList", in_region_among),
];

const EMPTY: [(&str, Method); 2] = [
    ("IsRegion3Empty", region_empty),
    ("IsRegion3EmptyWithIgnoreList", region_empty_past),
];

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    LIST.iter().chain(&EMPTY).map(|(name, _)| (*name, CLASS))
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, CLASS, &LIST)?;
    add_methods(lua, shared, raw, CLASS, &EMPTY)
}

fn result(lua: &Lua, s: &Shared, hit: Option<PartHit>) -> mlua::Result<MultiValue> {
    let Some(hit) = hit else {
        return LuaValue::Nil.into_lua_multi(lua);
    };
    let material = material_of(s, &hit);
    let result = ResultRef {
        instance: hit.part,
        distance: hit.distance,
        position: hit.point,
        normal: hit.normal,
        material,
    };
    lua.create_userdata(result)?.into_lua_multi(lua)
}

fn material_of(s: &Shared, hit: &PartHit) -> Option<Value> {
    match hit.material {
        Some(item) => Some(Value::enum_item("Material", item)),
        None => s.model.borrow().get(hit.part, "Material").ok(),
    }
}

fn many(lua: &Lua, s: &Shared, found: &[InstanceId]) -> mlua::Result<MultiValue> {
    crate::instance::instances(lua, s, found)?.into_lua_multi(lua)
}

fn ray(
    s: &Shared,
    root: InstanceId,
    origin: [f32; 3],
    direction: [f32; 3],
    params: &Params,
) -> Option<PartHit> {
    let model = s.model.borrow();
    let world = s.world.host()?;
    params.filtered(&model, root, |filter| {
        world.cast(&model, origin, direction, filter)
    })
}

fn raycast(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (origin, direction) = (args.cast_vector3(1)?, args.cast_vector3(2)?);
    let params = Params::of(args.get(3), Kind::Raycast)?;
    result(lua, s, ray(s, id, origin, direction, &params))
}

fn shape(
    lua: &Lua,
    (s, root): (&Shared, InstanceId),
    probe: Probe,
    at: &CFrame,
    direction: [f32; 3],
    params: &Params,
) -> mlua::Result<MultiValue> {
    if !direction.iter().all(|n| n.is_finite()) || length(direction) > FURTHEST {
        return fail(format!(
            "The direction of a shapecast must be at most {FURTHEST} studs long"
        ));
    }
    let hit = {
        let model = s.model.borrow();
        let sending = Sending {
            direction,
            margin: params.margin,
            gradient: params.gradient,
        };
        s.world.host().and_then(|world| {
            params.filtered(&model, root, |filter| {
                world.cast_shape(&model, probe, at, &sending, filter)
            })
        })
    };
    result(lua, s, hit)
}

/// The longest side of a block that may be cast, in studs, and the largest radius of a
/// ball.
const LONGEST_SIDE: f32 = 512.0;
const LARGEST_RADIUS: f32 = 256.0;

fn size_of(given: [f32; 3]) -> mlua::Result<[f32; 3]> {
    if given.iter().all(|n| *n >= 0.0 && *n <= LONGEST_SIDE) {
        Ok(given)
    } else {
        fail(format!(
            "The size of a shape must be from zero to {LONGEST_SIDE} studs along every axis"
        ))
    }
}

fn radius_of(args: &Args, n: usize) -> mlua::Result<f32> {
    let radius = args.cast_number(n)? as f32;
    if radius > 0.0 && radius <= LARGEST_RADIUS {
        Ok(radius)
    } else {
        fail(format!(
            "The radius of a sphere must be above zero and at most {LARGEST_RADIUS} studs"
        ))
    }
}

fn blockcast(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let at = args.cast_cframe(1)?;
    let size = size_of(args.cast_vector3(2)?)?;
    let direction = args.cast_vector3(3)?;
    let params = Params::of(args.get(4), Kind::Raycast)?;
    shape(lua, (s, id), Probe::Block(size), &at, direction, &params)
}

fn spherecast(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let at = CFrame::from_position(args.cast_vector3(1)?);
    let radius = radius_of(args, 2)?;
    let direction = args.cast_vector3(3)?;
    let params = Params::of(args.get(4), Kind::Raycast)?;
    shape(lua, (s, id), Probe::Ball(radius), &at, direction, &params)
}

/// A solid part an argument names.
fn solid(s: &Shared, args: &Args, n: usize) -> mlua::Result<InstanceId> {
    let Some(part) = args.optional_instance(n)? else {
        return missing(n);
    };
    let model = s.model.borrow();
    if model.is_a(part, "BasePart") != Ok(true) {
        return cannot_cast(args.get(n), "BasePart");
    }
    if model.is_a(part, "Terrain") == Ok(true) {
        return fail("Terrain cannot be the part of a query");
    }
    Ok(part)
}

fn shapecast(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let part = solid(s, args, 1)?;
    let direction = args.cast_vector3(2)?;
    let mut params = Params::of(args.get(3), Kind::Raycast)?;
    let at = match args.get(4) {
        LuaValue::Nil => frame_of(s, part),
        _ => args.cast_cframe(4)?,
    };
    let size = match args.get(5) {
        LuaValue::Nil => None,
        _ => Some(size_of(args.cast_vector3(5)?)?),
    };
    params.pass_by(part);
    shape(
        lua,
        (s, id),
        Probe::Part(part, size),
        &at,
        direction,
        &params,
    )
}

fn frame_of(s: &Shared, part: InstanceId) -> CFrame {
    let at = s.model.borrow().read(part).cframe("CFrame");
    at.unwrap_or(CFrame::IDENTITY)
}

fn overlapping(
    (s, root): (&Shared, InstanceId),
    probe: Probe,
    at: &CFrame,
    boxes: bool,
    params: &Params,
    most: usize,
) -> Vec<InstanceId> {
    let model = s.model.borrow();
    let Some(world) = s.world.host() else {
        return Vec::new();
    };
    let of = Overlap {
        margin: params.tolerance,
        boxes,
        most,
    };
    params.filtered(&model, root, |filter| {
        world.overlapping(&model, probe, at, of, filter)
    })
}

fn in_box(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (at, size) = (args.cast_cframe(1)?, args.cast_vector3(2)?);
    let params = Params::of(args.get(3), Kind::Overlap)?;
    let found = overlapping(
        (s, id),
        Probe::Block(size),
        &at,
        true,
        &params,
        params.most(),
    );
    many(lua, s, &found)
}

fn in_radius(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let at = CFrame::from_position(args.cast_vector3(1)?);
    let radius = args.cast_number(2)? as f32;
    let params = Params::of(args.get(3), Kind::Overlap)?;
    let found = overlapping(
        (s, id),
        Probe::Ball(radius),
        &at,
        true,
        &params,
        params.most(),
    );
    many(lua, s, &found)
}

fn in_part(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let part = solid(s, args, 1)?;
    let mut params = Params::of(args.get(2), Kind::Overlap)?;
    params.pass_by(part);
    let at = frame_of(s, part);
    let most = params.most();
    let found = overlapping((s, id), Probe::Part(part, None), &at, false, &params, most);
    many(lua, s, &found)
}

fn touching_others(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let parts = listed(args.get(1))?;
    let ignored = args.number_or(2, OVERLAP_IGNORED)? as f32;
    let mut params = Params::new(Kind::Overlap);
    for part in &parts {
        params.pass_by(*part);
    }
    let touches = parts.iter().any(|part| {
        let at = frame_of(s, *part);
        let size = s.model.borrow().read(*part).finite_vector("Size");
        // What reaches less far into it than is ignored is not met by a smaller one.
        let size = size.map(|size| size.map(|n| (n - 2.0 * ignored).max(0.0)));
        !overlapping((s, id), Probe::Part(*part, size), &at, false, &params, 1).is_empty()
    });
    touches.into_lua_multi(lua)
}

/// `BulkMoveTo`: puts each part where its frame says, without a word to those joined
/// to it.
fn bulk_move(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let parts = listed(args.get(1))?;
    let LuaValue::Table(frames) = args.get(2) else {
        return cannot_cast(args.get(2), "Array");
    };
    let frames = frames
        .sequence_values::<LuaValue>()
        .map(|frame| match from_lua(&frame?) {
            Ok(Value::CFrame(frame)) => Ok(frame),
            _ => fail("BulkMoveTo: every item of the second list must be a CFrame"),
        })
        .collect::<mlua::Result<Vec<CFrame>>>()?;
    if parts.len() != frames.len() {
        return fail("BulkMoveTo: the lists must have the same length");
    }
    {
        let mut model = s.model.borrow_mut();
        for (part, frame) in parts.into_iter().zip(frames) {
            or_fail(model.set(part, "CFrame", Value::CFrame(frame)))?;
        }
    }
    flush_if_immediate(s);
    ().into_lua_multi(lua)
}

// ----- The older calls -----

/// The start and the way of a `Ray`.
fn ray_of(args: &Args, n: usize) -> mlua::Result<([f32; 3], [f32; 3])> {
    let given = args.get(n);
    let value = from_lua(given).ok();
    match value.as_ref().and_then(variant) {
        Some(Variant::Ray(ray)) => Ok((
            [ray.origin.x, ray.origin.y, ray.origin.z],
            [ray.direction.x, ray.direction.y, ray.direction.z],
        )),
        _ if given.is_nil() => missing(n),
        _ => cannot_cast(given, "Ray"),
    }
}

/// What the older rays give: the part, where, which way its surface faces and its
/// material; or nothing, and the end of the ray.
fn older_ray(
    lua: &Lua,
    (s, id): (&Shared, InstanceId),
    args: &Args,
    (list, include): (Vec<InstanceId>, bool),
    ignore_water: usize,
) -> mlua::Result<MultiValue> {
    let (origin, direction) = ray_of(args, 1)?;
    let ignore_water = matches!(args.get(ignore_water), LuaValue::Boolean(true));
    let params = Params::older(list, include, ignore_water);
    let hit = ray(s, id, origin, direction, &params);
    let vector = |v: [f32; 3]| s.to_lua(lua, &Value::Vector3(v));
    match hit {
        Some(hit) => {
            let material = material_of(s, &hit).unwrap_or(Value::Nil);
            (
                s.instance(lua, hit.part)?,
                vector(hit.point)?,
                vector(hit.normal)?,
                s.to_lua(lua, &material)?,
            )
                .into_lua_multi(lua)
        }
        None => {
            let air = Value::enum_item("Material", AIR);
            (
                LuaValue::Nil,
                vector(add(origin, direction))?,
                vector([0.0; 3])?,
                s.to_lua(lua, &air)?,
            )
                .into_lua_multi(lua)
        }
    }
}

/// The number of `Enum.Material.Air`.
const AIR: u32 = 1792;

/// The one instance an older call passes by, if it names one.
fn passed(args: &Args, n: usize) -> mlua::Result<Vec<InstanceId>> {
    Ok(args.optional_instance(n)?.into_iter().collect())
}

fn on_ray(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    older_ray(lua, (s, id), args, (passed(args, 2)?, false), 4)
}

fn on_ray_past(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    older_ray(lua, (s, id), args, (listed(args.get(2))?, false), 4)
}

fn on_ray_among(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    older_ray(lua, (s, id), args, (listed(args.get(2))?, true), 3)
}

fn older_region(
    (s, id): (&Shared, InstanceId),
    args: &Args,
    list: Vec<InstanceId>,
    include: bool,
    most: f64,
) -> mlua::Result<Vec<InstanceId>> {
    let given = args.get(1);
    let corners = from_lua(given).ok().as_ref().and_then(region3_of);
    let Some((low, high)) = corners else {
        return cannot_cast(given, "Region3");
    };
    let middle = scale(add(low, high), 0.5);
    let params = Params::older(list, include, true);
    let probe = Probe::Block(sub(high, low));
    let at = CFrame::from_position(middle);
    Ok(overlapping(
        (s, id),
        probe,
        &at,
        true,
        &params,
        most.max(0.0) as usize,
    ))
}

fn in_region(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let most = args.number_or(3, OLDER_MOST)?;
    many(
        lua,
        s,
        &older_region((s, id), args, passed(args, 2)?, false, most)?,
    )
}

fn in_region_past(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let most = args.number_or(3, OLDER_MOST)?;
    let found = older_region((s, id), args, listed(args.get(2))?, false, most)?;
    many(lua, s, &found)
}

fn in_region_among(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let most = args.number_or(3, OLDER_MOST)?;
    let found = older_region((s, id), args, listed(args.get(2))?, true, most)?;
    many(lua, s, &found)
}

fn region_empty(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let found = older_region((s, id), args, passed(args, 2)?, false, 1.0)?;
    found.is_empty().into_lua_multi(lua)
}

fn region_empty_past(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let found = older_region((s, id), args, listed(args.get(2))?, false, 1.0)?;
    found.is_empty().into_lua_multi(lua)
}
