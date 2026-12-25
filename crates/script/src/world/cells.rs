//! The `Terrain`'s methods from before its voxels held amounts, when each was a cell of a
//! shape, and the copying of a box of voxels. Each reads and writes the voxels there are
//! now, as Studio does; the terrain design records what was measured.

use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{DataModel, EnumKey, InstanceId, Value};
use placewright_terrain::{Grid, Material, Voxel};
use rbx_types::Variant;

use super::terrain::{live, nothing, CLASS, EXTENT};
use crate::instance::set_any;
use crate::runtime::call::{
    add_methods, cannot_cast, fail, instance_of, number_of, or_fail, Args, Method,
};
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::values::region::{variant, vector3int16};

/// The class a copy of a box of voxels is.
const REGION: &str = "TerrainRegion";
/// The lowest and the highest voxel a copy holds, counted as in the terrain it is of.
const LOW: &str = "ExtentsMin";
const HIGH: &str = "ExtentsMax";
/// The voxels, as a `Terrain` stores its own.
const GRID: &str = "SmoothGrid";

/// The methods this module adds, and the class each belongs to.
pub(crate) const METHODS: [(&str, &str); 9] = [
    ("CopyRegion", CLASS),
    ("PasteRegion", CLASS),
    ("GetCell", CLASS),
    ("SetCell", CLASS),
    ("SetCells", CLASS),
    ("GetWaterCell", CLASS),
    ("SetWaterCell", CLASS),
    ("AutowedgeCell", CLASS),
    ("AutowedgeCells", CLASS),
];

/// How much of a voxel a cell of each `Enum.CellBlock` fills, by its number.
const BLOCKS: [u8; 5] = [255, 128, 86, 171, 128];

/// The material a cell of each `Enum.CellMaterial` is made of, by its number.
const MATERIALS: [&str; 18] = [
    "Air",
    "Grass",
    "Sand",
    "Brick",
    "Slate",
    "Asphalt",
    "Concrete",
    "Concrete",
    "Concrete",
    "WoodPlanks",
    "WoodPlanks",
    "Asphalt",
    "Concrete",
    "Pavement",
    "Concrete",
    "Sandstone",
    "Ice",
    "Water",
];

/// The `Enum.CellMaterial` read of a voxel's solid material. Those with none of their own
/// read as `Grass`.
fn cell_material(material: Material) -> &'static str {
    match material.name() {
        "Sand" => "Sand",
        "Brick" => "Brick",
        "Slate" => "Granite",
        "Asphalt" => "Asphalt",
        "Concrete" => "Cement",
        "WoodPlanks" => "WoodPlank",
        "Pavement" => "MossyStone",
        "Sandstone" => "RedPlastic",
        "Ice" => "BluePlastic",
        _ => "Grass",
    }
}

/// The least solid each shape of cell is read of, fullest first. Less is an empty cell.
const SHAPES: [(u8, &str); 4] = [
    (214, "Solid"),
    (129, "InverseCornerWedge"),
    (86, "VerticalWedge"),
    (44, "CornerWedge"),
];

/// Fails if any of the first `n` arguments is missing, naming the last that is, as the
/// engine does.
pub(super) fn expect(args: &Args, n: usize) -> mlua::Result<()> {
    match (1..=n).rev().find(|k| args.get(*k).is_nil()) {
        Some(k) => crate::runtime::call::missing(k),
        None => Ok(()),
    }
}

/// A whole number, a half going away from nought, or a text that reads as a number.
fn integer(args: &Args, n: usize) -> mlua::Result<f64> {
    let given = args.get(n);
    let number = match given {
        LuaValue::String(text) => text.to_string_lossy().trim().parse::<f64>().ok(),
        other => number_of(other),
    };
    match number {
        Some(number) => Ok(number.round()),
        None => cannot_cast(given, "int"),
    }
}

/// The voxel the first three arguments name, which may be past the terrain's reach.
pub(super) fn cell(args: &Args) -> mlua::Result<[i32; 3]> {
    Ok([
        integer(args, 1)? as i32,
        integer(args, 2)? as i32,
        integer(args, 3)? as i32,
    ])
}

fn within(at: [i32; 3]) -> bool {
    at.iter().all(|n| (-EXTENT..EXTENT).contains(n))
}

/// The number of an item of an enum given as an item, its number or its name.
fn item(s: &Shared, args: &Args, n: usize, of: &str) -> mlua::Result<usize> {
    let given = args.get(n);
    let model = s.model.borrow();
    let find = |key: EnumKey| Some(model.class_db().enum_item(of, key)?.value as usize);
    let found = match from_lua(given) {
        Ok(Value::Enum(item)) if &*item.enum_name == of => Some(item.value as usize),
        Ok(Value::Number(x)) if x >= 0.0 => find(EnumKey::Number(x as u32)),
        Ok(Value::Int(x)) => u32::try_from(x).ok().and_then(|x| find(EnumKey::Number(x))),
        Ok(Value::String(name)) => find(EnumKey::Name(&name)),
        _ => None,
    };
    match found {
        Some(found) => Ok(found),
        None => cannot_cast(given, of),
    }
}

/// A box of voxels given as a `Region3int16`, both corners counted in.
fn region16(args: &Args, n: usize) -> mlua::Result<([i32; 3], [i32; 3])> {
    let given = args.get(n);
    match from_lua(given).ok().as_ref().and_then(variant) {
        Some(Variant::Region3int16(r)) => Ok((
            [r.min.x, r.min.y, r.min.z].map(i32::from),
            [r.max.x, r.max.y, r.max.z].map(i32::from),
        )),
        _ => cannot_cast(given, "Region3int16"),
    }
}

fn corner(args: &Args, n: usize) -> mlua::Result<[i32; 3]> {
    let given = args.get(n);
    match from_lua(given).ok().as_ref().and_then(variant) {
        Some(Variant::Vector3int16(v)) => Ok([v.x, v.y, v.z].map(i32::from)),
        _ => cannot_cast(given, "Vector3int16"),
    }
}

// ----- Copies -----

/// The corners of the box a copy holds: one voxel for a copy a script made itself.
fn extents(model: &DataModel, region: InstanceId) -> ([i32; 3], [i32; 3]) {
    let read = |key: &str| match model.read(region).value(key).as_ref().and_then(variant) {
        Some(Variant::Vector3int16(v)) => [v.x, v.y, v.z].map(i32::from),
        _ => [0; 3],
    };
    (read(LOW), read(HIGH))
}

/// What a script reads of a `TerrainRegion`.
pub(crate) fn worked_out(model: &DataModel, id: InstanceId, key: &str) -> Option<Value> {
    if !matches!(key, "SizeInCells" | "IsSmooth") || model.is_a(id, REGION) != Ok(true) {
        return None;
    }
    if key == "IsSmooth" {
        return Some(Value::Bool(true));
    }
    let (low, high) = extents(model, id);
    let size = std::array::from_fn(|a| (high[a] - low[a] + 1) as f32);
    Some(Value::Vector3(size))
}

fn copy_region(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 1)?;
    let (low, high) = region16(args, 1)?;
    if (0..3).any(|a| low[a] > high[a]) {
        return fail("The region can not be empty or inverted.");
    }
    let bytes = {
        let live = live(s, id)?;
        let live = live.borrow();
        live.grid().copy(low, high).encode()
    };
    let region = {
        let mut model = s.model.borrow_mut();
        let region = or_fail(model.create_unchecked(REGION))?;
        let place = |v: [i32; 3]| vector3int16(v.map(|n| n as i16));
        set_any(&mut model, region, LOW, place(low))?;
        set_any(&mut model, region, HIGH, place(high))?;
        set_any(&mut model, region, GRID, Value::Bytes(bytes.into()))?;
        region
    };
    s.to_lua(lua, &Value::Instance(Some(region)))?
        .into_lua_multi(lua)
}

fn paste_region(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    if args.get(3).is_nil() || args.get(2).is_nil() {
        expect(args, 3)?;
    }
    let region = instance_of(args.get(1));
    let region = region.filter(|id| s.model.borrow().is_a(*id, REGION) == Ok(true));
    let Some(region) = region else {
        return fail("region has to be a TerrainRegion");
    };
    let to = corner(args, 2)?;
    let empties = match args.get(3) {
        LuaValue::Boolean(empties) => *empties,
        other => match number_of(other) {
            Some(number) => number != 0.0,
            None => return cannot_cast(other, "bool"),
        },
    };
    let (low, high, stored) = {
        let model = s.model.borrow();
        let (low, high) = extents(&model, region);
        (low, high, model.read(region).bytes(GRID))
    };
    let copied = match stored {
        Some(bytes) if !bytes.is_empty() => match Grid::decode(&bytes) {
            Ok(grid) => grid,
            Err(error) => return fail(error.to_string()),
        },
        _ => Grid::new(),
    };
    let live = live(s, id)?;
    let mut live = live.borrow_mut();
    live.grid_mut()
        .paste(&copied, low, high, to, EXTENT, empties);
    nothing(lua)
}

// ----- Cells -----

fn get_cell(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 3)?;
    let voxel = live(s, id)?.borrow().grid().voxel(cell(args)?);
    let shape = SHAPES.iter().find(|(least, _)| voxel.solid >= *least);
    let (material, block) = match shape {
        Some((_, block)) => (cell_material(voxel.material), *block),
        None if voxel.solid == 0 && voxel.liquid > 0 => ("Water", "Solid"),
        None => ("Empty", "Solid"),
    };
    (
        named(lua, s, "CellMaterial", material)?,
        named(lua, s, "CellBlock", block)?,
        named(lua, s, "CellOrientation", "NegZ")?,
    )
        .into_lua_multi(lua)
}

/// An item of an enum, for a script.
fn named(lua: &Lua, s: &Shared, of: &str, name: &str) -> mlua::Result<LuaValue> {
    let found = {
        let model = s.model.borrow();
        let item = model.class_db().enum_item(of, EnumKey::Name(name));
        item.map(|item| item.value)
    };
    match found {
        Some(value) => s.to_lua(lua, &Value::enum_item(of, value)),
        None => Ok(LuaValue::Nil),
    }
}

/// What a cell of a material and a shape is as a voxel.
fn voxel_of(material: usize, block: usize) -> Voxel {
    let amount = BLOCKS.get(block).copied().unwrap_or(255);
    match MATERIALS.get(material).copied().unwrap_or("Air") {
        "Air" => Voxel::EMPTY,
        "Water" => Voxel {
            liquid: 255,
            ..Voxel::EMPTY
        },
        name => Voxel {
            material: Material::solids()
                .find(|material| material.name() == name)
                .unwrap_or(Material::GRASS),
            solid: amount,
            liquid: 0,
        },
    }
}

fn set_cell(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 6)?;
    let at = cell(args)?;
    let material = item(s, args, 4, "CellMaterial")?;
    let block = item(s, args, 5, "CellBlock")?;
    item(s, args, 6, "CellOrientation")?;
    if within(at) {
        let live = live(s, id)?;
        live.borrow_mut()
            .grid_mut()
            .set(at, voxel_of(material, block));
    }
    nothing(lua)
}

fn set_cells(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 4)?;
    let (low, high) = region16(args, 1)?;
    let material = item(s, args, 2, "CellMaterial")?;
    let block = item(s, args, 3, "CellBlock")?;
    item(s, args, 4, "CellOrientation")?;
    let cells: f64 = (0..3)
        .map(|a| f64::from((high[a] - low[a] + 1).max(0)))
        .product();
    let voxel = voxel_of(material, block);
    if cells > super::terrain::MOST_VOXELS && voxel != Voxel::EMPTY {
        return fail("Region is too large");
    }
    let live = live(s, id)?;
    live.borrow_mut().grid_mut().fill(
        low.map(|n| n.max(-EXTENT)),
        high.map(|n| n.min(EXTENT - 1)),
        voxel,
    );
    nothing(lua)
}

fn get_water_cell(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 3)?;
    let voxel = live(s, id)?.borrow().grid().voxel(cell(args)?);
    (
        voxel.solid == 0 && voxel.liquid > 0,
        named(lua, s, "WaterForce", "None")?,
        named(lua, s, "WaterDirection", "NegX")?,
    )
        .into_lua_multi(lua)
}

fn set_water_cell(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 5)?;
    let at = cell(args)?;
    // Water has had no force or direction since it stopped being made of cells.
    item(s, args, 4, "WaterForce")?;
    item(s, args, 5, "WaterDirection")?;
    if within(at) {
        let full = Voxel {
            liquid: 255,
            ..Voxel::EMPTY
        };
        live(s, id)?.borrow_mut().grid_mut().set(at, full);
    }
    nothing(lua)
}

fn autowedge_cell(lua: &Lua, _: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 3)?;
    cell(args)?;
    false.into_lua_multi(lua)
}

fn autowedge_cells(lua: &Lua, _: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 1)?;
    region16(args, 1)?;
    nothing(lua)
}

/// Adds the methods to the method table.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let list: &[(&'static str, Method)] = &[
        ("CopyRegion", copy_region),
        ("PasteRegion", paste_region),
        ("GetCell", get_cell),
        ("SetCell", set_cell),
        ("SetCells", set_cells),
        ("GetWaterCell", get_water_cell),
        ("SetWaterCell", set_water_cell),
        ("AutowedgeCell", autowedge_cell),
        ("AutowedgeCells", autowedge_cells),
    ];
    add_methods(lua, shared, raw, CLASS, list)
}
