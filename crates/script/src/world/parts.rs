//! What a `BasePart` says of itself as a thing that moves, and what may be done to it:
//! its mass and its assembly's, pushes, what touches and what holds it.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use placewright_classdata::opaque;
use placewright_core::collision::{group_of, CollisionGroups};
use placewright_core::value::vector::{add, cross, sub};
use placewright_core::value::CFrame;
use placewright_core::world::{Impulse, PartWorld};
use placewright_core::{touch, DataModel, EnumKey, InstanceId, Value};
use rbx_types::{Faces, Variant};

use crate::runtime::call::{add_methods, cannot_cast, fail, missing, or_fail, Args, Method};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;

const CLASS: &str = "BasePart";

const LIST: [(&str, Method); 19] = [
    ("GetMass", get_mass),
    ("getMass", get_mass),
    ("ApplyImpulse", apply_impulse),
    ("ApplyImpulseAtPosition", apply_impulse_at),
    ("ApplyAngularImpulse", apply_angular_impulse),
    ("AngularAccelerationToTorque", acceleration_to_torque),
    ("TorqueToAngularAcceleration", torque_to_acceleration),
    ("GetVelocityAtPosition", velocity_at),
    ("GetTouchingParts", touching),
    ("GetConnectedParts", connected),
    ("GetJoints", joints),
    ("GetNoCollisionConstraints", no_collision_constraints),
    ("GetRootPart", root_part),
    ("IsGrounded", is_grounded),
    ("CanCollideWith", can_collide_with),
    ("GetClosestPointOnSurface", closest_point),
    ("GetRenderCFrame", render_cframe),
    ("Resize", resize),
    ("resize", resize),
];

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    LIST.iter().map(|(name, _)| (*name, CLASS))
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, CLASS, &LIST)
}

/// Asks the host's world, if there is one.
pub(crate) fn ask<R>(s: &Shared, ask: impl FnOnce(&dyn PartWorld, &DataModel) -> R) -> Option<R> {
    let world = s.world.host()?;
    let model = s.model.borrow();
    Some(ask(&*world, &model))
}

fn vector(lua: &Lua, s: &Shared, v: [f32; 3]) -> mlua::Result<MultiValue> {
    s.to_lua(lua, &Value::Vector3(v))?.into_lua_multi(lua)
}

fn position(model: &DataModel, part: InstanceId) -> [f32; 3] {
    let at = model.read(part).cframe("CFrame");
    at.map_or([0.0; 3], |at| at.position)
}

/// How an assembly moves and turns, as its root part tells.
fn moving(model: &DataModel, root: InstanceId) -> [[f32; 3]; 2] {
    ["AssemblyLinearVelocity", "AssemblyAngularVelocity"]
        .map(|name| model.read(root).finite_vector(name).unwrap_or_default())
}

/// How fast a turn takes a point round the centre of mass.
fn carried(spin: [f32; 3], point: [f32; 3], center: [f32; 3]) -> [f32; 3] {
    cross(spin, sub(point, center))
}

// ----- Properties -----

/// A property of a part or a joint that is worked out when it is read, and not kept.
pub(crate) fn worked_out(s: &Shared, id: InstanceId, key: &str) -> Option<Value> {
    const OF_PARTS: [&str; 18] = [
        "AssemblyMass",
        "AssemblyCenterOfMass",
        "AssemblyRootPart",
        "AssemblyLinearVelocity",
        "AssemblyAngularVelocity",
        "Velocity",
        "RotVelocity",
        "Mass",
        "CenterOfMass",
        "CurrentPhysicalProperties",
        "SpecificGravity",
        "Friction",
        "Elasticity",
        "ExtentsCFrame",
        "ExtentsSize",
        "ResizeIncrement",
        "ResizeableFaces",
        "CollisionGroupId",
    ];
    if key == "AreHingesDetected" {
        let count = ask(s, |world, model| world.hinges(model, id));
        return count.map(|count| Value::Int(count as i64));
    }
    let is = |class: &str| s.model.borrow().is_a(id, class) == Ok(true);
    if key == "Active" && is("JointInstance") {
        let works = ask(s, |world, model| {
            let part = model.read(id).instance("Part0")?;
            let joints = world.joints_of(model, part);
            Some(joints.iter().any(|(joint, _)| *joint == id))
        });
        return Some(Value::Bool(works.flatten().unwrap_or(false)));
    }
    if key == "DistributedGameTime" && is("Workspace") {
        return Some(Value::Number(s.scheduler.borrow().time()));
    }
    if !OF_PARTS.contains(&key) || !is(CLASS) {
        return None;
    }
    let number = |n: f32| Value::Number(f64::from(n));
    let mass = || ask(s, |world, model| world.mass_of(model, id)).flatten();
    let assembly = || ask(s, |world, model| world.assembly(model, id)).flatten();
    let surface = || ask(s, |world, model| world.surface_of(model, id)).flatten();
    let model = s.model.borrow();
    Some(match key {
        "AssemblyMass" => number(match assembly() {
            Some(assembly) => assembly.mass,
            None => mass().map_or(0.0, |(mass, _)| mass),
        }),
        "AssemblyCenterOfMass" => Value::Vector3(match assembly() {
            Some(assembly) => assembly.center,
            None => position(&model, id),
        }),
        "AssemblyRootPart" => Value::Instance(assembly().map(|assembly| assembly.root)),
        "Velocity" => {
            let assembly = assembly()?;
            let [linear, spin] = moving(&model, assembly.root);
            Value::Vector3(add(
                linear,
                carried(spin, position(&model, id), assembly.center),
            ))
        }
        "AssemblyLinearVelocity" | "AssemblyAngularVelocity" | "RotVelocity" => {
            // Every part of an assembly says how the whole of it moves.
            let root = assembly()?.root;
            if root == id {
                return None;
            }
            model.get(root, key).ok()?
        }
        "Mass" => number(mass()?.0),
        "CenterOfMass" => Value::Vector3(mass()?.1),
        "CurrentPhysicalProperties" => Value::PhysicalProperties(Some(surface()?)),
        "SpecificGravity" => number(surface()?.density),
        "Friction" => number(surface()?.friction),
        "Elasticity" => number(surface()?.elasticity),
        "ExtentsCFrame" => model.get(id, "CFrame").ok()?,
        "ExtentsSize" => model.get(id, "Size").ok()?,
        "ResizeIncrement" => Value::Number(f64::from(increment(&model, id))),
        "ResizeableFaces" => {
            let truss = model.is_a(id, "TrussPart") == Ok(true);
            let size = model.read(id).vector("Size").unwrap_or_default();
            opaque(&Variant::Faces(if truss {
                match longest(size) {
                    0 => Faces::RIGHT.union(Faces::LEFT),
                    1 => Faces::TOP.union(Faces::BOTTOM),
                    _ => Faces::BACK.union(Faces::FRONT),
                }
            } else {
                Faces::all()
            }))
        }
        "CollisionGroupId" => {
            let groups = CollisionGroups::of_workspace(&model);
            let number = groups.number(&group_of(&model, id));
            Value::Number(number.map_or(-1.0, f64::from))
        }
        _ => return None,
    })
}

/// The axis a size is longest along; the upright one of two as long.
fn longest(size: [f32; 3]) -> usize {
    [1, 0, 2]
        .into_iter()
        .reduce(|best, axis| if size[axis] > size[best] { axis } else { best })
        .unwrap_or(1)
}

fn increment(model: &DataModel, part: InstanceId) -> i32 {
    if model.is_a(part, "TrussPart") == Ok(true) {
        2
    } else {
        1
    }
}

/// Sets a property of a part that is of more than the part: true if it did.
///
/// A part put somewhere by its `CFrame` takes its assembly along, and by its `Position`
/// or its turn alone goes on its own. A velocity is the whole assembly's: of its centre of
/// mass by the newer names, and of its root part's middle by the older ones, whichever part
/// is told.
pub(crate) fn set(s: &Shared, id: InstanceId, key: &str, value: &Value) -> mlua::Result<bool> {
    const KEYS: [&str; 10] = [
        "CFrame",
        "Position",
        "Orientation",
        "Rotation",
        "AssemblyLinearVelocity",
        "AssemblyAngularVelocity",
        "Velocity",
        "RotVelocity",
        "CollisionGroup",
        "CollisionGroupId",
    ];
    if !KEYS.contains(&key) || s.model.borrow().is_a(id, CLASS) != Ok(true) {
        return Ok(false);
    }
    match (key, value) {
        ("CFrame", Value::CFrame(to)) => {
            let others = ask(s, |world, model| world.moved_along(model, id, to));
            let mut model = s.model.borrow_mut();
            or_fail(model.set(id, key, value.clone()))?;
            for (part, at) in others.unwrap_or_default() {
                or_fail(model.set_quietly(part, key, Value::CFrame(at)))?;
            }
        }
        ("Position" | "Orientation" | "Rotation", _) => {
            or_fail(s.model.borrow_mut().set(id, key, value.clone()))?;
            if let Some(world) = s.world.host() {
                world.reseat(id);
            }
        }
        ("CollisionGroup", Value::String(name)) => {
            if name.is_empty() || name.chars().count() > 100 {
                return fail("A collision group's name has from 1 to 100 characters");
            }
            or_fail(s.model.borrow_mut().set(id, key, value.clone()))?;
        }
        ("CollisionGroupId", Value::Number(number)) => {
            let mut model = s.model.borrow_mut();
            let groups = CollisionGroups::of_workspace(&model);
            let last = placewright_core::collision::MOST as f64 - 1.0;
            let number = number.clamp(0.0, last) as u8;
            let Some(group) = groups.group(number) else {
                return fail(format!("No collision group has the number {number}"));
            };
            let name = Value::string(&*group.name);
            or_fail(model.set(id, "CollisionGroup", name))?;
        }
        (_, Value::Vector3(_)) => {
            let assembly = ask(s, |world, model| world.assembly(model, id)).flatten();
            let mut model = s.model.borrow_mut();
            let mut told = vec![(key, value.clone())];
            if let (Some(assembly), Value::Vector3(to)) = (&assembly, value) {
                let root = position(&model, assembly.root);
                let [linear, spin] = moving(&model, assembly.root);
                let about = |spin| carried(spin, root, assembly.center);
                match key {
                    "Velocity" => told[0].1 = Value::Vector3(sub(*to, about(spin))),
                    "RotVelocity" if root != assembly.center => {
                        let linear = add(linear, sub(about(spin), about(*to)));
                        told.push(("Velocity", Value::Vector3(linear)));
                    }
                    _ => {}
                }
            }
            let members = assembly.map(|assembly| assembly.members);
            let others: Vec<InstanceId> = members.unwrap_or_default();
            for (key, value) in told {
                or_fail(model.set(id, key, value.clone()))?;
                for part in others.iter().filter(|part| **part != id) {
                    or_fail(model.set_quietly(*part, key, value.clone()))?;
                }
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Has the touches of a part told, for a script that starts to listen to a signal of
/// it, or of a `Humanoid` for its limbs. One that may not be touched cannot be
/// listened to.
pub(crate) fn listen(s: &Shared, id: InstanceId, signal: &str) -> mlua::Result<()> {
    if !touch::SIGNALS.contains(&signal) {
        return Ok(());
    }
    let mut model = s.model.borrow_mut();
    if model.is_a(id, CLASS) == Ok(true) {
        if !model.read(id).flag("CanTouch", true) {
            return fail(format!(
                "{signal} cannot be connected to: CanTouch of the part is false"
            ));
        }
        return or_fail(touch::listen(&mut model, id));
    }
    if model.is_a(id, "Humanoid") == Ok(true) {
        let character = model.parent(id).ok().flatten();
        let limbs = character.and_then(|character| model.children(character).ok());
        for limb in limbs.unwrap_or_default() {
            let is = |class: &str| model.is_a(limb, class) == Ok(true);
            if is(CLASS) && model.read(limb).flag("CanTouch", true) {
                or_fail(touch::listen(&mut model, limb))?;
            }
        }
    }
    Ok(())
}

// ----- Methods -----

fn get_mass(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let mass = ask(s, |world, model| world.mass_of(model, id)).flatten();
    let mass = mass.map_or(0.0, |(mass, _)| mass);
    f64::from(mass).into_lua_multi(lua)
}

fn push(lua: &Lua, s: &Shared, id: InstanceId, impulse: Impulse) -> mlua::Result<MultiValue> {
    if let Some(world) = s.world.host() {
        world.push(&mut s.model.borrow_mut(), id, impulse);
    }
    ().into_lua_multi(lua)
}

fn apply_impulse(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    push(lua, s, id, Impulse::Middle(args.cast_vector3(1)?))
}

fn apply_impulse_at(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let impulse = Impulse::At(args.cast_vector3(1)?, args.cast_vector3(2)?);
    push(lua, s, id, impulse)
}

fn apply_angular_impulse(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    push(lua, s, id, Impulse::Turn(args.cast_vector3(1)?))
}

/// The second argument of the two calls about torque: how the assembly turns.
fn turning(args: &Args) -> mlua::Result<[f32; 3]> {
    if args.get(2).is_nil() {
        Ok([0.0; 3])
    } else {
        args.cast_vector3(2)
    }
}

/// The torque that keeps a turning assembly from wobbling: what turning takes of it.
fn wobble(world: &dyn PartWorld, model: &DataModel, id: InstanceId, spin: [f32; 3]) -> [f32; 3] {
    let momentum = world.torque(model, id, spin, false);
    cross(spin, momentum.unwrap_or_default())
}

fn acceleration_to_torque(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (faster, spin) = (args.cast_vector3(1)?, turning(args)?);
    let torque = ask(s, |world, model| {
        let torque = world.torque(model, id, faster, false)?;
        Some(add(torque, wobble(world, model, id, spin)))
    });
    vector(lua, s, torque.flatten().unwrap_or([f32::INFINITY; 3]))
}

fn torque_to_acceleration(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (torque, spin) = (args.cast_vector3(1)?, turning(args)?);
    let faster = ask(s, |world, model| {
        let torque = sub(torque, wobble(world, model, id, spin));
        world.torque(model, id, torque, true)
    });
    vector(lua, s, faster.flatten().unwrap_or_default())
}

fn velocity_at(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?;
    let velocity = ask(s, |world, model| world.velocity_at(model, id, point));
    vector(lua, s, velocity.unwrap_or_default())
}

fn many(lua: &Lua, s: &Shared, found: Option<Vec<InstanceId>>) -> mlua::Result<MultiValue> {
    crate::instance::instances(lua, s, &found.unwrap_or_default())?.into_lua_multi(lua)
}

fn touching(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    many(lua, s, ask(s, |world, model| world.touching(model, id)))
}

fn connected(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let through = matches!(args.get(1), mlua::Value::Boolean(true));
    let found = ask(s, |world, model| world.connected(model, id, through));
    many(lua, s, found)
}

fn joints(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    joints_that(lua, s, id, false)
}

fn no_collision_constraints(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    joints_that(lua, s, id, true)
}

fn joints_that(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    parts_only: bool,
) -> mlua::Result<MultiValue> {
    let found = ask(s, |world, model| {
        let joints = world.joints_of(model, id).into_iter();
        let wanted = joints.filter(|(_, only)| *only == parts_only);
        wanted.map(|(joint, _)| joint).collect()
    });
    many(lua, s, found)
}

fn root_part(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    match ask(s, |world, model| world.assembly(model, id)).flatten() {
        Some(assembly) => s.instance(lua, assembly.root)?.into_lua_multi(lua),
        None => mlua::Value::Nil.into_lua_multi(lua),
    }
}

fn is_grounded(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let grounded = ask(s, |world, model| world.is_grounded(model, id));
    grounded.unwrap_or(false).into_lua_multi(lua)
}

fn can_collide_with(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let Some(two) = args.optional_instance(1)? else {
        return missing(1);
    };
    let kept_apart = ask(s, |world, model| {
        let joints = world.joints_of(model, id).into_iter();
        let mut passing = joints.filter(|(_, only)| *only);
        passing.any(|(joint, _)| {
            let ends = ["Part0", "Part1"].map(|name| model.read(joint).instance(name));
            ends.contains(&Some(two))
        })
    });
    let model = s.model.borrow();
    if model.is_a(two, CLASS) != Ok(true) {
        return cannot_cast(args.get(1), CLASS);
    }
    let groups = CollisionGroups::of_workspace(&model);
    let collides = [id, two]
        .iter()
        .all(|part| model.read(*part).flag("CanCollide", true))
        && groups.collidable(&group_of(&model, id), &group_of(&model, two))
        && !kept_apart.unwrap_or(false);
    collides.into_lua_multi(lua)
}

fn closest_point(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?;
    let nearest = ask(s, |world, model| world.nearest_point(model, id, point));
    vector(lua, s, nearest.flatten().unwrap_or(point))
}

fn render_cframe(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let frame = or_fail(s.model.borrow().get(id, "CFrame"))?;
    s.to_lua(lua, &frame)?.into_lua_multi(lua)
}

/// `Resize`: moves one face of the part out by whole studs, or in, and says whether it
/// could.
fn resize(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let given = args.get(1);
    let face = {
        let model = s.model.borrow();
        let classes = model.class_db();
        let item = match from_lua(given) {
            Ok(Value::Enum(item)) if &*item.enum_name == "NormalId" => Some(item.value),
            Ok(Value::Number(n)) => Some(n as u32),
            Ok(Value::String(name)) => classes
                .enum_item("NormalId", EnumKey::Name(&name))
                .map(|item| item.value),
            _ => None,
        };
        item.filter(|item| *item < 6)
    };
    let Some(face) = face else {
        return if given.is_nil() {
            missing(1)
        } else {
            cannot_cast(given, "NormalId")
        };
    };
    let by = args.cast_number(2)?.trunc() as f32;
    let changed = {
        let mut model = s.model.borrow_mut();
        let read = model.read(id);
        let (Some(mut size), Some(frame)) = (read.vector("Size"), read.cframe("CFrame")) else {
            return false.into_lua_multi(lua);
        };
        let axis = (face % 3) as usize;
        let step = increment(&model, id) as f32;
        let by = (by / step).trunc() * step;
        let truss = step > 1.0 && axis != longest(size);
        if by == 0.0 || truss || size[axis] + by < step.min(size[axis]) {
            false
        } else {
            size[axis] += by;
            // Right, Top and Back are the faces towards the axes.
            let mut out = [0.0; 3];
            out[axis] = if face < 3 { by / 2.0 } else { -by / 2.0 };
            let moved = frame.times(&CFrame::from_position(out));
            or_fail(model.set(id, "Size", Value::Vector3(size)))?;
            or_fail(model.set(id, "CFrame", Value::CFrame(moved)))?;
            true
        }
    };
    if changed {
        flush_if_immediate(s);
    }
    changed.into_lua_multi(lua)
}
