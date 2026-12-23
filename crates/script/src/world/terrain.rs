//! The `Terrain`'s methods: filling shapes, reading and writing voxels, and its
//! material colours.
//!
//! The voxels are the `Live` grid kept with the instance. Every method hands it the
//! `SmoothGrid` property's bytes first, then reads or writes the grid; it never writes
//! the property. A fill is one write over the box of voxels the shape touches, and an
//! upright block's or a region's inside is one `fill`, which costs little for whole
//! chunks.
//!
//! How a shape becomes occupancy, how a write meets what a voxel already holds, and how
//! amounts are rounded follow what Studio does, as the terrain design records.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::value::CFrame;
use placewright_core::{EnumKey, InstanceId, Value};
use placewright_terrain::{Grid, Live, Material, SlotLook, Slots, Voxel, NEW_PLACE_COLORS, SLOTS};
use rbx_types::{Color3uint8, MaterialColors, TerrainMaterials, Variant};

use crate::runtime::call::{fail, guard, Args};
use crate::runtime::Shared;
use crate::values::region::{other, region3_of, region3int16, variant};
use crate::values::{from_lua, script_type_name};

const CLASS: &str = "Terrain";
const MATERIAL_ENUM: &str = "Material";
/// How wide a voxel is, in studs.
const STUDS: f64 = 4.0;
/// The most voxels one region may hold: Studio refuses a larger one.
const MOST_VOXELS: f64 = 4_194_304.0;
/// How far the terrain reaches from the origin along each axis, in voxels.
const EXTENT: i32 = 32000;

/// The methods this module adds, and the class each belongs to.
pub(crate) const METHODS: [(&str, &str); 22] = [
    ("FillBlock", CLASS),
    ("FillBall", CLASS),
    ("FillCylinder", CLASS),
    ("FillWedge", CLASS),
    ("FillRegion", CLASS),
    ("Clear", CLASS),
    ("ReplaceMaterial", CLASS),
    ("ReadVoxels", CLASS),
    ("WriteVoxels", CLASS),
    ("ReadVoxelChannels", CLASS),
    ("WriteVoxelChannels", CLASS),
    ("WorldToCell", CLASS),
    ("WorldToCellPreferSolid", CLASS),
    ("WorldToCellPreferEmpty", CLASS),
    ("CellCenterToWorld", CLASS),
    ("CellCornerToWorld", CLASS),
    ("CountCells", CLASS),
    ("GetMaterialColor", CLASS),
    ("SetMaterialColor", CLASS),
    ("SetMaterialSlot", CLASS),
    ("GetMaterialSlot", CLASS),
    ("ResetMaterialSlot", CLASS),
];

// ----- Amounts -----

/// An amount from 0 to 1 as a grid keeps it, as a block, ball or wedge writes it.
fn shape_amount(q: f64) -> u8 {
    if q > 0.0 {
        ((q * 255.0).round() + 1.0).min(255.0) as u8
    } else {
        0
    }
}

/// An amount as `FillCylinder` and `WriteVoxels` write it.
fn ceiling_amount(q: f64) -> u8 {
    if q > 0.0 {
        (q * 255.0).ceil().min(255.0) as u8
    } else {
        0
    }
}

/// An amount as `WriteVoxelChannels` writes it.
fn floor_amount(q: f64) -> u8 {
    if q > 0.0 {
        (q * 255.0).floor().min(255.0) as u8
    } else {
        0
    }
}

/// An amount in 255ths, as a fill writes the water of a voxel that holds solid.
fn rounded_amount(q: f64) -> u8 {
    if q > 0.0 {
        (q * 255.0).round().min(255.0) as u8
    } else {
        0
    }
}

/// An amount as `ReadVoxels` gives it.
fn read_amount(amount: u8) -> f64 {
    if amount == 255 {
        1.0
    } else {
        f64::from(amount) / 256.0
    }
}

/// An amount as `ReadVoxelChannels` gives it.
fn channel_amount(amount: u8) -> f64 {
    f64::from(amount) / 255.0
}

/// What a fill of `material`, reaching `q` of the voxel and kept as `n`, leaves in a
/// voxel that held `old`.
///
/// A voxel holding only water is as if made of water. A solid fill takes the voxel if
/// it reaches as far as the voxel's solid, or its water when it has no solid; it keeps
/// the water beside the solid unless it fills the voxel. Water adds to the water of a
/// voxel not full of solid. Air empties a voxel it reaches as far as, and otherwise
/// trims the solid, or the water of a voxel with none, to what it leaves.
fn merge(old: Voxel, material: Material, q: f64, n: u8) -> Voxel {
    if n == 0 {
        return old;
    }
    if material == Material::AIR {
        let main = if old.solid > 0 { old.solid } else { old.liquid };
        if main == 0 {
            return old;
        }
        if n >= main {
            return Voxel::EMPTY;
        }
        let left = ((1.0 - q) * 256.0).round().clamp(0.0, 255.0) as u8;
        let mut voxel = old;
        if old.solid > 0 {
            voxel.solid = old.solid.min(left);
        } else {
            voxel.liquid = old.liquid.min(left);
        }
        return voxel;
    }
    if material == Material::WATER {
        return if old.solid == 0 {
            Voxel {
                liquid: old.liquid.max(n),
                ..Voxel::EMPTY
            }
        } else if old.solid == 255 {
            old
        } else {
            Voxel {
                liquid: old.liquid.max(rounded_amount(q)),
                ..old
            }
        };
    }
    if old.solid == 0 {
        if n >= old.liquid {
            Voxel {
                material,
                solid: n,
                liquid: 0,
            }
        } else {
            old
        }
    } else if n >= old.solid {
        Voxel {
            material,
            solid: n,
            liquid: if n == 255 { 0 } else { old.liquid },
        }
    } else {
        old
    }
}

// ----- Shapes -----

/// A shape to fill, in studs.
enum Shape {
    Block {
        frame: CFrame,
        half: [f64; 3],
    },
    Ball {
        centre: [f64; 3],
        radius: f64,
    },
    Cylinder {
        frame: CFrame,
        half_height: f64,
        radius: f64,
    },
    Wedge {
        frame: CFrame,
        half: [f64; 3],
    },
}

/// A point in a frame's own space.
fn local(frame: &CFrame, point: [f64; 3]) -> [f64; 3] {
    let d: [f64; 3] = std::array::from_fn(|i| point[i] - f64::from(frame.position[i]));
    std::array::from_fn(|a| (0..3).map(|i| f64::from(frame.rotation[i][a]) * d[i]).sum())
}

/// The voxels within `reach` studs of a box in a frame, of half extents `half`.
fn frame_bounds(frame: &CFrame, half: [f64; 3], reach: f64) -> ([i32; 3], [i32; 3]) {
    let mut low = [0; 3];
    let mut high = [0; 3];
    for i in 0..3 {
        let width: f64 = (0..3)
            .map(|a| f64::from(frame.rotation[i][a]).abs() * half[a])
            .sum();
        let centre = f64::from(frame.position[i]);
        low[i] = cell(centre - width - reach);
        high[i] = cell(centre + width + reach);
    }
    (low, high)
}

/// The voxel that holds a coordinate, held within the terrain's extents.
fn cell(studs: f64) -> i32 {
    (studs / STUDS)
        .floor()
        .clamp(f64::from(-EXTENT), f64::from(EXTENT - 1)) as i32
}

impl Shape {
    /// The box of voxels the shape may touch.
    fn bounds(&self) -> ([i32; 3], [i32; 3]) {
        let reach = STUDS / 2.0;
        match self {
            // A turned block touches only the voxels its box along the world's axes
            // does, so the voxels off its corners stay as they were.
            Shape::Block { frame, half } => frame_bounds(frame, *half, 0.0),
            Shape::Wedge { frame, half } => frame_bounds(frame, *half, reach),
            Shape::Ball { centre, radius } => {
                let r = radius.abs() + reach;
                (centre.map(|c| cell(c - r)), centre.map(|c| cell(c + r)))
            }
            Shape::Cylinder {
                frame,
                half_height,
                radius,
            } => {
                let r = radius.abs();
                frame_bounds(frame, [r, *half_height, r], reach)
            }
        }
    }

    /// How much of the voxel centred at a point the shape fills, from 0 to 1; 0 or
    /// less leaves the voxel alone.
    fn amount(&self, point: [f64; 3]) -> f64 {
        let half_voxel = STUDS / 2.0;
        let q = match self {
            // Each axis covers what the block and the voxel share along it; the
            // block covers the least of the three. Only voxels within the block's
            // box along the world's axes are touched: see `bounds`.
            Shape::Block { frame, half } => {
                let p = local(frame, point);
                (0..3)
                    .map(|a| {
                        let shared =
                            (p[a] + half_voxel).min(half[a]) - (p[a] - half_voxel).max(-half[a]);
                        shared.max(0.0) / STUDS
                    })
                    .fold(f64::INFINITY, f64::min)
            }
            // Half full where the surface passes through the voxel's centre.
            Shape::Ball { centre, radius } => {
                let distance = (0..3)
                    .map(|a| (point[a] - centre[a]).powi(2))
                    .sum::<f64>()
                    .sqrt();
                (radius - distance) / STUDS + 0.5
            }
            // Only voxels whose centre is within its height; empty where the round
            // side passes through the voxel's centre.
            Shape::Cylinder {
                frame,
                half_height,
                radius,
            } => {
                let p = local(frame, point);
                if p[1].abs() > half_height + 1e-6 {
                    return 0.0;
                }
                (radius - (p[0] * p[0] + p[2] * p[2]).sqrt()) / STUDS
            }
            // Every voxel the wedge's box touches, filled to the slope as it is at the
            // voxel's side nearer the low end. The slope rises along the frame's Z.
            Shape::Wedge { frame, half } => {
                let p = local(frame, point);
                if (0..3).any(|a| p[a].abs() >= half[a] + half_voxel) {
                    return 0.0;
                }
                let top = -half[1] + half[1] * (p[2] - half_voxel + half[2]) / half[2];
                (top - p[1]) / STUDS + 0.5
            }
        };
        q.min(1.0)
    }

    fn quantise(&self, q: f64) -> u8 {
        match self {
            Shape::Cylinder { .. } => ceiling_amount(q),
            _ => shape_amount(q),
        }
    }

    /// The voxels an upright block fills whole, if any.
    fn inside(&self) -> Option<([i32; 3], [i32; 3])> {
        let Shape::Block { frame, half } = self else {
            return None;
        };
        if frame.rotation != CFrame::IDENTITY.rotation {
            return None;
        }
        let mut low = [0; 3];
        let mut high = [0; 3];
        for a in 0..3 {
            let centre = f64::from(frame.position[a]);
            low[a] = ((centre - half[a]) / STUDS).ceil().max(f64::from(-EXTENT)) as i32;
            high[a] =
                (((centre + half[a]) / STUDS).floor() - 1.0).min(f64::from(EXTENT - 1)) as i32;
        }
        (0..3).all(|a| low[a] <= high[a]).then_some((low, high))
    }
}

/// The parts of a box of voxels outside a box within it.
fn shell(
    low: [i32; 3],
    high: [i32; 3],
    inner_low: [i32; 3],
    inner_high: [i32; 3],
) -> Vec<([i32; 3], [i32; 3])> {
    let (l, h, il, ih) = (low, high, inner_low, inner_high);
    let mut parts = Vec::new();
    let mut add = |from: [i32; 3], to: [i32; 3]| {
        if (0..3).all(|a| from[a] <= to[a]) {
            parts.push((from, to));
        }
    };
    add(l, [il[0] - 1, h[1], h[2]]);
    add([ih[0] + 1, l[1], l[2]], h);
    add([il[0], l[1], l[2]], [ih[0], il[1] - 1, h[2]]);
    add([il[0], ih[1] + 1, l[2]], [ih[0], h[1], h[2]]);
    add([il[0], il[1], l[2]], [ih[0], ih[1], il[2] - 1]);
    add([il[0], il[1], ih[2] + 1], [ih[0], ih[1], h[2]]);
    parts
}

fn centre_of(at: [i32; 3]) -> [f64; 3] {
    at.map(|v| (f64::from(v) + 0.5) * STUDS)
}

/// Fills a shape with a material.
fn fill_shape(grid: &mut Grid, shape: &Shape, material: Material) {
    let (low, high) = shape.bounds();
    let edit = |grid: &mut Grid, low: [i32; 3], high: [i32; 3]| {
        grid.edit(low, high, |at, old| {
            let q = shape.amount(centre_of(at));
            if q > 0.0 {
                merge(old, material, q, shape.quantise(q))
            } else {
                old
            }
        });
    };
    // A voxel the block fills whole ends full of a solid, or empty, whatever it held.
    if material != Material::WATER {
        if let Some((inner_low, inner_high)) = shape.inside() {
            let voxel = if material == Material::AIR {
                Voxel::EMPTY
            } else {
                Voxel::full(material)
            };
            grid.fill(inner_low, inner_high, voxel);
            for (from, to) in shell(low, high, inner_low, inner_high) {
                edit(grid, from, to);
            }
            return;
        }
    }
    edit(grid, low, high);
}

// ----- Arguments -----

fn missing<T>(n: usize) -> mlua::Result<T> {
    fail(format!("Argument {n} missing or nil"))
}

fn cannot_cast<T>(given: &LuaValue, to: &str) -> mlua::Result<T> {
    fail(format!(
        "Unable to cast {} to {to}",
        script_type_name(given)
    ))
}

fn vector3(args: &Args, n: usize) -> mlua::Result<[f32; 3]> {
    let given = args.get(n);
    match from_lua(given) {
        Ok(Value::Nil) => missing(n),
        Ok(Value::Vector3(v)) => Ok(v),
        _ => cannot_cast(given, "Vector3"),
    }
}

fn cframe(args: &Args, n: usize) -> mlua::Result<CFrame> {
    let given = args.get(n);
    match from_lua(given) {
        Ok(Value::Nil) => missing(n),
        Ok(Value::CFrame(frame)) => Ok(frame),
        _ => cannot_cast(given, "CoordinateFrame"),
    }
}

fn number(args: &Args, n: usize) -> mlua::Result<f64> {
    match args.get(n) {
        LuaValue::Integer(i) => Ok(*i as f64),
        LuaValue::Number(x) => Ok(*x),
        LuaValue::Nil => missing(n),
        other => cannot_cast(other, "float"),
    }
}

fn region(args: &Args, n: usize) -> mlua::Result<([f32; 3], [f32; 3])> {
    let given = args.get(n);
    match from_lua(given) {
        Ok(Value::Nil) => missing(n),
        Ok(value) => match region3_of(&value) {
            Some(corners) => Ok(corners),
            None => cannot_cast(given, "Region3"),
        },
        Err(_) => cannot_cast(given, "Region3"),
    }
}

fn resolution(args: &Args, n: usize) -> mlua::Result<()> {
    if number(args, n)? == STUDS {
        Ok(())
    } else {
        fail("Resolution has to be 4")
    }
}

/// The number of an `Enum.Material` item given as an item, its number or its name.
fn material_number(s: &Shared, given: &LuaValue, n: usize) -> mlua::Result<u32> {
    match from_lua(given) {
        Ok(Value::Nil) => missing(n),
        Ok(Value::Enum(item)) if &*item.enum_name == MATERIAL_ENUM => Ok(item.value),
        Ok(Value::Number(x)) if x >= 0.0 => Ok(x as u32),
        Ok(Value::String(name)) => {
            let model = s.model.borrow();
            match model
                .class_db()
                .enum_item(MATERIAL_ENUM, EnumKey::Name(&name))
            {
                Some(item) => Ok(item.value),
                None => fail(format!("Invalid value \"{name}\" for enum Material")),
            }
        }
        _ => cannot_cast(given, "Material"),
    }
}

/// A material to fill with. One terrain cannot be made of is grass, as in Studio.
fn material(s: &Shared, args: &Args, n: usize) -> mlua::Result<Material> {
    let number = material_number(s, args.get(n), n)?;
    Ok(Material::from_enum_value(number).unwrap_or(Material::GRASS))
}

// A material that has a colour: a solid terrain material, as `MaterialColors` names
/// it and as the grid does.
fn colour_material(
    s: &Shared,
    args: &Args,
    n: usize,
) -> mlua::Result<(TerrainMaterials, Material)> {
    let number = material_number(s, args.get(n), n)?;
    let Some(material) = Material::from_enum_value(number) else {
        return fail("Invalid terrain material");
    };
    match material.name().parse::<TerrainMaterials>() {
        Ok(found) if material.color_index().is_some() => Ok((found, material)),
        _ => fail("Unsupported terrain material"),
    }
}

/// The voxels a region covers: from the voxel holding its low corner, as many along
/// each axis as whole voxels fit between the voxels of its corners.
struct Cells {
    low: [i32; 3],
    count: [usize; 3],
}

impl Cells {
    fn of((min, max): ([f32; 3], [f32; 3])) -> mlua::Result<Cells> {
        let mut low = [0; 3];
        let mut count = [0; 3];
        let mut total = 1.0;
        for a in 0..3 {
            let from = (f64::from(min[a]) / STUDS).floor();
            let to = (f64::from(max[a]) / STUDS).floor();
            let n = to - from;
            total *= n;
            if n.is_nan() || n < 0.0 || total > MOST_VOXELS || from.abs() > f64::from(EXTENT) * 2.0
            {
                return fail("Region is too large");
            }
            low[a] = from as i32;
            count[a] = n as usize;
        }
        Ok(Cells { low, count })
    }

    fn is_empty(&self) -> bool {
        self.count.contains(&0)
    }

    fn high(&self) -> [i32; 3] {
        std::array::from_fn(|a| self.low[a] + self.count[a] as i32 - 1)
    }

    /// Where a voxel's values are in a list in x, then y, then z order.
    fn index(&self, at: [i32; 3]) -> usize {
        let [x, y, z] = std::array::from_fn(|a| (at[a] - self.low[a]) as usize);
        (x * self.count[1] + y) * self.count[2] + z
    }

    fn size(&self) -> Value {
        Value::Vector3(self.count.map(|n| n as f32))
    }
}

// ----- The grid -----

/// The terrain's grid, up to date with its `SmoothGrid` and its `Materials`.
fn live(s: &Shared, id: InstanceId) -> mlua::Result<Rc<RefCell<Live>>> {
    let live = {
        let model = s.model.borrow();
        let live = model
            .attached::<RefCell<Live>>(id)
            .map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
        if let Ok(Value::Bytes(bytes)) = model.get(id, "SmoothGrid") {
            live.borrow_mut().sync(&bytes);
        }
        live
    };
    sync_slots(s, id, &mut live.borrow_mut());
    Ok(live)
}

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

// ----- Material colours -----

fn colours(s: &Shared, id: InstanceId) -> MaterialColors {
    let held = s.model.borrow().get(id, "MaterialColors");
    let found = match &held {
        Ok(Value::Bytes(bytes)) => MaterialColors::decode(bytes).ok(),
        Ok(value) => match variant(value) {
            Some(Variant::MaterialColors(colours)) => Some(colours.clone()),
            _ => None,
        },
        Err(_) => None,
    };
    found.unwrap_or_else(|| {
        let mut colours = MaterialColors::new();
        for (material, rgb) in Material::solids().zip(NEW_PLACE_COLORS) {
            if let Ok(key) = material.name().parse::<TerrainMaterials>() {
                colours.set_color(key, Color3uint8::new(rgb[0], rgb[1], rgb[2]));
            }
        }
        colours
    })
}

// ----- Material slots -----

/// The colours of `MaterialColors`, grass to pavement, as bytes.
fn colour_bytes(colours: &MaterialColors) -> [[u8; 3]; 21] {
    let mut out = NEW_PLACE_COLORS;
    for (slot, material) in out.iter_mut().zip(Material::solids()) {
        if let Ok(key) = material.name().parse::<TerrainMaterials>() {
            let c = colours.get_color(key);
            *slot = [c.r, c.g, c.b];
        }
    }
    out
}

/// Hands a terrain's `Materials` to its live grid, with `MaterialColors` for a place
/// that stores no slots.
pub(crate) fn sync_slots(s: &Shared, id: InstanceId, live: &mut Live) {
    let stored = match s.model.borrow().get(id, "Materials") {
        Ok(Value::Bytes(bytes)) => bytes,
        _ => Rc::from(&[][..]),
    };
    live.sync_slots(&stored, || Some(colour_bytes(&colours(s, id))));
}

/// Writes a terrain's slots to its `Materials`, so the place holds them and they reach
/// every client.
fn store_slots(s: &Shared, id: InstanceId, live: &mut Live) -> mlua::Result<()> {
    let value = Value::Bytes(live.slots_bytes());
    let mut model = s.model.borrow_mut();
    if model.set(id, "Materials", value.clone()).is_err() {
        model
            .set_unchecked(id, "Materials", value)
            .map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
    }
    Ok(())
}

/// A slot's number, rounded to the nearest, a half up, as Studio rounds it.
fn slot_index(args: &Args, n: usize) -> mlua::Result<u8> {
    let given = args.get(n);
    let number = match given {
        LuaValue::Integer(i) => *i as f64,
        LuaValue::Number(x) => *x,
        LuaValue::String(text) => match text.to_string_lossy().trim().parse::<f64>() {
            Ok(x) => x,
            Err(_) => return cannot_cast(given, "int"),
        },
        LuaValue::Nil => return missing(n),
        other => return cannot_cast(other, "int"),
    };
    let slot = (number + 0.5).floor();
    if !(0.0..SLOTS as f64).contains(&slot) {
        return fail("slotIndex is out of range");
    }
    Ok(slot as u8)
}

fn set_material_slot(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let slot = slot_index(args, 1)?;
    let number = material_number(s, args.get(2), 2)?;
    let variant = match args.get(3) {
        LuaValue::String(text) => text.to_string_lossy(),
        LuaValue::Nil => return missing(3),
        other => return cannot_cast(other, "string"),
    };
    let given = args.get(4);
    let colour = match from_lua(given) {
        Ok(Value::Nil) => return missing(4),
        Ok(Value::Color3(c)) => c,
        _ => return cannot_cast(given, "Color3"),
    };
    if slot <= 1 {
        return fail("Air and water slots cannot be set");
    }
    let base = match Material::from_enum_value(number) {
        Some(Material::AIR | Material::WATER) => {
            return fail("Custom air and water slots cannot be set")
        }
        Some(base) => base,
        None => return fail("baseMaterial is not a terrain material"),
    };
    if !variant.is_empty()
        && crate::world::materials::find_variant(&s.model.borrow(), number, &variant).is_none()
    {
        return fail(format!(
            "MaterialVariant '{variant}' not found for the specified base material"
        ));
    }
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    let live = live(s, id)?;
    let mut live = live.borrow_mut();
    let mut slots = live.slots().clone();
    slots.set(
        slot,
        SlotLook {
            base,
            variant,
            color: colour.map(byte),
        },
    );
    live.set_slots(slots);
    store_slots(s, id, &mut live)?;
    nothing(lua)
}

fn get_material_slot(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let slot = slot_index(args, 1)?;
    let (base, variant, colour) = match slot {
        0 | 1 => (Material(slot), String::new(), [0; 3]),
        _ => {
            let live = live(s, id)?;
            let live = live.borrow();
            match live.slots().look(slot) {
                Some(look) => (look.base, look.variant.clone(), look.color),
                None => return LuaValue::Nil.into_lua_multi(lua),
            }
        }
    };
    let item = s.to_lua(lua, &Value::enum_item(MATERIAL_ENUM, base.enum_value()))?;
    let colour = s.to_lua(lua, &Value::Color3(colour.map(|c| f32::from(c) / 255.0)))?;
    (item, variant, colour).into_lua_multi(lua)
}

fn reset_material_slot(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let slot = slot_index(args, 1)?;
    if slot <= 1 {
        return fail("Air and water slots cannot be reset");
    }
    let live = live(s, id)?;
    let mut live = live.borrow_mut();
    let mut slots = live.slots().clone();
    slots.free(slot);
    live.set_slots(slots);
    store_slots(s, id, &mut live)?;
    nothing(lua)
}

// ----- Methods -----

type Method = fn(&Lua, &Shared, InstanceId, &Args) -> mlua::Result<MultiValue>;

fn nothing(lua: &Lua) -> mlua::Result<MultiValue> {
    ().into_lua_multi(lua)
}

fn fill(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    shape: Shape,
    material: Material,
) -> mlua::Result<MultiValue> {
    let live = live(s, id)?;
    fill_shape(live.borrow_mut().grid_mut(), &shape, material);
    nothing(lua)
}

fn fill_block(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let frame = cframe(args, 1)?;
    let size = vector3(args, 2)?;
    let material = material(s, args, 3)?;
    if size.iter().any(|n| n.is_nan() || *n <= 0.0) {
        return fail("Extents cannot be empty");
    }
    let half = size.map(|n| f64::from(n) / 2.0);
    fill(lua, s, id, Shape::Block { frame, half }, material)
}

fn fill_ball(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let centre = vector3(args, 1)?.map(f64::from);
    let radius = number(args, 2)?;
    let material = material(s, args, 3)?;
    if !radius.is_finite() || centre.iter().any(|n| !n.is_finite()) {
        return nothing(lua);
    }
    fill(lua, s, id, Shape::Ball { centre, radius }, material)
}

fn fill_cylinder(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let frame = cframe(args, 1)?;
    let height = number(args, 2)?;
    let radius = number(args, 3)?;
    let material = material(s, args, 4)?;
    if !height.is_finite() || !radius.is_finite() {
        return nothing(lua);
    }
    let shape = Shape::Cylinder {
        frame,
        half_height: height.abs() / 2.0,
        radius,
    };
    fill(lua, s, id, shape, material)
}

fn fill_wedge(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let frame = cframe(args, 1)?;
    let size = vector3(args, 2)?;
    let material = material(s, args, 3)?;
    if size.iter().any(|n| n.is_nan() || *n <= 0.0) {
        return fail("Extents cannot be empty");
    }
    let half = size.map(|n| f64::from(n) / 2.0);
    fill(lua, s, id, Shape::Wedge { frame, half }, material)
}

fn fill_region(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let cells = Cells::of(region(args, 1)?)?;
    resolution(args, 2)?;
    let material = material(s, args, 3)?;
    if !cells.is_empty() {
        let voxel = match material {
            Material::AIR => Voxel::EMPTY,
            Material::WATER => Voxel {
                liquid: 255,
                ..Voxel::EMPTY
            },
            solid => Voxel::full(solid),
        };
        let live = live(s, id)?;
        live.borrow_mut()
            .grid_mut()
            .fill(cells.low, cells.high(), voxel);
    }
    nothing(lua)
}

fn clear(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
    live(s, id)?.borrow_mut().grid_mut().clear();
    nothing(lua)
}

fn replace_material(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cells = Cells::of(region(args, 1)?)?;
    resolution(args, 2)?;
    let source = material(s, args, 3)?;
    let target = material(s, args, 4)?;
    if cells.is_empty() || source == target {
        return nothing(lua);
    }
    let live = live(s, id)?;
    live.borrow_mut()
        .grid_mut()
        .edit(cells.low, cells.high(), |_, old| {
            let only_water = old.solid == 0 && old.liquid > 0;
            let matches = match source {
                Material::AIR => old == Voxel::EMPTY,
                Material::WATER => only_water,
                solid => old.solid > 0 && old.material == solid,
            };
            if !matches {
                return old;
            }
            let amount = match source {
                Material::AIR => 255,
                _ if only_water => old.liquid,
                _ => old.solid,
            };
            match target {
                Material::AIR => Voxel::EMPTY,
                Material::WATER => Voxel {
                    liquid: amount.max(old.liquid),
                    ..Voxel::EMPTY
                },
                solid => Voxel {
                    material: solid,
                    solid: amount,
                    liquid: if amount == 255 || only_water {
                        0
                    } else {
                        old.liquid
                    },
                },
            }
        });
    nothing(lua)
}

fn read_voxels(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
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

fn write_voxels(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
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

fn read_voxel_channels(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cells = Cells::of(region(args, 1)?)?;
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

fn write_voxel_channels(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    const NAME: &str = "WriteVoxelChannels";
    let cells = Cells::of(region(args, 1)?)?;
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
            if voxel.solid == 255 && voxel.material != Material::WATER {
                voxel.liquid = 0;
            }
            voxel
        });
    nothing(lua)
}

fn vector_result(lua: &Lua, s: &Shared, v: [f64; 3]) -> mlua::Result<MultiValue> {
    s.to_lua(lua, &Value::Vector3(v.map(|n| n as f32)))?
        .into_lua_multi(lua)
}

fn world_to_cell(lua: &Lua, s: &Shared, _: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    let point = vector3(args, 1)?;
    vector_result(lua, s, point.map(|n| (f64::from(n) / STUDS).floor()))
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
    let point = vector3(args, 1)?.map(f64::from);
    let home = point.map(|n| (n / STUDS).floor() as i32);
    let live = live(s, id)?;
    let live = live.borrow();
    let grid = live.grid();
    let fits = |at: [i32; 3]| grid.voxel(at).is_solid() == solid;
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

fn world_to_cell_prefer_solid(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    prefer(lua, s, id, args, true)
}

fn world_to_cell_prefer_empty(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    prefer(lua, s, id, args, false)
}

fn cell_numbers(args: &Args) -> mlua::Result<[f64; 3]> {
    Ok([
        number(args, 1)?.round(),
        number(args, 2)?.round(),
        number(args, 3)?.round(),
    ])
}

fn cell_center_to_world(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cell = cell_numbers(args)?;
    vector_result(lua, s, cell.map(|n| n * STUDS + STUDS / 2.0))
}

fn cell_corner_to_world(
    lua: &Lua,
    s: &Shared,
    _: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let cell = cell_numbers(args)?;
    vector_result(lua, s, cell.map(|n| n * STUDS))
}

fn count_cells(lua: &Lua, s: &Shared, id: InstanceId, _: &Args) -> mlua::Result<MultiValue> {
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

fn get_material_color(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (material, _) = colour_material(s, args, 1)?;
    let rgb = colours(s, id).get_color(material);
    let colour = [rgb.r, rgb.g, rgb.b].map(|c| f32::from(c) / 255.0);
    s.to_lua(lua, &Value::Color3(colour))?.into_lua_multi(lua)
}

fn set_material_color(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    let (material, slot) = colour_material(s, args, 1)?;
    let given = args.get(2);
    let colour = match from_lua(given) {
        Ok(Value::Nil) => return missing(2),
        Ok(Value::Color3(c)) => c,
        _ => return cannot_cast(given, "Color3"),
    };
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    let rgb = colour.map(byte);
    // The default material's slot takes the colour too, as it holds one of its own.
    let live = live(s, id)?;
    let mut colours = colours(s, id);
    colours.set_color(material, Color3uint8::new(rgb[0], rgb[1], rgb[2]));
    let value = other(Variant::MaterialColors(colours));
    let mut model = s.model.borrow_mut();
    if model.set(id, "MaterialColors", value.clone()).is_err() {
        model
            .set_unchecked(id, "MaterialColors", value)
            .map_err(|error| mlua::Error::RuntimeError(error.to_string()))?;
    }
    drop(model);
    let mut live = live.borrow_mut();
    let mut slots = live.slots().clone();
    slots.set_default_color(slot, rgb);
    live.set_slots(slots);
    store_slots(s, id, &mut live)?;
    nothing(lua)
}

/// `MaxExtents`, read as a property: how far the terrain can reach, in voxels.
pub(crate) fn max_extents() -> Value {
    region3int16([-EXTENT as i16; 3], [EXTENT as i16; 3])
}

/// Adds the terrain's methods to the method table.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let methods: Table = raw.raw_get("methods")?;
    let list: [(&'static str, Method); 22] = [
        ("FillBlock", fill_block),
        ("FillBall", fill_ball),
        ("FillCylinder", fill_cylinder),
        ("FillWedge", fill_wedge),
        ("FillRegion", fill_region),
        ("Clear", clear),
        ("ReplaceMaterial", replace_material),
        ("ReadVoxels", read_voxels),
        ("WriteVoxels", write_voxels),
        ("ReadVoxelChannels", read_voxel_channels),
        ("WriteVoxelChannels", write_voxel_channels),
        ("WorldToCell", world_to_cell),
        ("WorldToCellPreferSolid", world_to_cell_prefer_solid),
        ("WorldToCellPreferEmpty", world_to_cell_prefer_empty),
        ("CellCenterToWorld", cell_center_to_world),
        ("CellCornerToWorld", cell_corner_to_world),
        ("CountCells", count_cells),
        ("GetMaterialColor", get_material_color),
        ("SetMaterialColor", set_material_color),
        ("SetMaterialSlot", set_material_slot),
        ("GetMaterialSlot", get_material_slot),
        ("ResetMaterialSlot", reset_material_slot),
    ];
    for (name, method) in list {
        let s = shared.clone();
        let function = guard(lua, name, move |lua, args| {
            let id = args.this()?;
            if !s.model.borrow().is_a(id, CLASS).unwrap_or(false) {
                return fail(format!(
                    "Expected ':' not '.' calling member function {name}"
                ));
            }
            method(lua, &s, id, &args)
        })?;
        methods.raw_set(name, function)?;
    }
    Ok(())
}
