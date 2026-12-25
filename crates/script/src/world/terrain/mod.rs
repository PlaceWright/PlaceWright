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

mod amounts;
mod points;
mod shapes;
mod slots;
mod voxels;

pub(crate) use shapes::crater;
pub(crate) use slots::step;

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Table, Value as LuaValue};
use placewright_core::{EnumKey, InstanceId, Value};
use placewright_terrain::{Live, Material, Voxel};

use crate::runtime::call::{add_methods, cannot_cast, fail, missing, or_fail, Args, Method};
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::values::region::{region3_of, region3int16};
use crate::world::cells::expect;

pub(super) const CLASS: &str = "Terrain";
const MATERIAL_ENUM: &str = "Material";
/// How wide a voxel is, in studs.
const STUDS: f64 = 4.0;
/// The most voxels one region may hold: Studio refuses a larger one.
pub(super) const MOST_VOXELS: f64 = 4_194_304.0;
/// How far the terrain reaches from the origin along each axis, in voxels.
pub(super) const EXTENT: i32 = 32000;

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

// ----- Arguments -----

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
    if args.cast_number(n)? == STUDS {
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
pub(super) fn live(s: &Shared, id: InstanceId) -> mlua::Result<Rc<RefCell<Live>>> {
    let live = {
        let model = s.model.borrow();
        let live = or_fail(model.attached::<RefCell<Live>>(id))?;
        if let Some(bytes) = model.read(id).bytes("SmoothGrid") {
            live.borrow_mut().sync(&bytes);
        }
        live
    };
    slots::sync_slots(s, id, &mut live.borrow_mut());
    slots::lose_names(s, id, &mut live.borrow_mut())?;
    Ok(live)
}

// ----- Methods -----

pub(super) fn nothing(lua: &Lua) -> mlua::Result<MultiValue> {
    ().into_lua_multi(lua)
}

fn fill_region(lua: &Lua, s: &Shared, id: InstanceId, args: &Args) -> mlua::Result<MultiValue> {
    expect(args, 3)?;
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
    expect(args, 4)?;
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
            // The air and the water beside a solid that does not fill its voxel count
            // too, to water and to air.
            let beside = old.solid > 0 && old.solid < 255;
            match (source, target) {
                (Material::AIR, Material::WATER) if beside => {
                    return Voxel { liquid: 255, ..old };
                }
                (Material::WATER, Material::AIR) if beside => {
                    return Voxel { liquid: 0, ..old };
                }
                _ => {}
            }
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
                    liquid: amount,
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

/// `MaxExtents`, read as a property: how far the terrain can reach, in voxels.
pub(crate) fn max_extents() -> Value {
    region3int16([-EXTENT as i16; 3], [EXTENT as i16; 3])
}

/// Adds the terrain's methods to the method table.
pub(crate) fn register(lua: &Lua, shared: &Rc<Shared>, raw: &Table) -> mlua::Result<()> {
    let list: &[(&'static str, Method)] = &[
        ("FillBlock", shapes::fill_block),
        ("FillBall", shapes::fill_ball),
        ("FillCylinder", shapes::fill_cylinder),
        ("FillWedge", shapes::fill_wedge),
        ("FillRegion", fill_region),
        ("Clear", clear),
        ("ReplaceMaterial", replace_material),
        ("ReadVoxels", voxels::read_voxels),
        ("WriteVoxels", voxels::write_voxels),
        ("ReadVoxelChannels", voxels::read_voxel_channels),
        ("WriteVoxelChannels", voxels::write_voxel_channels),
        ("WorldToCell", points::world_to_cell),
        ("WorldToCellPreferSolid", points::world_to_cell_prefer_solid),
        ("WorldToCellPreferEmpty", points::world_to_cell_prefer_empty),
        ("CellCenterToWorld", points::cell_center_to_world),
        ("CellCornerToWorld", points::cell_corner_to_world),
        ("CountCells", points::count_cells),
        ("GetMaterialColor", slots::get_material_color),
        ("SetMaterialColor", slots::set_material_color),
        ("SetMaterialSlot", slots::set_material_slot),
        ("GetMaterialSlot", slots::get_material_slot),
        ("ResetMaterialSlot", slots::reset_material_slot),
    ];
    add_methods(lua, shared, raw, CLASS, list)
}
