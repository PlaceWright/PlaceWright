//! From points of the world to voxels and back, and how many voxels hold anything.

use mlua::{IntoLuaMulti, Lua, MultiValue};
use placewright_core::{InstanceId, Value};
use placewright_terrain::Voxel;

use super::shapes::centre_of;
use super::{live, STUDS};
use crate::runtime::call::Args;
use crate::runtime::Shared;
use crate::world::cells::{cell, expect};

fn vector_result(lua: &Lua, s: &Shared, v: [f64; 3]) -> mlua::Result<MultiValue> {
    s.to_lua(lua, &Value::Vector3(v.map(|n| n as f32)))?
        .into_lua_multi(lua)
}

pub(super) fn world_to_cell(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?;
    // As in `cell_numbers`.
    let cell = point.map(|n| (f64::from(n) / STUDS).floor() as i64 as i16);
    vector_result(lua, s, cell.map(f64::from))
}

/// The voxel at a point if it is solid, or empty, as wanted; else the nearest of its
/// neighbours that is; else the voxel at the point.
fn prefer(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
    solid: bool,
) -> mlua::Result<MultiValue> {
    let point = args.cast_vector3(1)?.map(f64::from);
    let home = point.map(|n| (n / STUDS).floor() as i32);
    let live = live(s, id)?;
    let live = live.borrow();
    let grid = live.grid();
    // Water is solid here, as in Studio: what counts is whether the voxel is empty.
    let fits = |at: [i32; 3]| (grid.voxel(at) != Voxel::EMPTY) == solid;
    let mut best: Option<(f64, [i32; 3])> = None;
    if !fits(home) {
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let at = [home[0] + dx, home[1] + dy, home[2] + dz];
                    if at == home || !fits(at) {
                        continue;
                    }
                    let centre = centre_of(at);
                    let distance: f64 = (0..3).map(|a| (centre[a] - point[a]).powi(2)).sum();
                    if best.is_none_or(|b| distance < b.0) {
                        best = Some((distance, at));
                    }
                }
            }
        }
    }
    let chosen = best.map_or(home, |b| b.1);
    vector_result(lua, s, chosen.map(f64::from))
}

pub(super) fn world_to_cell_prefer_solid(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    prefer(lua, s, id, args, true)
}

pub(super) fn world_to_cell_prefer_empty(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    prefer(lua, s, id, args, false)
}

/// The voxel three numbers name. The engine keeps each in 16 bits, so one past them comes
/// round from the other end.
fn cell_numbers(args: &Args) -> mlua::Result<[f64; 3]> {
    expect(args, 3)?;
    Ok(cell(args)?.map(|n| f64::from(n as i16)))
}

pub(super) fn cell_center_to_world(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cell = cell_numbers(args)?;
    vector_result(lua, s, cell.map(|n| n * STUDS + STUDS / 2.0))
}

pub(super) fn cell_corner_to_world(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cell = cell_numbers(args)?;
    vector_result(lua, s, cell.map(|n| n * STUDS))
}

pub(super) fn count_cells(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    _: &Args,
) -> mlua::Result<MultiValue> {
    let live = live(s, id)?;
    let live = live.borrow();
    let mut count: u64 = 0;
    for (_, chunk) in live.grid().chunks() {
        let (solid, liquid) = (chunk.solid_voxels(), chunk.liquid_voxels());
        if solid == 0 || liquid == 0 {
            count += u64::from(solid + liquid);
        } else {
            chunk.for_each(|_, _, _, voxel| {
                if voxel != Voxel::EMPTY {
                    count += 1;
                }
            });
        }
    }
    (count as f64).into_lua_multi(lua)
}
