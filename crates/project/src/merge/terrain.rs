//! The terrain in a model or place file, joined voxel by voxel.

use std::collections::BTreeMap;

use placewright_terrain::join::{join, Join, Side, Version as Land};
use placewright_terrain::{Grid, Slots, NEW_PLACE_COLORS};
use rbx_types::{BinaryString, MaterialColors, SharedString, Variant};

use super::version::{Item, Key, Val};

const GRID: &str = "SmoothGrid";
const SLOTS: &str = "Materials";
const COLORS: &str = "MaterialColors";

pub(super) struct Ground {
    pub join: Join,
    /// No version stores its slots, so they are the defaults in its colours.
    no_slots: bool,
}

/// The properties that are joined so.
pub(super) fn keys() -> [Key; 3] {
    [GRID, SLOTS, COLORS].map(|name| Key::Property(name.to_owned()))
}

fn bytes(value: &Variant) -> Option<&[u8]> {
    match value {
        Variant::BinaryString(bytes) => Some(bytes.as_ref()),
        Variant::SharedString(shared) => Some(shared.data()),
        _ => None,
    }
}

/// What a version has of a terrain, and whether it stores its slots. None if it cannot be
/// read.
fn land(item: Option<&Item>) -> Option<(Land, bool)> {
    let stated = |key: Key| match item?.values.get(&key)? {
        Val::Value(value) => Some(value),
        _ => None,
    };
    let [grid, slots, colors] = keys().map(stated);
    let colors = match colors {
        None => NEW_PLACE_COLORS,
        Some(Variant::MaterialColors(colors)) => read_colors(&colors.encode())?,
        Some(other) => read_colors(bytes(other)?)?,
    };
    let mut grid = match grid {
        None => Grid::new(),
        Some(grid) => Grid::decode(bytes(grid)?).ok()?,
    };
    let stored = match slots {
        None => None,
        Some(slots) => Some(bytes(slots)?).filter(|slots| !slots.is_empty()),
    };
    let slots = match stored {
        None => Slots::with_colors(colors),
        Some(stored) => Slots::decode(stored).ok()?,
    };
    grid.set_bases(slots.bases());
    let land = Land {
        grid,
        slots,
        colors,
    };
    Some((land, stored.is_some()))
}

/// Six bytes nobody reads, then three for each material.
fn read_colors(bytes: &[u8]) -> Option<[[u8; 3]; 21]> {
    let bytes = bytes.get(6..6 + 3 * 21)?;
    Some(std::array::from_fn(|at| {
        [bytes[3 * at], bytes[3 * at + 1], bytes[3 * at + 2]]
    }))
}

/// Joins three versions of a terrain, where each can be read.
pub(super) fn ground(items: [Option<&Item>; 3]) -> Option<Ground> {
    let [common, ours, theirs] = items.map(land);
    let (common, ours, theirs) = (common?, ours?, theirs?);
    Some(Ground {
        join: join(&common.0, &ours.0, &theirs.0),
        no_slots: !(common.1 || ours.1 || theirs.1),
    })
}

impl Ground {
    /// What the joined terrain has of each of its properties, with what has no answer as in
    /// `unanswered`.
    pub fn values(&self, unanswered: Side) -> BTreeMap<Key, Option<Variant>> {
        let mut join = self.join.clone();
        for area in 0..join.areas().len() {
            if join.area_answer(area).is_none() {
                join.answer_area(area, unanswered);
            }
        }
        for slot in 0..join.slot_questions().len() {
            if join.slot_answer(slot).is_none() {
                join.answer_slot(slot, unanswered);
            }
        }
        let land = join.joined().expect("every question has an answer");
        let grid = BinaryString::from(land.grid.encode()).into();
        let are_defaults = self.no_slots && land.slots == Slots::with_colors(land.colors);
        let slots = SharedString::new(land.slots.encode()).into();
        let mut stored = vec![0; 6];
        stored.extend(land.colors.concat());
        let colors = MaterialColors::decode(&stored).ok().map(Variant::from);
        let values = [Some(grid), (!are_defaults).then_some(slots), colors];
        keys().into_iter().zip(values).collect()
    }
}
