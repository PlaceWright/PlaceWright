//! The material slots, and `Terrain.Materials` as Studio stores them.

use placewright_terrain::{
    Grid, Live, Material, Slot, SlotLook, Slots, Voxel, FREED_COLOR, NEW_PLACE_COLORS,
};
use std::rc::Rc;

fn hex(text: &str) -> Vec<u8> {
    text.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

/// What Studio stored after slot 40 was set to rock tinted (190, 90, 60), 41 set and
/// freed, 42 set to rock with the variant `PwTest` tinted (10, 20, 30) and 63 to sand
/// tinted (1, 2, 3): the 21 defaults, then these four. Read back from
/// `SerializationService:SerializeInstancesAsync` of the terrain place's `Terrain`.
const STUDIO_CUSTOM: &str = "\
    28 00 00 00 be 5a 3c 80 03 00 00 00 00 00 00 \
    29 00 00 00 ff 00 fe 10 05 00 00 1e 00 00 00 5f 5f 52 42 58 5f 49 6e 76 61 6c 69 64 \
    4d 61 74 65 72 69 61 6c 56 61 72 69 61 6e 74 5f 5f \
    2a 00 00 00 0a 14 1e 80 03 00 00 06 00 00 00 50 77 54 65 73 74 \
    3f 00 00 00 01 02 03 10 05 00 00 00 00 00 00";

fn look(base: Material, variant: &str, color: [u8; 3]) -> SlotLook {
    SlotLook {
        base,
        variant: variant.to_owned(),
        color,
    }
}

fn studio_slots() -> Slots {
    let rock = Material::from_name("Rock").unwrap();
    let sand = Material::from_name("Sand").unwrap();
    let mut slots = Slots::default();
    assert!(slots.set(40, look(rock, "", [190, 90, 60])));
    assert!(slots.set(41, look(rock, "", [190, 90, 60])));
    assert!(slots.free(41));
    assert!(slots.set(42, look(rock, "PwTest", [10, 20, 30])));
    assert!(slots.set(63, look(sand, "", [1, 2, 3])));
    slots
}

#[test]
fn slots_are_stored_as_studio_stores_them() {
    let bytes = studio_slots().encode();
    // Version 1, 25 slots, then grass first: slot 2, its colour, `Enum.Material.Grass`
    // and no variant.
    assert_eq!(
        &bytes[..23],
        &hex("01 00 00 00 19 00 00 00 02 00 00 00 6f 7e 3e 00 05 00 00 00 00 00 00")
    );
    assert_eq!(bytes.len(), 419, "Studio's bytes were 419 long");
    let tail = hex(STUDIO_CUSTOM);
    assert_eq!(&bytes[bytes.len() - tail.len()..], &tail[..]);
    assert_eq!(Slots::decode(&bytes).unwrap(), studio_slots());
}

#[test]
fn what_each_slot_holds() {
    let slots = studio_slots();
    let rock = Material::from_name("Rock").unwrap();
    assert_eq!(slots.look(40), Some(&look(rock, "", [190, 90, 60])));
    assert_eq!(slots.slot(41), &Slot::Freed);
    assert_eq!(slots.look(41), None);
    assert_eq!(slots.slot(30), &Slot::Unset);
    // Air and water can be written; a freed slot too; one never set cannot.
    assert!(slots.writable(0) && slots.writable(1) && slots.writable(41));
    assert!(!slots.writable(30) && !slots.writable(64));
    // A ray finds a custom slot's base, and grass for a freed one, as Studio's do.
    assert_eq!(slots.base(Material(40)), rock);
    assert_eq!(slots.base(Material(41)), Material::GRASS);
    assert_eq!(slots.base(Material(8)), rock);
    assert_eq!(Slots::reported(Material(40)), Material::GRASS);
    assert_eq!(Slots::reported(Material(8)), rock);
    // Air and water cannot be set or freed, nor a base of either.
    assert!(!slots.clone().set(1, look(rock, "", [0; 3])));
    assert!(!slots.clone().set(30, look(Material::WATER, "", [0; 3])));
    assert!(!slots.clone().free(0));
    assert_eq!(FREED_COLOR, [255, 0, 254]);
}

#[test]
fn bytes_that_do_not_read_are_refused() {
    assert!(Slots::decode(&[1, 0, 0]).is_err());
    assert!(Slots::decode(&hex("02 00 00 00 00 00 00 00")).is_err());
    assert!(Slots::decode(&hex("01 00 00 00 01 00 00 00 17 00 00 00")).is_err());
}

#[test]
fn a_live_terrain_follows_its_slots() {
    let mut live = Live::default();
    let first = live.slots_revision();
    // No bytes: the defaults, in the colours given.
    let mut colors = NEW_PLACE_COLORS;
    colors[0] = [1, 2, 3];
    live.sync_slots(&Rc::from(&[][..]), || Some(colors));
    assert_eq!(live.slots().look(2).unwrap().color, [1, 2, 3]);
    assert!(live.slots_revision() > first);
    // Bytes: what they hold.
    let bytes: Rc<[u8]> = studio_slots().encode().into();
    live.sync_slots(&bytes, || None);
    assert_eq!(live.slots(), &studio_slots());
    let seen = live.slots_revision();
    live.sync_slots(&bytes, || None);
    assert_eq!(live.slots_revision(), seen);
    // Its own bytes change nothing.
    let made = live.slots_bytes();
    live.sync_slots(&made, || None);
    assert_eq!(live.slots_revision(), seen);
    assert_eq!(&*made, &*bytes);
}

#[test]
fn a_slot_laid_as_cubes_meshes_as_its_base() {
    let brick = Material::from_name("Brick").unwrap();
    let mut live = Live::default();
    let half = Voxel {
        material: Material(30),
        solid: 64,
        liquid: 0,
    };
    live.grid_mut().set([1, 1, 1], half);
    let top = |grid: &Grid| {
        let mesh = placewright_terrain::mesh_chunk(grid, [0, 0, 0]);
        mesh.solid
            .positions
            .iter()
            .map(|p| p[1])
            .fold(f32::MIN, f32::max)
    };
    let low = top(live.grid());
    let seen = live.grid().revision();
    let mut slots = live.slots().clone();
    slots.set(30, look(brick, "", [255, 0, 0]));
    live.set_slots(slots);
    // The mesh changed, not the voxels.
    assert_eq!(live.grid().changed_since(seen).count(), 0);
    assert!(live.grid().meshes_changed_since(seen).count() > 0);
    assert!(
        top(live.grid()) > low + 0.25,
        "{} against {low}",
        top(live.grid())
    );
    assert_eq!(live.grid().material_near([6.0, 6.0, 6.0]), brick);
}
