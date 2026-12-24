//! `GeometryService`, and `BasePart`'s own older methods of the same names.

use std::rc::Rc;

use mlua::{IntoLua, IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_mesh::Join;
use placewright_solid::{
    constraints_to_preserve, sites, substitute_geometry, Around, Fragments, Keep, Kept, Made,
    Options, Welds, Work,
};

use super::{add_waiting, flag, item, number, options, table, Try, GEOMETRY, PART};
use crate::instance::instances;
use crate::runtime::call::{add_methods, cannot_cast, fail, instance_of, missing, or_fail, Args};
use crate::runtime::signal::flush_if_immediate;
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::world::params::listed;

const UNION: &str = placewright_core::union::CLASS;
const JOINS: [(&str, Join); 3] = [
    ("UnionAsync", Join::Union),
    ("SubtractAsync", Join::Subtract),
    ("IntersectAsync", Join::Intersect),
];

pub(super) const METHODS: &[(&str, &str)] = &[
    ("UnionAsync", PART),
    ("SubtractAsync", PART),
    ("IntersectAsync", PART),
    ("UnionAsync", GEOMETRY),
    ("SubtractAsync", GEOMETRY),
    ("IntersectAsync", GEOMETRY),
    ("SplitApartAsync", GEOMETRY),
    ("SweepPartAsync", GEOMETRY),
    ("FragmentAsync", GEOMETRY),
    ("GenerateFragmentSites", GEOMETRY),
    ("CalculateConstraintsToPreserve", GEOMETRY),
    ("SubstituteGeometry", UNION),
];

pub(super) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let both = &[PART, GEOMETRY];
    add_waiting(lua, shared, raw, JOINS[0].0, both, |s, id, args| {
        join(s, id, args, JOINS[0].1)
    })?;
    add_waiting(lua, shared, raw, JOINS[1].0, both, |s, id, args| {
        join(s, id, args, JOINS[1].1)
    })?;
    add_waiting(lua, shared, raw, JOINS[2].0, both, |s, id, args| {
        join(s, id, args, JOINS[2].1)
    })?;
    let own = &[GEOMETRY];
    add_waiting(lua, shared, raw, "SplitApartAsync", own, split)?;
    add_waiting(lua, shared, raw, "SweepPartAsync", own, sweep)?;
    add_waiting(lua, shared, raw, "FragmentAsync", own, fragment)?;
    add_methods(
        lua,
        shared,
        raw,
        GEOMETRY,
        &[
            ("GenerateFragmentSites", generate_sites),
            ("CalculateConstraintsToPreserve", preserve),
        ],
    )?;
    add_methods(
        lua,
        shared,
        raw,
        UNION,
        &[("SubstituteGeometry", substitute)],
    )
}

fn part(args: &Args, index: usize) -> mlua::Result<InstanceId> {
    match args.optional_instance(index)? {
        Some(part) => Ok(part),
        None => missing(index),
    }
}

/// The parts made, as a list.
fn list(lua: &Lua, s: &Shared, made: &[Made]) -> mlua::Result<LuaValue> {
    let parts: Vec<InstanceId> = made.iter().map(|made| made.part).collect();
    instances(lua, s, &parts)?.into_lua(lua)
}

/// The parts made, each with the number of what it is of.
fn numbered(lua: &Lua, s: &Shared, made: &[Made]) -> mlua::Result<LuaValue> {
    let list = lua.create_table_with_capacity(made.len(), 0)?;
    for made in made {
        let entry = lua.create_table()?;
        entry.raw_set("Instance", s.instance(lua, made.part)?)?;
        entry.raw_set("Index", made.index + 1)?;
        list.raw_push(entry)?;
    }
    list.into_lua(lua)
}

fn join(s: &Shared, id: InstanceId, args: &Args, how: Join) -> mlua::Result<Try> {
    if s.model.borrow().is_a(id, GEOMETRY) == Ok(true) {
        let (main, others) = (part(args, 1)?, listed(args.get(2))?);
        let options = options(s, args.get(3))?;
        let work = or_fail(Work::join(&s.model.borrow(), main, &others, how, options))?;
        return Ok(Box::new(move |lua, s| {
            let made = or_fail(work.run(&mut s.model.borrow_mut()))?;
            made.map(|made| list(lua, s, &made)).transpose()
        }));
    }
    let others = listed(args.get(1))?;
    let options = Options {
        collision: item(s, args.get(2), "CollisionFidelity")?,
        render: item(s, args.get(3), "RenderFidelity")?,
        split: false,
        in_place: false,
        ..Options::default()
    };
    let model = s.model.borrow();
    if [id]
        .iter()
        .chain(&others)
        .any(|id| model.read(*id).is("MeshPart"))
    {
        return fail("a MeshPart can only be used with the methods of GeometryService");
    }
    let work = or_fail(Work::join(&model, id, &others, how, options))?;
    Ok(Box::new(move |lua, s| {
        let made = or_fail(work.run(&mut s.model.borrow_mut()))?;
        let Some(made) = made else {
            return Ok(None);
        };
        match made.first() {
            Some(made) => s.instance(lua, made.part).map(Some),
            None => fail("the operation would leave nothing"),
        }
    }))
}

fn split(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let (parts, options) = (listed(args.get(1))?, options(s, args.get(2))?);
    let work = or_fail(Work::split(&s.model.borrow(), &parts, options))?;
    Ok(Box::new(move |lua, s| {
        let made = or_fail(work.run(&mut s.model.borrow_mut()))?;
        made.map(|made| numbered(lua, s, &made)).transpose()
    }))
}

fn sweep(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let part = part(args, 1)?;
    let LuaValue::Table(given) = args.get(2) else {
        return cannot_cast(args.get(2), "Array");
    };
    let mut through = Vec::new();
    for value in given.sequence_values::<LuaValue>() {
        let value = value?;
        match from_lua(&value) {
            Ok(Value::CFrame(frame)) => through.push(frame),
            _ => return cannot_cast(&value, "CoordinateFrame"),
        }
    }
    let options = options(s, args.get(3))?;
    let work = or_fail(Work::sweep(&s.model.borrow(), part, through, options))?;
    Ok(Box::new(move |lua, s| {
        let made = or_fail(work.run(&mut s.model.borrow_mut()))?;
        let Some(made) = made else {
            return Ok(None);
        };
        match made.first() {
            Some(made) => s.instance(lua, made.part).map(Some),
            None => fail("the sweep has no volume"),
        }
    }))
}

fn point(value: &LuaValue) -> mlua::Result<[f32; 3]> {
    match from_lua(value) {
        Ok(Value::Vector3(at)) if at.iter().all(|n| n.is_finite()) => Ok(at),
        _ => cannot_cast(value, "Vector3"),
    }
}

fn fragment(s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<Try> {
    let part = part(args, 1)?;
    let LuaValue::Table(given) = args.get(2) else {
        return cannot_cast(args.get(2), "Array");
    };
    let (mut groups, mut is_grouped) = (Vec::new(), false);
    for value in given.sequence_values::<LuaValue>() {
        let value = value?;
        let LuaValue::Table(inner) = &value else {
            groups.push(vec![point(&value)?]);
            continue;
        };
        is_grouped = true;
        let mut group = Vec::new();
        for value in inner.sequence_values::<LuaValue>() {
            group.push(point(&value?)?);
        }
        groups.push(group);
    }
    let options = options(s, args.get(3))?;
    let model = s.model.borrow();
    let work = or_fail(Fragments::new(&model, part, &groups, is_grouped, options))?;
    Ok(Box::new(move |lua, s| {
        let made = or_fail(work.run(&mut s.model.borrow_mut()))?;
        made.map(|made| numbered(lua, s, &made)).transpose()
    }))
}

fn generate_sites(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let part = part(args, 1)?;
    let (mut spacing, mut around) = (None, None);
    if let Some(table) = table(args.get(2))? {
        spacing = number(table, "SiteSpacing")?.map(|n| n as f32);
        let origin = match table.raw_get::<LuaValue>("Origin")? {
            LuaValue::Nil => None,
            given => Some(point(&given)?),
        };
        around = match (origin, number(table, "Radius")?) {
            (Some(origin), Some(radius)) => Some(Around {
                origin,
                radius: radius as f32,
            }),
            (None, None) => None,
            _ => return fail("Origin and Radius have to be given together"),
        };
    }
    let mut random = || crate::values::random::below(s, 1 << 32) as f64 / (1_u64 << 32) as f64;
    let found = or_fail(sites(&s.model.borrow(), part, spacing, around, &mut random))?;
    let list = lua.create_table()?;
    let vector = |at: &[f32; 3]| s.to_lua(lua, &Value::Vector3(*at));
    if let Some(outside) = found.outside {
        let rest = lua.create_table_with_capacity(outside.len(), 0)?;
        for at in &outside {
            rest.raw_push(vector(at)?)?;
        }
        list.raw_push(rest)?;
    }
    for at in &found.each {
        list.raw_push(vector(at)?)?;
    }
    list.into_lua_multi(lua)
}

/// The keys the public reference gives a `NoCollisionConstraint`'s entry, and those the
/// public guide's sample reads.
const NO_COLLISION: [[&str; 3]; 2] = [
    [
        "NoCollisionConstraintParent",
        "NoCollisionConstraintPart0",
        "NoCollisionConstraintPart1",
    ],
    ["NoCollisionParent", "NoCollisionPart0", "NoCollisionPart1"],
];

fn preserve(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let (source, made) = (part(args, 1)?, listed(args.get(2))?);
    let mut keep = Keep::default();
    if let Some(table) = table(args.get(3))? {
        keep.tolerance = number(table, "tolerance")?.unwrap_or(keep.tolerance);
        let name = "dropAttachmentsWithoutConstraints";
        keep.drops_unused = flag(table, name, keep.drops_unused)?;
        let welds = table.raw_get("weldConstraintPreserve")?;
        keep.welds = match item(s, &welds, "WeldConstraintPreserve")? {
            Some(Value::Enum(item)) if item.value == 0 => Welds::All,
            Some(Value::Enum(item)) if item.value == 1 => Welds::None,
            _ => Welds::Touching,
        };
    }
    let kept = or_fail(constraints_to_preserve(
        &s.model.borrow(),
        source,
        &made,
        keep,
    ))?;
    let list = lua.create_table_with_capacity(kept.len(), 0)?;
    for kept in kept {
        let entry = lua.create_table()?;
        let set = |key: &str, id: Option<InstanceId>| match id {
            Some(id) => entry.raw_set(key, s.instance(lua, id)?),
            None => Ok(()),
        };
        match kept {
            Kept::Attachment {
                attachment,
                constraint,
                to,
            } => {
                set("Attachment", Some(attachment))?;
                set("Constraint", constraint)?;
                set("AttachmentParent", to)?;
                set("ConstraintParent", to.filter(|_| constraint.is_some()))?;
            }
            Kept::Weld { weld, to, ends } => {
                set("WeldConstraint", Some(weld))?;
                set("WeldConstraintParent", to)?;
                set("WeldConstraintPart0", ends[0])?;
                set("WeldConstraintPart1", ends[1])?;
            }
            Kept::NoCollision {
                constraint,
                to,
                ends,
            } => {
                set("NoCollisionConstraint", Some(constraint))?;
                for [parent, one, two] in NO_COLLISION {
                    set(parent, to)?;
                    set(one, ends[0])?;
                    set(two, ends[1])?;
                }
            }
        }
        list.raw_push(entry)?;
    }
    list.into_lua_multi(lua)
}

fn substitute(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let source = match instance_of(args.get(1)) {
        Some(source) => source,
        None => return cannot_cast(args.get(1), "Instance"),
    };
    or_fail(substitute_geometry(&mut s.model.borrow_mut(), id, source))?;
    flush_if_immediate(s);
    ().into_lua_multi(lua)
}
