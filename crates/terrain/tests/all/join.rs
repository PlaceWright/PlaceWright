//! Joining three versions of a terrain: of the terrain place, and of small made grids
//! against a plain reference that looks at one voxel at a time.

use std::collections::{BTreeMap, BTreeSet};

use placewright_terrain::join::{join, Area, Join, Moved, Side, Version};
use placewright_terrain::{Grid, Material, Slot, SlotLook, Slots, Voxel, NEW_PLACE_COLORS};

use crate::fixture;

const SIDES: [Side; 3] = [Side::Common, Side::Ours, Side::Theirs];

fn place() -> Version {
    Version {
        grid: fixture::grid(),
        slots: Slots::decode(&fixture::stored("Materials")).unwrap(),
        colors: NEW_PLACE_COLORS,
    }
}

fn nothing() -> Version {
    Version {
        grid: Grid::new(),
        slots: Slots::default(),
        colors: NEW_PLACE_COLORS,
    }
}

fn look(base: &str, color: [u8; 3]) -> SlotLook {
    SlotLook {
        base: Material::from_name(base).unwrap(),
        variant: String::new(),
        color,
    }
}

/// What is seen of a voxel: its slot's look and not its number.
fn seen(version: &Version, at: [i32; 3]) -> (Option<Slot>, Voxel) {
    let voxel = version.grid.voxel(at);
    let slot = voxel
        .is_solid()
        .then(|| version.slots.slot(voxel.material.0).clone());
    let amounts = Voxel {
        material: Material::AIR,
        ..voxel
    };
    (slot, amounts)
}

fn round_trips(version: &Version) {
    let bytes = version.grid.encode();
    let again = Grid::decode(&bytes).unwrap();
    assert!(again == version.grid);
    assert_eq!(again.encode(), bytes);
    assert_eq!(
        Slots::decode(&version.slots.encode()).unwrap(),
        version.slots
    );
    assert_eq!(version.grid.bases(), &version.slots.bases());
}

fn boxed(low: [i32; 3], high: [i32; 3]) -> impl Iterator<Item = [i32; 3]> {
    (low[1]..=high[1]).flat_map(move |y| {
        (low[2]..=high[2]).flat_map(move |z| (low[0]..=high[0]).map(move |x| [x, y, z]))
    })
}

/// A ball of voxels, from below its centre to above it.
fn dig(grid: &mut Grid, centre: [i32; 3], reach: i32, voxel: Voxel) {
    grid.edit(
        centre.map(|v| v - reach),
        centre.map(|v| v + reach),
        |at, old| {
            let far: i32 = (0..3).map(|a| (at[a] - centre[a]).pow(2)).sum();
            if far <= reach * reach {
                voxel
            } else {
                old
            }
        },
    );
}

// ----- The terrain place -----

#[test]
fn different_parts_of_the_terrain_place_join_with_no_question() {
    let common = place();
    let (mut ours, mut theirs) = (common.clone(), common.clone());
    dig(&mut ours.grid, [-60, 0, -60], 12, Voxel::EMPTY);
    dig(
        &mut ours.grid,
        [10, 2, 10],
        6,
        Voxel::full(Material::from_name("Rock").unwrap()),
    );
    dig(&mut theirs.grid, [70, 0, 40], 9, Voxel::EMPTY);
    // In a chunk of ours, and not touching it.
    dig(&mut theirs.grid, [24, 2, 24], 5, Voxel::EMPTY);

    let joined = join(&common, &ours, &theirs);
    assert!(joined.areas().is_empty() && joined.slot_questions().is_empty());
    assert!(joined.borders().is_empty());
    let joined = joined.joined().unwrap();
    let mut changed = [0; 2];
    for (at, _) in common.grid.chunks() {
        let low = at.map(|c| c * 32);
        for at in boxed(low, low.map(|v| v + 31)) {
            let [c, o, t] = [&common, &ours, &theirs].map(|v| v.grid.voxel(at));
            assert!(o == c || t == c);
            changed[0] += usize::from(o != c);
            changed[1] += usize::from(t != c);
            assert_eq!(joined.grid.voxel(at), if o != c { o } else { t }, "{at:?}");
        }
    }
    assert!(changed[0] > 1000 && changed[1] > 500, "{changed:?}");
    assert_eq!(joined.grid.chunk_count(), common.grid.chunk_count());
    round_trips(&joined);
}

#[test]
fn digging_in_one_spot_of_the_terrain_place_asks_about_it_alone() {
    let common = place();
    let (mut ours, mut theirs) = (common.clone(), common.clone());
    let rock = Voxel::full(Material::from_name("Rock").unwrap());
    dig(&mut ours.grid, [-60, 0, -60], 12, Voxel::EMPTY);
    dig(&mut theirs.grid, [70, 0, 40], 9, Voxel::EMPTY);
    // The spot, over the corner of eight chunks.
    let clash = |at: [i32; 3]| -> bool {
        let far = |c: [i32; 3]| (0..3).map(|a| (at[a] - c[a]).pow(2)).sum::<i32>();
        far([94, -1, 95]) <= 25 && far([98, -1, 96]) <= 25
    };
    dig(&mut ours.grid, [94, -1, 95], 5, Voxel::EMPTY);
    dig(&mut theirs.grid, [98, -1, 96], 5, rock);

    let mut joining = join(&common, &ours, &theirs);
    assert_eq!(joining.areas().len(), 1);
    assert_eq!(joining.open(), 1);
    assert!(joining.joined().is_none());
    let area = joining.areas()[0].clone();
    let expected: Vec<[i32; 3]> = boxed([80, -16, 80], [110, 16, 110])
        .filter(|at| {
            let [c, o, t] = [&common, &ours, &theirs].map(|v| v.grid.voxel(*at));
            clash(*at) && o != c && t != c && o != t
        })
        .collect();
    assert!(area.voxels().eq(expected.iter().copied()));
    assert!(area.low()[0] < 96 && area.high()[0] >= 96);
    for side in SIDES {
        joining.answer_area(0, side);
        let joined = joining.joined().unwrap();
        let from = [&common, &ours, &theirs][side as usize];
        for &at in &expected {
            assert_eq!(joined.grid.voxel(at), from.grid.voxel(at));
        }
        assert_eq!(joined.grid.voxel([94 - 4, -1, 95]), Voxel::EMPTY);
        assert_eq!(joined.grid.voxel([98 + 4, -1, 96]), rock);
        assert!(!joining.borders().is_empty());
        round_trips(&joined);
    }
}

#[test]
fn two_materials_in_one_slot_of_the_terrain_place_both_look_right() {
    let common = place();
    let (mut ours, mut theirs) = (common.clone(), common.clone());
    let (lava, moss) = (look("CrackedLava", [9, 1, 1]), look("Brick", [1, 9, 1]));
    ours.slots.set(23, lava.clone());
    theirs.slots.set(23, moss.clone());
    // Theirs has another that ours left free, which the moved one must not land on.
    theirs.slots.set(24, look("Sand", [3, 3, 3]));
    let of = |slot| Voxel::full(Material(slot));
    dig(&mut ours.grid, [-60, 0, -60], 6, of(23));
    dig(&mut theirs.grid, [70, 0, 40], 6, of(23));
    dig(&mut theirs.grid, [20, 0, 40], 3, of(24));

    let joining = join(&common, &ours, &theirs);
    assert_eq!(joining.open(), 0);
    assert_eq!(joining.moved(), [Moved { from: 23, to: 25 }]);
    let joined = joining.joined().unwrap();
    assert_eq!(seen(&joined, [-60, 0, -60]).0, Some(Slot::Set(lava)));
    assert_eq!(seen(&joined, [70, 0, 40]).0, Some(Slot::Set(moss)));
    for side in [&ours, &theirs] {
        for at in side.grid.changed_since(1) {
            let low = at.map(|c| c * 32);
            for at in boxed(low, low.map(|v| v + 31)) {
                if side.grid.voxel(at) != common.grid.voxel(at) {
                    assert_eq!(seen(&joined, at), seen(side, at), "{at:?}");
                }
            }
        }
    }
    round_trips(&joined);
}

// ----- Material slots -----

/// A version with a slot set, or freed for none.
fn with_slot(from: &Version, slot: u8, look: Option<SlotLook>) -> Version {
    let mut made = from.clone();
    match look {
        Some(look) => assert!(made.slots.set(slot, look)),
        None => assert!(made.slots.free(slot)),
    }
    made
}

/// The common version with slots `from` to 63 set, so none of them is free.
fn filled_from(from: u8) -> Version {
    let mut common = nothing();
    for slot in from..64 {
        common.slots.set(slot, look("Rock", [slot; 3]));
    }
    common
}

#[test]
fn one_voxel_painted_with_two_materials_of_one_number_is_asked_about() {
    let common = nothing();
    let mut ours = with_slot(&common, 23, Some(look("Mud", [1; 3])));
    let mut theirs = with_slot(&common, 23, Some(look("Mud", [2; 3])));
    for side in [&mut ours, &mut theirs] {
        side.grid.fill([0; 3], [2; 3], Voxel::full(Material(23)));
    }
    let mut joining = join(&common, &ours, &theirs);
    assert_eq!(joining.areas().len(), 1);
    assert_eq!(joining.areas()[0].count(), 27);
    for (side, version) in [(Side::Ours, &ours), (Side::Theirs, &theirs)] {
        joining.answer_area(0, side);
        let joined = joining.joined().unwrap();
        assert_eq!(seen(&joined, [1; 3]), seen(version, [1; 3]));
    }
    // The same material in the same slot is one that both made.
    let joining = join(&common, &ours, &ours);
    assert_eq!(joining.open(), 0);
    assert!(joining.moved().is_empty());
    assert!(joining.joined().unwrap() == ours);
}

#[test]
fn with_no_slot_free_the_slot_is_asked_about() {
    let common = filled_from(25);
    let mut ours = with_slot(&common, 23, Some(look("Mud", [1; 3])));
    let mut theirs = with_slot(&common, 23, Some(look("Sand", [2; 3])));
    ours.grid.set([0; 3], Voxel::full(Material(23)));
    theirs.grid.set([9; 3], Voxel::full(Material(23)));
    // While 24 is free, theirs goes there.
    let joining = join(&common, &ours, &theirs);
    assert_eq!(joining.moved(), [Moved { from: 23, to: 24 }]);

    ours.slots.set(24, look("Ice", [5; 3]));
    let mut joining = join(&common, &ours, &theirs);
    assert!(joining.moved().is_empty() && joining.areas().is_empty());
    assert_eq!(joining.slot_questions().len(), 1);
    assert_eq!(joining.slot_questions()[0].slot, 23);
    assert!(joining.joined().is_none());
    let expected = [
        Slot::Freed, // Unset in common, and now there are voxels of it.
        ours.slots.slot(23).clone(),
        theirs.slots.slot(23).clone(),
    ];
    for (side, slot) in SIDES.into_iter().zip(expected) {
        joining.answer_slot(0, side);
        let joined = joining.joined().unwrap();
        assert_eq!(joined.slots.slot(23), &slot);
        assert_eq!(joined.slots.look(24), ours.slots.look(24));
        assert_eq!(joined.grid.voxel([0; 3]), Voxel::full(Material(23)));
        assert_eq!(joined.grid.voxel([9; 3]), Voxel::full(Material(23)));
        round_trips(&joined);
    }
}

#[test]
fn a_freed_slot_with_voxels_is_moved_as_any_other() {
    let common = nothing();
    let ours = with_slot(&common, 23, Some(look("Mud", [1; 3])));
    let mut theirs = with_slot(&common, 23, Some(look("Sand", [2; 3])));
    theirs.grid.set([0; 3], Voxel::full(Material(23)));
    let theirs = with_slot(&theirs, 23, None);
    let joining = join(&common, &ours, &theirs);
    assert_eq!(joining.moved(), [Moved { from: 23, to: 24 }]);
    let joined = joining.joined().unwrap();
    assert_eq!(joined.slots.look(23), ours.slots.look(23));
    assert_eq!(seen(&joined, [0; 3]).0, Some(Slot::Freed));
}

#[test]
fn a_slot_freed_while_the_other_side_used_it_is_asked_about() {
    let mut common = with_slot(&nothing(), 30, Some(look("Mud", [1; 3])));
    common.grid.fill([0; 3], [3; 3], Voxel::full(Material(30)));
    let mut ours = common.clone();
    ours.grid.fill([0; 3], [3; 3], Voxel::full(Material::GRASS));
    let ours = with_slot(&ours, 30, None);
    // Unused by the other side, it is freed.
    let joined = join(&common, &ours, &common).joined().unwrap();
    assert!(joined == ours);
    let mut theirs = common.clone();
    theirs.grid.set([40; 3], Voxel::full(Material(30)));
    for (a, b, freed, used) in [
        (&ours, &theirs, Side::Ours, Side::Theirs),
        (&theirs, &ours, Side::Theirs, Side::Ours),
    ] {
        let mut joining = join(&common, a, b);
        assert_eq!(joining.slot_questions().len(), 1);
        assert!(joining.areas().is_empty());
        joining.answer_slot(0, freed);
        assert_eq!(joining.joined().unwrap().slots.slot(30), &Slot::Freed);
        joining.answer_slot(0, used);
        let slots = joining.joined().unwrap().slots;
        assert_eq!(slots.look(30), common.slots.look(30));
    }
}

#[test]
fn a_slot_is_joined_by_what_was_changed_of_it() {
    let common = with_slot(&nothing(), 30, Some(look("Mud", [1; 3])));
    let ours = with_slot(&common, 30, Some(look("Mud", [7; 3])));
    let theirs = with_slot(&common, 30, Some(look("Ice", [1; 3])));
    let joining = join(&common, &ours, &theirs);
    assert_eq!(joining.open(), 0);
    let joined = joining.joined().unwrap();
    assert_eq!(joined.slots.look(30), Some(&look("Ice", [7; 3])));

    // Two colours are asked about, and the base that one side changed is not.
    let theirs = with_slot(&common, 30, Some(look("Ice", [8; 3])));
    let joining = join(&common, &ours, &theirs);
    let question = &joining.slot_questions()[0];
    assert_eq!(question.common.slot, Slot::Set(look("Ice", [1; 3])));
    assert_eq!(question.ours.slot, Slot::Set(look("Ice", [7; 3])));
    assert_eq!(question.theirs.slot, Slot::Set(look("Ice", [8; 3])));
}

#[test]
fn default_colours_are_joined_one_by_one() {
    let common = nothing();
    let paint = |index: usize, color: [u8; 3]| {
        let mut made = common.clone();
        made.colors[index] = color;
        made.slots
            .set_default_color(Material(index as u8 + 2), color);
        made
    };
    let joined = join(&common, &paint(0, [1; 3]), &paint(6, [2; 3]));
    let joined = joined.joined().unwrap();
    assert_eq!((joined.colors[0], joined.colors[6]), ([1; 3], [2; 3]));
    assert_eq!(joined.slots, Slots::with_colors(joined.colors));

    // One colour changed in two ways is one question, for the slot and the property.
    let mut joining = join(&common, &paint(0, [1; 3]), &paint(0, [2; 3]));
    assert_eq!(joining.open(), 1);
    joining.answer_slot(0, Side::Theirs);
    let joined = joining.joined().unwrap();
    assert_eq!(joined.colors[0], [2; 3]);
    assert_eq!(joined.slots, Slots::with_colors(joined.colors));

    // `MaterialColors` alone is joined too.
    let (mut ours, mut theirs) = (common.clone(), common.clone());
    ours.colors[3] = [1; 3];
    theirs.colors[4] = [2; 3];
    let joined = join(&common, &ours, &theirs).joined().unwrap();
    assert_eq!((joined.colors[3], joined.colors[4]), ([1; 3], [2; 3]));
}

// ----- Against the plain reference -----

struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

/// The voxels the made grids may change: over the corner of eight chunks.
const LOW: [i32; 3] = [-5, -4, -3];
const HIGH: [i32; 3] = [3, 3, 4];

/// Every voxel round those, by its place.
fn all() -> impl Iterator<Item = [i32; 3]> {
    boxed(LOW.map(|v| v - 2), HIGH.map(|v| v + 2))
}

fn random_voxel(dice: &mut Dice, slots: &Slots) -> Voxel {
    let held: Vec<u8> = (2..64)
        .filter(|&s| slots.look(s).is_some() && !(5..23).contains(&s))
        .collect();
    let amounts = [0, 90, 255];
    Voxel {
        material: Material(held[dice.below(held.len())]),
        solid: amounts[dice.below(3)],
        liquid: amounts[dice.below(3)] / 2,
    }
    .normalised()
}

fn scribble(dice: &mut Dice, version: &mut Version, writes: usize) {
    for _ in 0..writes {
        let mut corner = || -> [i32; 3] {
            std::array::from_fn(|a| LOW[a] + dice.below((HIGH[a] - LOW[a] + 1) as usize) as i32)
        };
        let low = corner();
        let size = corner();
        let high = std::array::from_fn(|a| (low[a] + (size[a] - LOW[a]) % 3).min(HIGH[a]));
        let voxel = random_voxel(dice, &version.slots);
        version.grid.fill(low, high, voxel);
    }
}

/// Voxels flooded into areas, each in order, by their lowest voxels' order.
fn flood(voxels: &BTreeSet<[i32; 3]>) -> Vec<Vec<[i32; 3]>> {
    // By Y, then Z, then X.
    let key = |at: &[i32; 3]| [at[1], at[2], at[0]];
    let mut left: BTreeMap<[i32; 3], [i32; 3]> = voxels.iter().map(|at| (key(at), *at)).collect();
    let mut areas = Vec::new();
    while let Some((_, first)) = left.pop_first() {
        let (mut area, mut next) = (vec![first], 0);
        while next < area.len() {
            let at = area[next];
            next += 1;
            for near in boxed(at.map(|v| v - 1), at.map(|v| v + 1)) {
                area.extend(left.remove(&key(&near)));
            }
        }
        area.sort_by_key(key);
        areas.push(area);
    }
    areas
}

fn same_areas(areas: &[Area], expected: &[Vec<[i32; 3]>]) {
    assert_eq!(areas.len(), expected.len());
    for (area, voxels) in areas.iter().zip(expected) {
        assert!(area.voxels().eq(voxels.iter().copied()));
        assert_eq!(area.count(), voxels.len());
        for axis in 0..3 {
            let along = || voxels.iter().map(|at| at[axis]);
            assert_eq!(area.low()[axis], along().min().unwrap());
            assert_eq!(area.high()[axis], along().max().unwrap());
        }
        assert!(all().all(|at| area.contains(at) == voxels.contains(&at)));
    }
}

/// Joins three versions whose slots differ only in ones the common version left free, and
/// holds the join to the reference: by what is seen of each voxel.
fn check(dice: &mut Dice, versions: [&Version; 3]) -> Join {
    let [common, ours, theirs] = versions;
    let mut joining = join(common, ours, theirs);
    assert!(joining.slot_questions().is_empty());
    let looks = |at| versions.map(|v| seen(v, at));
    let asked: BTreeSet<[i32; 3]> = all()
        .filter(|at| {
            let [c, o, t] = looks(*at);
            c != o && c != t && o != t
        })
        .collect();
    same_areas(joining.areas(), &flood(&asked));

    let mut answers = BTreeMap::new();
    for index in 0..joining.areas().len() {
        assert!(joining.joined().is_none());
        let side = SIDES[dice.below(3)];
        joining.answer_area(index, side);
        answers.extend(joining.areas()[index].voxels().map(|at| (at, side)));
    }
    let joined = joining.joined().unwrap();
    // Which versions hold each voxel as it was joined.
    let mut holders = BTreeMap::new();
    for at in all() {
        let held = looks(at);
        let [c, o, _] = &held;
        let expected = match answers.get(&at) {
            Some(side) => &held[*side as usize],
            None if o != c => o,
            None => &held[2],
        };
        assert_eq!(&seen(&joined, at), expected, "{at:?}");
        holders.insert(at, held.each_ref().map(|h| h == expected));
    }
    let borders: BTreeSet<[i32; 3]> = all()
        .filter(|at| {
            boxed(at.map(|v| v - 1), at.map(|v| v + 1)).any(|near| {
                let (a, b) = (&holders[at], holders.get(&near));
                b.is_some_and(|b| !(0..3).any(|side| a[side] && b[side]))
            })
        })
        .collect();
    same_areas(&joining.borders(), &flood(&borders));
    round_trips(&joined);

    // The sides swapped, and the answers with them.
    let mut swapped = join(common, theirs, ours);
    assert_eq!(swapped.areas(), joining.areas());
    for index in 0..joining.areas().len() {
        let first = joining.areas()[index].voxels().next().unwrap();
        let mirrored = match answers[&first] {
            Side::Common => Side::Common,
            Side::Ours => Side::Theirs,
            Side::Theirs => Side::Ours,
        };
        swapped.answer_area(index, mirrored);
    }
    assert_eq!(swapped.borders(), joining.borders());
    let swapped = swapped.joined().unwrap();
    assert!(all().all(|at| seen(&swapped, at) == seen(&joined, at)));
    if joining.moved().is_empty() {
        assert!(swapped == joined);
    }
    joining
}

#[test]
fn made_grids_join_as_the_plain_reference_does() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let (mut asked, mut met) = (0, 0);
    for round in 0..300 {
        let mut common = nothing();
        scribble(&mut dice, &mut common, round % 12);
        let (mut ours, mut theirs) = (common.clone(), common.clone());
        // Some changes both made.
        let writes = dice.below(3);
        scribble(&mut dice, &mut ours, writes);
        if dice.below(2) == 0 {
            theirs = ours.clone();
        }
        for side in [&mut ours, &mut theirs] {
            let writes = 2 + dice.below(8);
            scribble(&mut dice, side, writes);
        }
        let joining = check(&mut dice, [&common, &ours, &theirs]);
        asked += joining.areas().len();
        met += joining.borders().len();
    }
    assert!(asked > 100 && met > 100, "{asked} {met}");
}

#[test]
fn made_grids_with_slots_of_their_own_join_as_they_look() {
    let mut dice = Dice(0x1234_5678_9abc_def1);
    let mut moved = 0;
    for _ in 0..300 {
        // Slots 30 on are the place's already, so few are free, and always enough.
        let mut common = filled_from(30);
        scribble(&mut dice, &mut common, 4);
        let (mut ours, mut theirs) = (common.clone(), common.clone());
        for (number, side) in [&mut ours, &mut theirs].into_iter().enumerate() {
            for slot in 23..26 {
                // Now and then both set a slot alike. No two slots are alike.
                let tint = [0, number as u8 + 1][dice.below(2)];
                match dice.below(4) {
                    0 => {}
                    1 => {
                        side.slots.set(slot, look("Sand", [slot, tint, 1]));
                        scribble(&mut dice, side, 1);
                        side.slots.free(slot);
                    }
                    _ => {
                        side.slots.set(slot, look("Sand", [slot, tint, 0]));
                    }
                }
            }
            let writes = dice.below(8);
            scribble(&mut dice, side, writes);
        }
        moved += check(&mut dice, [&common, &ours, &theirs]).moved().len();
    }
    assert!(moved > 100, "{moved}");
}

#[test]
fn one_side_or_none_changed_is_that_side() {
    let mut dice = Dice(77);
    let mut common = filled_from(40);
    scribble(&mut dice, &mut common, 10);
    let mut changed = with_slot(&common, 23, Some(look("Ice", [4; 3])));
    scribble(&mut dice, &mut changed, 10);
    changed
        .grid
        .fill([200; 3], [240; 3], Voxel::full(Material(23)));
    for (ours, theirs, expected) in [
        (&common, &common, &common),
        (&changed, &common, &changed),
        (&common, &changed, &changed),
        (&changed, &changed, &changed),
    ] {
        let joining = join(&common, ours, theirs);
        assert_eq!(joining.open(), 0);
        assert!(joining.moved().is_empty() && joining.borders().is_empty());
        assert!(joining.joined().unwrap() == *expected);
    }
}
