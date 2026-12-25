//! Reading and writing a box of voxels as nested arrays: `ReadVoxels`,
//! `ReadVoxelChannels` and the two that write.

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{InstanceId, Value};
use placewright_terrain::{Grid, Material, Slots, Voxel, SLOTS};

use super::amounts::{ceiling_amount, channel_amount, floor_amount, read_amount};
use super::{live, nothing, region, resolution, Cells, MATERIAL_ENUM};
use crate::runtime::call::{cannot_cast, fail, missing, Args};
use crate::runtime::Shared;
use crate::values::{from_lua, script_type_name};

/// The nested arrays of one channel, X tables of Y tables of Z values, and their
/// innermost tables in x, then y order.
fn arrays(lua: &Lua, count: [usize; 3]) -> mlua::Result<(Table, Vec<Table>)> {
    let outer = lua.create_table_with_capacity(count[0], 1)?;
    let mut rows = Vec::with_capacity(count[0] * count[1]);
    for x in 0..count[0] {
        let plane = lua.create_table_with_capacity(count[1], 0)?;
        for y in 0..count[1] {
            let row = lua.create_table_with_capacity(count[2], 0)?;
            plane.raw_set(y + 1, row.clone())?;
            rows.push(row);
        }
        outer.raw_set(x + 1, plane)?;
    }
    Ok((outer, rows))
}

/// Calls `put` with every voxel of the cells: the row it belongs in, its place in the
/// row counted from 1, and the voxel.
fn read_cells(
    grid: &Grid,
    cells: &Cells,
    mut put: impl FnMut(usize, usize, Voxel) -> mlua::Result<()>,
) -> mlua::Result<()> {
    if cells.is_empty() {
        return Ok(());
    }
    let mut error = None;
    grid.read(cells.low, cells.high(), |at, voxel| {
        if error.is_some() {
            return;
        }
        let row =
            (at[0] - cells.low[0]) as usize * cells.count[1] + (at[1] - cells.low[1]) as usize;
        let z = (at[2] - cells.low[2]) as usize + 1;
        if let Err(e) = put(row, z, voxel) {
            error = Some(e);
        }
    });
    error.map_or(Ok(()), Err)
}

/// The `Enum.Material` item a script is given for each slot: a slot of a place's own
/// as grass, as Studio gives it.
fn material_items(lua: &Lua, s: &Shared) -> mlua::Result<Vec<LuaValue>> {
    (0..SLOTS)
        .map(|n| {
            let material = Slots::reported(Material(n as u8));
            s.to_lua(lua, &Value::enum_item(MATERIAL_ENUM, material.enum_value()))
        })
        .collect()
}

/// Reads nested arrays of `count` values from a script, checking their shape as Studio
/// does, into a list in x, then y, then z order.
fn take_arrays<T>(
    given: &LuaValue,
    count: [usize; 3],
    name: &str,
    method: &str,
    expected: &str,
    mut each: impl FnMut(&LuaValue) -> Option<T>,
) -> mlua::Result<Vec<T>> {
    let [nx, ny, nz] = count;
    let sized = |value: &LuaValue, length: usize| match value {
        LuaValue::Table(table) if table.raw_len() == length => Some(table.clone()),
        _ => None,
    };
    let Some(outer) = sized(given, nx) else {
        return fail(format!(
            "Bad argument {name} to '{method}' ({nx}x{ny}x{nz} array expected)"
        ));
    };
    let mut out = Vec::with_capacity(nx * ny * nz);
    for x in 1..=nx {
        let Some(plane) = sized(&outer.raw_get::<LuaValue>(x)?, ny) else {
            return fail(format!(
                "Bad argument {name}[{x}] to '{method}' ({ny}x{nz} array expected)"
            ));
        };
        for y in 1..=ny {
            let Some(row) = sized(&plane.raw_get::<LuaValue>(y)?, nz) else {
                return fail(format!(
                    "Bad argument {name}[{x}][{y}] to '{method}' ({nz}-element array expected)"
                ));
            };
            for z in 1..=nz {
                let value = row.raw_get::<LuaValue>(z)?;
                match each(&value) {
                    Some(taken) => out.push(taken),
                    None => {
                        return fail(format!(
                            "Bad argument {name}[{x}][{y}][{z}] to '{method}' ({expected} expected, got {})",
                            script_type_name(&value)
                        ))
                    }
                }
            }
        }
    }
    Ok(out)
}

fn material_element(value: &LuaValue) -> Option<Material> {
    match from_lua(value) {
        Ok(Value::Enum(item)) if &*item.enum_name == MATERIAL_ENUM => {
            Some(Material::from_enum_value(item.value).unwrap_or(Material::GRASS))
        }
        _ => None,
    }
}

fn number_element(value: &LuaValue) -> Option<f64> {
    match value {
        LuaValue::Integer(i) => Some(*i as f64),
        LuaValue::Number(x) => Some(*x),
        _ => None,
    }
}

/// What `WriteVoxels` leaves in a voxel. Writing a solid less than full over water
/// keeps the water beside it.
fn write_voxel(old: Voxel, material: Material, q: f64) -> Voxel {
    let n = ceiling_amount(q);
    if n == 0 || material == Material::AIR {
        Voxel::EMPTY
    } else if material == Material::WATER {
        Voxel {
            liquid: n,
            ..Voxel::EMPTY
        }
    } else {
        Voxel {
            material,
            solid: n,
            liquid: if n < 255 && old.solid == 0 {
                old.liquid
            } else {
                0
            },
        }
    }
}

/// A slot number as `WriteVoxelChannels` takes it: a number, or a string that reads as
/// one, cut to a whole number; or the type it was instead.
fn index_element(value: &LuaValue) -> Option<Result<i64, String>> {
    let number = match value {
        LuaValue::Integer(i) => Some(*i as f64),
        LuaValue::Number(x) => Some(*x),
        LuaValue::String(text) => text.to_string_lossy().trim().parse::<f64>().ok(),
        _ => None,
    };
    Some(match number {
        Some(x) if x.is_finite() => Ok(x.trunc() as i64),
        _ => Err(script_type_name(value)),
    })
}

/// The slots a `SolidMaterialIndex` channel names, checked in order as Studio checks
/// them: each a number from 0 to 255, below 64, and a slot set or freed.
fn slot_materials(slots: &Slots, indices: Vec<Result<i64, String>>) -> mlua::Result<Vec<Material>> {
    indices
        .into_iter()
        .map(|index| match index {
            Err(kind) => fail(format!(
                "SolidMaterialIndex value must be a number, got {kind}"
            )),
            Ok(n) if !(0..=255).contains(&n) => fail(format!(
                "SolidMaterialIndex value {n} out of range [0, 255]"
            )),
            Ok(n) if n >= SLOTS as i64 => fail("Out-of-bounds slot index can not be written"),
            Ok(n) if !slots.writable(n as u8) => fail("Empty slot can not be written"),
            Ok(n) => Ok(Material(n as u8)),
        })
        .collect()
}

const CHANNELS: [&str; 4] = [
    "SolidMaterial",
    "SolidOccupancy",
    "LiquidOccupancy",
    "SolidMaterialIndex",
];

fn unknown_channel<T>(name: &str) -> mlua::Result<T> {
    fail(format!("Unknown channel id '{name}'"))
}

// ----- Methods -----

pub(super) fn read_voxels(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cells = Cells::of(region(args, 1)?)?;
    resolution(args, 2)?;
    let items = material_items(lua, s)?;
    let (materials, material_rows) = arrays(lua, cells.count)?;
    let (amounts, amount_rows) = arrays(lua, cells.count)?;
    let live = live(s, id)?;
    let live = live.borrow();
    read_cells(live.grid(), &cells, |row, z, voxel| {
        let (material, amount) = if voxel.solid == 0 && voxel.liquid > 0 {
            (Material::WATER, voxel.liquid)
        } else {
            (voxel.material, voxel.solid)
        };
        let item = items.get(usize::from(material.0)).unwrap_or(&items[0]);
        material_rows[row].raw_set(z, item.clone())?;
        amount_rows[row].raw_set(z, read_amount(amount))
    })?;
    let size = s.to_lua(lua, &cells.size())?;
    materials.raw_set("Size", size.clone())?;
    amounts.raw_set("Size", size)?;
    (materials, amounts).into_lua_multi(lua)
}

pub(super) fn write_voxels(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    const NAME: &str = "WriteVoxels";
    let cells = Cells::of(region(args, 1)?)?;
    resolution(args, 2)?;
    if args.get(3).is_nil() {
        return missing(3);
    }
    if args.get(4).is_nil() {
        return missing(4);
    }
    let materials = take_arrays(
        args.get(3),
        cells.count,
        "materials",
        NAME,
        "Enum.Material",
        material_element,
    )?;
    let amounts = take_arrays(
        args.get(4),
        cells.count,
        "occupancy",
        NAME,
        "number",
        number_element,
    )?;
    if cells.is_empty() {
        return nothing(lua);
    }
    let live = live(s, id)?;
    live.borrow_mut()
        .grid_mut()
        .edit(cells.low, cells.high(), |at, old| {
            let i = cells.index(at);
            write_voxel(old, materials[i], amounts[i])
        });
    nothing(lua)
}

/// The region the channel methods take, which word their complaint in their own way.
fn channel_region(args: &Args) -> mlua::Result<([f32; 3], [f32; 3])> {
    region(args, 1).or_else(|_| fail("Argument 1 must be a Region3"))
}

pub(super) fn read_voxel_channels(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cells = Cells::of(channel_region(args)?)?;
    resolution(args, 2)?;
    let not_ids = || fail("Argument 3 must be array of channel ids");
    let LuaValue::Table(ids) = args.get(3) else {
        return not_ids();
    };
    let mut wanted = [false; 4];
    for id in ids.clone().sequence_values::<LuaValue>() {
        let LuaValue::String(name) = id? else {
            return not_ids();
        };
        let name = name.to_string_lossy();
        match CHANNELS.iter().position(|c| *c == name) {
            Some(channel) => wanted[channel] = true,
            None => return unknown_channel(&name),
        }
    }
    if !wanted.contains(&true) {
        return not_ids();
    }
    let items = material_items(lua, s)?;
    let result = lua.create_table()?;
    let mut rows: [Vec<Table>; 4] = Default::default();
    for (channel, name) in CHANNELS.iter().enumerate() {
        if wanted[channel] {
            let (table, channel_rows) = arrays(lua, cells.count)?;
            result.raw_set(*name, table)?;
            rows[channel] = channel_rows;
        }
    }
    let live = live(s, id)?;
    let live = live.borrow();
    read_cells(live.grid(), &cells, |row, z, voxel| {
        if wanted[0] {
            let item = items
                .get(usize::from(voxel.material.0))
                .unwrap_or(&items[0]);
            rows[0][row].raw_set(z, item.clone())?;
        }
        if wanted[1] {
            rows[1][row].raw_set(z, channel_amount(voxel.solid))?;
        }
        if wanted[2] {
            rows[2][row].raw_set(z, channel_amount(voxel.liquid))?;
        }
        if wanted[3] {
            rows[3][row].raw_set(z, voxel.material.0)?;
        }
        Ok(())
    })?;
    result.raw_set("Size", s.to_lua(lua, &cells.size())?)?;
    result.into_lua_multi(lua)
}

pub(super) fn write_voxel_channels(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    const NAME: &str = "WriteVoxelChannels";
    let cells = Cells::of(channel_region(args)?)?;
    resolution(args, 2)?;
    let given = args.get(3);
    let LuaValue::Table(channels) = given else {
        return if given.is_nil() {
            missing(3)
        } else {
            cannot_cast(given, "table")
        };
    };
    let has = |key: &str| channels.raw_get::<LuaValue>(key).is_ok_and(|v| !v.is_nil());
    if has("SolidMaterial") && has("SolidMaterialIndex") {
        return fail("Cannot specify both SolidMaterial and SolidMaterialIndex in the same write");
    }
    let mut materials = None;
    let mut indices = None;
    let mut solids = None;
    let mut liquids = None;
    for pair in channels.clone().pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        let name = match &key {
            LuaValue::String(name) => name.to_string_lossy(),
            other => script_type_name(other),
        };
        match name.as_str() {
            "SolidMaterial" => {
                materials = Some(take_arrays(
                    &value,
                    cells.count,
                    &name,
                    NAME,
                    "Enum.Material",
                    material_element,
                )?)
            }
            "SolidMaterialIndex" => {
                indices = Some(take_arrays(
                    &value,
                    cells.count,
                    &name,
                    NAME,
                    "number",
                    index_element,
                )?)
            }
            "SolidOccupancy" => {
                solids = Some(take_arrays(
                    &value,
                    cells.count,
                    &name,
                    NAME,
                    "number",
                    number_element,
                )?)
            }
            "LiquidOccupancy" => {
                liquids = Some(take_arrays(
                    &value,
                    cells.count,
                    &name,
                    NAME,
                    "number",
                    number_element,
                )?)
            }
            _ => return unknown_channel(&name),
        }
    }
    if cells.is_empty() {
        return nothing(lua);
    }
    let live = live(s, id)?;
    if let Some(indices) = indices {
        materials = Some(slot_materials(live.borrow().slots(), indices)?);
    }
    live.borrow_mut()
        .grid_mut()
        .edit(cells.low, cells.high(), |at, old| {
            let i = cells.index(at);
            let mut voxel = old;
            if let Some(materials) = &materials {
                voxel.material = materials[i];
            }
            if let Some(solids) = &solids {
                voxel.solid = floor_amount(solids[i]);
            }
            if let Some(liquids) = &liquids {
                voxel.liquid = floor_amount(liquids[i]);
            }
            if voxel.material == Material::WATER && voxel.solid > 0 {
                // Written as a solid, water is as much water as that.
                return Voxel {
                    liquid: voxel.solid,
                    ..Voxel::EMPTY
                };
            }
            if voxel.solid == 255 {
                voxel.liquid = 0;
            }
            voxel
        });
    nothing(lua)
}
