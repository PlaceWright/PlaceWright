//! Joining parts by what their surfaces are, and breaking what joins them: `MakeJoints`
//! and `BreakJoints`, and `Workspace`'s calls for a list of parts. With them the other
//! calls of `Workspace` about the simulation.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table};
use placewright_core::value::vector::{dot, scale, sub};
use placewright_core::value::CFrame;
use placewright_core::world::{Filter, Overlap, Probe};
use placewright_core::{DataModel, InstanceId, Value};

use crate::runtime::call::{add_methods, or_fail, Args, Method};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::world::params::listed;

const BOTH: [(&str, Method); 4] = [
    ("BreakJoints", break_all),
    ("breakJoints", break_all),
    ("MakeJoints", make_all),
    ("makeJoints", make_all),
];

const WORKSPACE: [(&str, Method); 6] = [
    ("JoinToOutsiders", join_to_outsiders),
    ("UnjoinFromOutsiders", unjoin_from_outsiders),
    ("GetNumAwakeParts", awake),
    ("GetPhysicsThrottling", throttling),
    ("GetRealPhysicsFPS", rate),
    ("PGSIsEnabled", is_solved),
];

/// The methods this module adds, and the class each belongs to.
pub(crate) fn methods() -> impl Iterator<Item = (&'static str, &'static str)> {
    let both = BOTH
        .iter()
        .flat_map(|(name, _)| [(*name, "BasePart"), (*name, "Model")]);
    both.chain(WORKSPACE.iter().map(|(name, _)| (*name, "Workspace")))
}

pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    add_methods(lua, shared, raw, "BasePart", &BOTH)?;
    add_methods(lua, shared, raw, "Model", &BOTH)?;
    add_methods(lua, shared, raw, "Workspace", &WORKSPACE)
}

/// How near two faces are when they touch, in studs, and how nearly they face each
/// other, as the cosine of the angle between.
const TOUCHES: f32 = 0.05;
const FACES: f32 = 0.999;

/// The steps of a second.
const STEPS: f64 = 60.0;

/// The part itself, or the parts of a model.
fn parts_of(s: &Shared, id: InstanceId) -> mlua::Result<Vec<InstanceId>> {
    let model = s.model.borrow();
    let mut all = or_fail(model.descendants(id))?;
    all.insert(0, id);
    all.retain(|id| model.is_a(*id, "BasePart") == Ok(true));
    Ok(all)
}

/// The joints and welds between two parts, with the two.
fn joints(model: &DataModel) -> Vec<(InstanceId, [Option<InstanceId>; 2])> {
    let classes = model.class_db();
    let mut found = Vec::new();
    for class in classes.classes() {
        let name = class.name();
        if !(classes.is_a(name, "JointInstance") || &**name == "WeldConstraint") {
            continue;
        }
        for id in model.instances_of(name) {
            let ends = ["Part0", "Part1"].map(|end| model.read(id).instance(end));
            found.push((id, ends));
        }
    }
    found
}

fn destroy_joints(
    s: &Shared,
    breaks: impl Fn(&[Option<InstanceId>; 2]) -> bool,
) -> mlua::Result<()> {
    {
        let mut model = s.model.borrow_mut();
        for (joint, ends) in joints(&model) {
            if breaks(&ends) {
                or_fail(model.destroy(joint))?;
            }
        }
    }
    flush_if_immediate(s);
    Ok(())
}

fn break_all(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let parts = parts_of(s, id)?;
    destroy_joints(s, |ends| {
        ends.iter().flatten().any(|end| parts.contains(end))
    })?;
    ().into_lua_multi(lua)
}

fn make_all(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    join(s, &parts_of(s, id)?, false, false)?;
    ().into_lua_multi(lua)
}

/// `Enum.JointCreationMode`: every touching surface, those that join, or none.
const MODE_ALL: u32 = 0;
const MODE_NONE: u32 = 2;

fn join_to_outsiders(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let parts = listed(args.get(1))?;
    let mode = match crate::values::from_lua(args.get(2)) {
        Ok(Value::Enum(item)) => item.value,
        Ok(Value::Number(n)) => n as u32,
        _ => MODE_ALL,
    };
    if mode != MODE_NONE {
        join(s, &parts, true, mode == MODE_ALL)?;
    }
    ().into_lua_multi(lua)
}

fn unjoin_from_outsiders(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let parts = listed(args.get(1))?;
    destroy_joints(s, |ends| match ends {
        [Some(one), Some(two)] => parts.contains(one) != parts.contains(two),
        _ => false,
    })?;
    ().into_lua_multi(lua)
}

/// One face of a part: where its middle is, the way it faces, and what it is.
#[derive(Clone, Copy)]
struct Face {
    middle: [f32; 3],
    out: [f32; 3],
    surface: u32,
}

fn faces(model: &DataModel, part: InstanceId) -> Vec<Face> {
    const NAMES: [&str; 6] = ["Right", "Top", "Back", "Left", "Bottom", "Front"];
    let read = model.read(part);
    let (Some(at), Some(size)) = (read.cframe("CFrame"), read.vector("Size")) else {
        return Vec::new();
    };
    let round = placewright_core::part::PartShape::of(model, part);
    let all = NAMES.into_iter().enumerate();
    all.filter(|(n, _)| match round {
        // Only the flat ends of a cylinder join, and nothing of a ball.
        placewright_core::part::PartShape::Ball => false,
        placewright_core::part::PartShape::Cylinder => n % 3 == 0,
        _ => true,
    })
    .map(|(n, name)| {
        let mut out = [0.0; 3];
        out[n % 3] = if n < 3 { 1.0 } else { -1.0 };
        Face {
            middle: at.point_to_world(scale(out, size[n % 3] / 2.0)),
            out: at.vector_to_world(out),
            surface: read.item(&format!("{name}Surface"), 0),
        }
    })
    .collect()
}

/// The first and the last of the surfaces that turn, by those numbers.
const HINGE: u32 = 6;
const STEPPING: u32 = 8;

/// The class of the joint two touching surfaces make, by the numbers of
/// `Enum.SurfaceType`, if they make one.
fn joint_between(one: u32, two: u32) -> Option<&'static str> {
    const GLUE: u32 = 1;
    const WELD: u32 = 2;
    const STUDS: u32 = 3;
    const INLET: u32 = 4;
    const UNIVERSAL: u32 = 5;
    const MOTOR: u32 = 7;
    let has = |surface: u32| one == surface || two == surface;
    let snaps = |surface: u32| matches!(surface, STUDS | INLET | UNIVERSAL);
    if has(HINGE) {
        Some("Rotate")
    } else if has(MOTOR) {
        Some("RotateV")
    } else if has(STEPPING) {
        Some("RotateP")
    } else if has(WELD) {
        Some("Weld")
    } else if has(GLUE) {
        Some("Glue")
    } else if snaps(one) && snaps(two) && (one != two || one == UNIVERSAL) {
        Some("Snap")
    } else {
        None
    }
}

/// Joins parts to those they touch, by their surfaces: to those `outside` the list
/// alone if asked, and whatever the surfaces are if `any`.
fn join(s: &Shared, parts: &[InstanceId], outside: bool, any: bool) -> mlua::Result<()> {
    let Some(world) = s.world.host() else {
        return Ok(());
    };
    let mut wanted: Vec<(&str, [InstanceId; 2], CFrame)> = Vec::new();
    {
        let model = s.model.borrow();
        let held = joints(&model);
        for (index, part) in parts.iter().enumerate() {
            let skip = |other: InstanceId| {
                other == *part
                    || (outside && parts.contains(&other))
                    || parts[..index].contains(&other)
            };
            let filter = Filter::past(&skip, true);
            let Some(at) = model.read(*part).cframe("CFrame") else {
                continue;
            };
            let probe = Probe::Part(*part, None);
            let of = Overlap {
                margin: TOUCHES,
                boxes: false,
                most: usize::MAX,
            };
            let near = world.overlapping(&model, probe, &at, of, &filter);
            for other in near {
                if model.is_a(other, "Terrain") == Ok(true) {
                    continue;
                }
                let joined = held
                    .iter()
                    .any(|(_, ends)| ends.contains(&Some(*part)) && ends.contains(&Some(other)));
                if joined {
                    continue;
                }
                let theirs = faces(&model, other);
                let met = faces(&model, *part).into_iter().find_map(|face| {
                    let meets = |across: &&Face| {
                        dot(face.out, across.out) < -FACES
                            && dot(sub(across.middle, face.middle), face.out).abs() < TOUCHES
                    };
                    let across = theirs.iter().find(meets)?;
                    let by_surface = joint_between(face.surface, across.surface);
                    let class = by_surface.or(any.then_some("Weld"))?;
                    Some((class, face, across))
                });
                if let Some((class, face, theirs)) = met {
                    // A surface that turns is the first part's.
                    let turns = |surface: u32| (HINGE..=STEPPING).contains(&surface);
                    let (first, second, face) = if turns(theirs.surface) && !turns(face.surface) {
                        (other, *part, *theirs)
                    } else {
                        (*part, other, face)
                    };
                    let frame =
                        CFrame::look_along(face.middle, scale(face.out, -1.0), upright(face.out));
                    wanted.push((class, [first, second], frame));
                }
            }
        }
    }
    {
        let mut model = s.model.borrow_mut();
        for (class, [one, two], frame) in wanted {
            let joint = or_fail(model.create_unchecked(class))?;
            let ends = [("Part0", "C0", one), ("Part1", "C1", two)];
            for (part, offset, id) in ends {
                let at = model.read(id).cframe("CFrame").unwrap_or(CFrame::IDENTITY);
                let local = Value::CFrame(at.inverse().times(&frame));
                or_fail(model.set(joint, part, Value::Instance(Some(id))))?;
                or_fail(model.set(joint, offset, local))?;
            }
            or_fail(model.set_parent(joint, Some(one)))?;
        }
    }
    flush_if_immediate(s);
    Ok(())
}

/// A direction across another.
fn upright(out: [f32; 3]) -> [f32; 3] {
    if out[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    }
}

fn awake(lua: &Lua, s: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    let awake = s.world.host().map_or(0, |world| world.awake());
    awake.into_lua_multi(lua)
}

/// The simulation is never slowed below the game.
fn throttling(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    100.into_lua_multi(lua)
}

fn rate(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    STEPS.into_lua_multi(lua)
}

fn is_solved(lua: &Lua, _: &Shared, _: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    true.into_lua_multi(lua)
}
