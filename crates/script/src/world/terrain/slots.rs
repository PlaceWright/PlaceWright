//! The terrain's material colours, and its slots with the variants they name.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{IntoLuaMulti, Lua, MultiValue, Value as LuaValue};
use placewright_core::material::find_variant;
use placewright_core::{Follower, InstanceId, TreeChange, Value};
use placewright_terrain::{Live, Material, SlotLook, NEW_PLACE_COLORS, SLOTS};
use rbx_types::{Color3uint8, MaterialColors, TerrainMaterials, Variant};

use super::{live, material_number, nothing, CLASS, MATERIAL_ENUM};
use crate::instance::set_any;
use crate::runtime::call::{cannot_cast, fail, missing, or_fail, Args};
use crate::runtime::Shared;
use crate::values::from_lua;
use crate::values::region::variant;
use crate::world::cells::expect;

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

pub(super) fn get_material_color(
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

pub(super) fn set_material_color(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    expect(args, 2)?;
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
    let value = placewright_classdata::opaque(&Variant::MaterialColors(colours));
    set_any(&mut s.model.borrow_mut(), id, "MaterialColors", value)?;
    let mut live = live.borrow_mut();
    let mut slots = live.slots().clone();
    slots.set_default_color(slot, rgb);
    live.set_slots(slots);
    store_slots(s, id, &mut live)?;
    nothing(lua)
}

// ----- Slots -----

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
pub(super) fn sync_slots(s: &Shared, id: InstanceId, live: &mut Live) {
    let stored = match s.model.borrow().get(id, "Materials") {
        Ok(Value::Bytes(bytes)) => bytes,
        _ => Rc::from(&[][..]),
    };
    live.sync_slots(&stored, || Some(colour_bytes(&colours(s, id))));
}

/// Which of a terrain's slots name a variant there is, so that a name is dropped only
/// when its variant goes. Kept with the `Terrain`.
#[derive(Default)]
struct Named {
    /// The journal that tells of variants that go, once any slot names one.
    journal: Option<Follower>,
    /// The slots when last looked at, by their revision.
    revision: u64,
    found: Vec<(u8, u32, String)>,
}

/// Takes the name of a variant from each slot whose variant is gone: deleted, moved out of
/// `MaterialService`, renamed or made of another material, as in Studio, where one that
/// comes back later is not found again. A slot whose variant was never there keeps its
/// name.
pub(super) fn lose_names(s: &Shared, id: InstanceId, live: &mut Live) -> mlua::Result<()> {
    let names: Vec<(u8, u32, String)> = (2..SLOTS as u8)
        .filter_map(|slot| {
            let look = live.slots().look(slot)?;
            let name = Some(look.variant.clone()).filter(|name| !name.is_empty())?;
            Some((slot, look.base.enum_value(), name))
        })
        .collect();
    let model = s.model.borrow();
    let named = or_fail(model.attached::<RefCell<Named>>(id))?;
    let mut named = named.borrow_mut();
    if names.is_empty() {
        if let Some(journal) = named.journal.take() {
            model.unfollow(journal);
        }
        return Ok(());
    }
    let first = named.journal.is_none();
    let journal = *named.journal.get_or_insert_with(|| model.follow());
    let is_variant = |id: InstanceId| model.is_a(id, "MaterialVariant") == Ok(true);
    // Whether a variant may have gone: one moved, or something it is under did.
    let gone = match model.changes_for(journal) {
        None => true,
        Some(changes) => changes.iter().any(|change| match change {
            TreeChange::Property { id, property } => {
                matches!(&**property, "Name" | "BaseMaterial") && is_variant(*id)
            }
            TreeChange::Parent { id, .. } => {
                is_variant(*id)
                    || model
                        .descendants(*id)
                        .is_ok_and(|under| under.into_iter().any(is_variant))
            }
        }),
    };
    let changed = first || named.revision != live.slots_revision();
    if !gone && !changed {
        return Ok(());
    }
    let (there, missing): (Vec<_>, Vec<_>) = names
        .into_iter()
        .partition(|(_, base, name)| find_variant(&model, *base, name).is_some());
    let lost: Vec<u8> = missing
        .into_iter()
        .filter(|gone| named.found.contains(gone))
        .map(|(slot, ..)| slot)
        .collect();
    named.found = there;
    named.revision = live.slots_revision();
    drop(model);
    if lost.is_empty() {
        return Ok(());
    }
    let mut slots = live.slots().clone();
    for slot in lost {
        if let Some(look) = slots.look(slot).cloned() {
            slots.set(
                slot,
                SlotLook {
                    variant: String::new(),
                    ..look
                },
            );
        }
    }
    live.set_slots(slots);
    named.revision = live.slots_revision();
    store_slots(s, id, live)
}

/// Looks, once a step, for slots whose variant is gone.
pub(crate) fn step(s: &Shared) {
    let terrain = {
        let model = s.model.borrow();
        let workspace = model.service("Workspace");
        workspace.and_then(|w| model.find_first_child_of_class(w, CLASS).ok().flatten())
    };
    if let Some(terrain) = terrain {
        // It fails only for an instance that is gone.
        let _ = live(s, terrain);
    }
}

/// Writes a terrain's slots to its `Materials`, so the place holds them and they reach
/// every client.
fn store_slots(s: &Shared, id: InstanceId, live: &mut Live) -> mlua::Result<()> {
    let value = Value::Bytes(live.slots_bytes());
    set_any(&mut s.model.borrow_mut(), id, "Materials", value)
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

pub(super) fn set_material_slot(
    lua: &Lua,
    s: &Shared,
    id: InstanceId,
    args: &Args,
) -> mlua::Result<MultiValue> {
    expect(args, 4)?;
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
    if !variant.is_empty() && find_variant(&s.model.borrow(), number, &variant).is_none() {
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
    // Its variant is known to be there from now on.
    lose_names(s, id, &mut live)?;
    nothing(lua)
}

pub(super) fn get_material_slot(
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

pub(super) fn reset_material_slot(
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
