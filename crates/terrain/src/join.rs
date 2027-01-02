//! Joining three versions of a terrain: the one two people began from, and what each made
//! of it.
//!
//! A voxel changed by one side is that side's, one changed alike by both is what both made
//! it, and one changed differently is asked about. Voxels are asked about by [`Area`], and
//! so is a material slot both sides changed differently, by [`SlotQuestion`]. The joined
//! terrain is given once every question has an answer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::slots::FIRST_CUSTOM;
use crate::{Chunk, Grid, Material, Slot, Slots, Voxel, CHUNK, SLOTS};

/// What a terrain keeps in a place: `SmoothGrid`, `Materials` and `MaterialColors`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub grid: Grid,
    /// For a terrain that stores none, [`Slots::with_colors`] of its colours.
    pub slots: Slots,
    /// `MaterialColors`, from grass to pavement.
    pub colors: [[u8; 3]; 21],
}

/// One of the three versions, as the answer to a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Side {
    /// The version both sides began from.
    Common,
    Ours,
    Theirs,
}

const SIDES: [Side; 3] = [Side::Common, Side::Ours, Side::Theirs];

/// Voxels in a row along X, both ends counted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Span {
    y: i32,
    z: i32,
    from: i32,
    to: i32,
}

/// Voxels that touch, by a face, an edge or a corner: the mesh makes its surface from eight
/// voxels round a point, so any two of them shape it together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
    low: [i32; 3],
    high: [i32; 3],
    count: usize,
    /// In order, with a gap between any two in one row.
    spans: Vec<Span>,
}

impl Area {
    /// The lowest corner of the box round the area, as a voxel.
    pub fn low(&self) -> [i32; 3] {
        self.low
    }

    /// The highest corner of the box round the area, as a voxel counted in.
    pub fn high(&self) -> [i32; 3] {
        self.high
    }

    /// How many voxels the area has.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The area's voxels, bottom to top, then along Z, then along X.
    pub fn voxels(&self) -> impl Iterator<Item = [i32; 3]> + '_ {
        self.spans
            .iter()
            .flat_map(|s| (s.from..=s.to).map(|x| [x, s.y, s.z]))
    }

    /// Whether a voxel is one of the area's.
    pub fn contains(&self, at: [i32; 3]) -> bool {
        let next = self
            .spans
            .partition_point(|s| (s.y, s.z, s.from) <= (at[1], at[2], at[0]));
        next > 0 && {
            let span = self.spans[next - 1];
            (span.y, span.z) == (at[1], at[2]) && at[0] <= span.to
        }
    }
}

/// What a slot becomes by one answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotChoice {
    pub slot: Slot,
    /// Its colour in `MaterialColors`, for a default material.
    pub color: Option<[u8; 3]>,
}

/// A material slot the two sides changed differently. What only one side changed of it is
/// the same in every choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotQuestion {
    pub slot: u8,
    pub common: SlotChoice,
    pub ours: SlotChoice,
    pub theirs: SlotChoice,
}

impl SlotQuestion {
    /// What the slot becomes by an answer.
    pub fn choice(&self, side: Side) -> &SlotChoice {
        match side {
            Side::Common => &self.common,
            Side::Ours => &self.ours,
            Side::Theirs => &self.theirs,
        }
    }
}

/// A slot of theirs that went to another number, since ours has a different material in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub from: u8,
    pub to: u8,
}

type Chunks = BTreeMap<[i32; 3], Arc<Chunk>>;

/// How the three versions of a voxel or a chunk compare.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    None,
    Ours,
    Theirs,
    Alike,
    Asked,
}

impl Change {
    fn of<T: PartialEq>([common, ours, theirs]: [&T; 3]) -> Change {
        match (ours == common, theirs == common) {
            (true, true) => Change::None,
            (false, true) => Change::Ours,
            (true, false) => Change::Theirs,
            (false, false) if ours == theirs => Change::Alike,
            (false, false) => Change::Asked,
        }
    }

    /// The version that holds the joined value: the common one for what is asked about.
    fn side(self) -> Side {
        match self {
            Change::Ours | Change::Alike => Side::Ours,
            Change::Theirs => Side::Theirs,
            Change::None | Change::Asked => Side::Common,
        }
    }

    /// The change as a bit, to keep which kinds a chunk has.
    fn bit(self) -> u8 {
        match self {
            Change::None => 0,
            Change::Ours => 1,
            Change::Theirs => 2,
            Change::Alike => 4,
            Change::Asked => 8,
        }
    }
}

/// The joined value, or none if both sides changed it differently.
fn three<T: PartialEq + Clone>(of: [&T; 3]) -> Option<T> {
    let change = Change::of(of);
    (change != Change::Asked).then(|| of[change.side() as usize].clone())
}

/// Three versions of a terrain, joined but for its questions.
#[derive(Clone, Debug)]
pub struct Join {
    /// The three versions, theirs with its moved slots.
    versions: [Chunks; 3],
    /// The joined chunks, with the common voxels where there is a question.
    settled: Chunks,
    /// The chunks that either side changed, and the [`Change::bit`]s of what is in each.
    changed: BTreeMap<[i32; 3], u8>,
    areas: Vec<Area>,
    area_answers: Vec<Option<Side>>,
    slots: Slots,
    colors: [[u8; 3]; 21],
    slot_questions: Vec<SlotQuestion>,
    slot_answers: Vec<Option<Side>>,
    moved: Vec<Moved>,
}

/// Joins what two sides made of a common version.
pub fn join(common: &Version, ours: &Version, theirs: &Version) -> Join {
    let given = [common, ours, theirs];
    let mut versions = given.map(|v| chunks_of(&v.grid));
    let slots = join_slots(given, &versions);
    move_slots(&mut versions[Side::Theirs as usize], &slots.moved);

    let mut settled = Chunks::new();
    let mut changed = BTreeMap::new();
    let mut asked = Vec::new();
    let places: BTreeSet<[i32; 3]> = versions.iter().flat_map(|v| v.keys().copied()).collect();
    for at in places {
        let held = [0, 1, 2].map(|side| versions[side].get(&at));
        let change = Change::of([&held[0], &held[1], &held[2]]);
        if change != Change::Asked {
            if change != Change::None {
                changed.insert(at, change.bit());
            }
            if let Some(chunk) = held[change.side() as usize] {
                settled.insert(at, Arc::clone(chunk));
            }
            continue;
        }
        let mut kinds = 0;
        let mut runs = Vec::new();
        for_runs(held, |first, last, voxels| {
            let change = Change::of([&voxels[0], &voxels[1], &voxels[2]]);
            kinds |= change.bit();
            runs.push((voxels[change.side() as usize], last - first + 1));
            if change == Change::Asked {
                push_spans(at, first, last, &mut asked);
            }
        });
        changed.insert(at, kinds);
        let chunk = Chunk::from_runs(runs).expect("the runs cover the chunk");
        if !chunk.is_empty() {
            settled.insert(at, Arc::new(chunk));
        }
    }
    let areas = areas_of(asked);
    Join {
        versions,
        settled,
        changed,
        area_answers: vec![None; areas.len()],
        areas,
        slots: slots.slots,
        colors: slots.colors,
        slot_answers: vec![None; slots.questions.len()],
        slot_questions: slots.questions,
        moved: slots.moved,
    }
}

impl Join {
    /// The areas asked about, in the order of their first voxels, bottom to top.
    pub fn areas(&self) -> &[Area] {
        &self.areas
    }

    /// The slots asked about, in order.
    pub fn slot_questions(&self) -> &[SlotQuestion] {
        &self.slot_questions
    }

    /// The slots of theirs that were given another number. Its voxels went with them; a
    /// script that names such a slot by its number did not.
    pub fn moved(&self) -> &[Moved] {
        &self.moved
    }

    /// Answers the question about an area, by its place in [`Join::areas`]. It may be
    /// answered again.
    pub fn answer_area(&mut self, index: usize, side: Side) {
        self.area_answers[index] = Some(side);
    }

    /// Answers the question about a slot, by its place in [`Join::slot_questions`]. It may
    /// be answered again.
    pub fn answer_slot(&mut self, index: usize, side: Side) {
        self.slot_answers[index] = Some(side);
    }

    /// The answer about an area, if it has one.
    pub fn area_answer(&self, index: usize) -> Option<Side> {
        self.area_answers[index]
    }

    /// The answer about a slot, if it has one.
    pub fn slot_answer(&self, index: usize) -> Option<Side> {
        self.slot_answers[index]
    }

    /// How many questions have no answer yet.
    pub fn open(&self) -> usize {
        let answers = self.area_answers.iter().chain(&self.slot_answers);
        answers.filter(|answer| answer.is_none()).count()
    }

    /// The joined terrain, once every question has an answer.
    pub fn joined(&self) -> Option<Version> {
        if self.open() > 0 {
            return None;
        }
        let (mut slots, mut colors) = (self.slots.clone(), self.colors);
        for (question, side) in self.slot_questions.iter().zip(&self.slot_answers) {
            let choice = question.choice((*side)?);
            put_slot(&mut slots, &mut colors, question.slot, choice);
        }

        // What the answers put in each chunk.
        let mut answers: BTreeMap<[i32; 3], Vec<(Side, Span)>> = BTreeMap::new();
        for (area, side) in self.areas.iter().zip(&self.area_answers) {
            let side = (*side)?;
            if side == Side::Common {
                continue;
            }
            for span in &area.spans {
                let mut from = span.from;
                while from <= span.to {
                    let chunk = [from, span.y, span.z].map(|v| v.div_euclid(CHUNK));
                    let to = span.to.min(chunk[0] * CHUNK + CHUNK - 1);
                    let part = Span { from, to, ..*span };
                    answers.entry(chunk).or_default().push((side, part));
                    from = to + 1;
                }
            }
        }

        let mut grid = Grid::new();
        grid.set_bases(slots.bases());
        for (at, chunk) in &self.settled {
            if !answers.contains_key(at) {
                grid.insert(*at, Arc::clone(chunk));
            }
        }
        for (at, parts) in answers {
            let mut voxels = vec![Voxel::EMPTY; (CHUNK * CHUNK * CHUNK) as usize];
            if let Some(chunk) = self.settled.get(&at) {
                let mut slot = voxels.iter_mut();
                chunk.for_each(|_, _, _, voxel| {
                    if let Some(slot) = slot.next() {
                        *slot = voxel;
                    }
                });
            }
            for (side, span) in parts {
                let [x, y, z] = [span.from, span.y, span.z].map(|v| v.rem_euclid(CHUNK));
                let start = ((y * CHUNK + z) * CHUNK + x) as usize;
                let row = &mut voxels[start..=start + (span.to - span.from) as usize];
                match self.versions[side as usize].get(&at) {
                    Some(chunk) => chunk.row(x, y, z, row),
                    None => row.fill(Voxel::EMPTY),
                }
            }
            let chunk = Chunk::from_runs(voxels.into_iter().map(|voxel| (voxel, 1)));
            grid.insert(at, chunk.expect("every voxel is given"));
        }
        Some(Version {
            grid,
            slots,
            colors,
        })
    }

    /// The places where one version's work meets another's: voxels that touch though no one
    /// of the three versions holds both as they are joined, so nobody has seen them side by
    /// side. They follow the answers; an area with none yet has no border.
    pub fn borders(&self) -> Vec<Area> {
        let [mut common, mut ours, mut theirs, mut alike] = [(); 4].map(|()| Vec::new());
        for (area, side) in self.areas.iter().zip(&self.area_answers) {
            match side {
                Some(Side::Common) => common.extend(&area.spans),
                Some(Side::Ours) => ours.extend(&area.spans),
                Some(Side::Theirs) => theirs.extend(&area.spans),
                None => {}
            }
        }
        let both = Change::Ours.bit() | Change::Theirs.bit();
        for at in self.changed.keys() {
            // Only chunks where two versions may meet are looked through.
            let mut near = 0;
            for slot in 0..27 {
                let by = [slot % 3 - 1, slot / 9 - 1, (slot / 3) % 3 - 1];
                let place: [i32; 3] = std::array::from_fn(|axis| at[axis] + by[axis]);
                near |= self.changed.get(&place).copied().unwrap_or(0);
            }
            if near & both != both && near & Change::Asked.bit() == 0 {
                continue;
            }
            let held = [0, 1, 2].map(|side| self.versions[side].get(at));
            for_runs(held, |first, last, voxels| {
                let into = match Change::of([&voxels[0], &voxels[1], &voxels[2]]) {
                    Change::Ours => &mut ours,
                    Change::Theirs => &mut theirs,
                    Change::Alike => &mut alike,
                    Change::None | Change::Asked => return,
                };
                push_spans(*at, first, last, into);
            });
        }
        let [common, ours, theirs, alike] = [common, ours, theirs, alike].map(Rows::new);
        let mut met = Vec::new();
        for (a, b) in [
            (&ours, &theirs),
            (&ours, &common),
            (&theirs, &common),
            (&alike, &common),
        ] {
            a.meet(b, &mut met);
        }
        areas_of(met)
    }
}

// ----- Chunks -----

fn chunks_of(grid: &Grid) -> Chunks {
    grid.chunks()
        .filter_map(|(at, _)| Some((at, grid.shared(at)?)))
        .collect()
}

/// Calls `each` with the first and last index of every run of voxels that is one voxel in
/// each of three chunks, and those voxels, in order.
fn for_runs(chunks: [Option<&Arc<Chunk>>; 3], mut each: impl FnMut(u32, u32, [Voxel; 3])) {
    let empty = Chunk::filled(Voxel::EMPTY);
    let runs = chunks.map(|chunk| chunk.map_or(&empty, |chunk| &**chunk).run_ends());
    let mut at = [0usize; 3];
    let mut first = 0u32;
    while first < (CHUNK * CHUNK * CHUNK) as u32 {
        let now: [(u16, Voxel); 3] = std::array::from_fn(|side| runs[side][at[side]]);
        let last = now[0].0.min(now[1].0).min(now[2].0);
        each(first, u32::from(last), now.map(|run| run.1));
        for side in 0..3 {
            at[side] += usize::from(now[side].0 == last);
        }
        first = u32::from(last) + 1;
    }
}

/// Adds the voxels of a chunk from one index to another, as spans of the grid.
fn push_spans(chunk: [i32; 3], first: u32, last: u32, into: &mut Vec<Span>) {
    let base = chunk.map(|c| c * CHUNK);
    let (mut first, last) = (first as i32, last as i32);
    while first <= last {
        let end = last.min(first | (CHUNK - 1));
        into.push(Span {
            y: base[1] + first / (CHUNK * CHUNK),
            z: base[2] + (first / CHUNK) % CHUNK,
            from: base[0] + first % CHUNK,
            to: base[0] + end % CHUNK,
        });
        first = end + 1;
    }
}

// ----- Areas -----

/// Spans in order, with a gap between any two in one row, and where each row begins.
struct Rows {
    spans: Vec<Span>,
    /// Each row's Y and Z, and its first span.
    rows: Vec<(i32, i32, usize)>,
}

impl Rows {
    /// Takes spans in any order, which may overlap.
    fn new(mut given: Vec<Span>) -> Rows {
        given.sort_unstable();
        let mut spans: Vec<Span> = Vec::with_capacity(given.len());
        let mut rows = Vec::new();
        for span in given {
            match spans.last_mut() {
                Some(last) if (last.y, last.z) == (span.y, span.z) => {
                    if span.from <= last.to + 1 {
                        last.to = last.to.max(span.to);
                        continue;
                    }
                }
                _ => rows.push((span.y, span.z, spans.len())),
            }
            spans.push(span);
        }
        Rows { spans, rows }
    }

    /// Where the spans of a row are, by the row's place in `rows`.
    fn range(&self, row: usize) -> std::ops::Range<usize> {
        let end = self.rows.get(row + 1).map_or(self.spans.len(), |r| r.2);
        self.rows[row].2..end
    }

    /// Calls `each` with every span of one of these rows and every span of the row at `y`
    /// and `z` of `other` that touch along X, by their places.
    fn touching(
        &self,
        row: usize,
        other: &Rows,
        y: i32,
        z: i32,
        mut each: impl FnMut(usize, usize),
    ) {
        let Ok(found) = other.rows.binary_search_by_key(&(y, z), |r| (r.0, r.1)) else {
            return;
        };
        let (mut a, mut b) = (self.range(row), other.range(found));
        while !a.is_empty() && !b.is_empty() {
            let (one, two) = (self.spans[a.start], other.spans[b.start]);
            if one.from <= two.to + 1 && two.from <= one.to + 1 {
                each(a.start, b.start);
            }
            if one.to < two.to {
                a.start += 1;
            } else {
                b.start += 1;
            }
        }
    }

    /// Adds the voxels of each that touch one of the other.
    fn meet(&self, other: &Rows, into: &mut Vec<Span>) {
        if other.spans.is_empty() {
            return;
        }
        for (row, &(y, z, _)) in self.rows.iter().enumerate() {
            for (dy, dz) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dz| (dy, dz))) {
                self.touching(row, other, y + dy, z + dz, |a, b| {
                    let (a, b) = (self.spans[a], other.spans[b]);
                    for (own, near) in [(a, b), (b, a)] {
                        into.push(Span {
                            from: own.from.max(near.from - 1),
                            to: own.to.min(near.to + 1),
                            ..own
                        });
                    }
                });
            }
        }
    }
}

/// The areas some voxels make, in the order of their first voxels.
fn areas_of(spans: Vec<Span>) -> Vec<Area> {
    fn root(parents: &mut [usize], mut at: usize) -> usize {
        while parents[at] != at {
            parents[at] = parents[parents[at]];
            at = parents[at];
        }
        at
    }
    let rows = Rows::new(spans);
    // Each span's area, as an earlier span of it or itself.
    let mut parents: Vec<usize> = (0..rows.spans.len()).collect();
    for (row, &(y, z, _)) in rows.rows.iter().enumerate() {
        for (dy, dz) in [(0, -1), (-1, -1), (-1, 0), (-1, 1)] {
            rows.touching(row, &rows, y + dy, z + dz, |a, b| {
                let (a, b) = (root(&mut parents, a), root(&mut parents, b));
                parents[a.max(b)] = a.min(b);
            });
        }
    }
    let mut areas: Vec<Area> = Vec::new();
    // Which area each first span began.
    let mut begun = vec![0; rows.spans.len()];
    for (index, &span) in rows.spans.iter().enumerate() {
        let first = root(&mut parents, index);
        let (low, high) = ([span.from, span.y, span.z], [span.to, span.y, span.z]);
        if first == index {
            begun[index] = areas.len();
            areas.push(Area {
                low,
                high,
                count: 0,
                spans: Vec::new(),
            });
        }
        let area = &mut areas[begun[first]];
        for axis in 0..3 {
            area.low[axis] = area.low[axis].min(low[axis]);
            area.high[axis] = area.high[axis].max(high[axis]);
        }
        area.count += (span.to - span.from + 1) as usize;
        area.spans.push(span);
    }
    areas
}

// ----- Material slots -----

struct JoinedSlots {
    slots: Slots,
    colors: [[u8; 3]; 21],
    questions: Vec<SlotQuestion>,
    moved: Vec<Moved>,
}

/// A bit for each slot.
type Mask = u64;

fn mask(voxel: Voxel) -> Mask {
    let slot = if voxel.is_solid() {
        voxel.material.0
    } else {
        0
    };
    1u64.checked_shl(u32::from(slot)).unwrap_or(0)
}

/// The slots some chunks' voxels are of.
fn used(chunks: &Chunks) -> Mask {
    let runs = |chunk: &Arc<Chunk>| chunk.run_ends().iter().fold(0, |m, run| m | mask(run.1));
    chunks.values().fold(0, |m, chunk| m | runs(chunk))
}

/// The slots a side's voxels are of where they are not the common ones.
fn painted(common: &Chunks, side: &Chunks) -> Mask {
    let mut found = 0;
    for (at, chunk) in side {
        let before = common.get(at);
        if before != Some(chunk) {
            for_runs([before, Some(chunk), None], |_, _, [before, now, _]| {
                if before != now {
                    found |= mask(now);
                }
            });
        }
    }
    found
}

fn put_slot(slots: &mut Slots, colors: &mut [[u8; 3]; 21], slot: u8, choice: &SlotChoice) {
    slots.put(slot, choice.slot.clone());
    if let (Some(index), Some(color)) = (Material(slot).color_index(), choice.color) {
        colors[index] = color;
    }
}

fn join_slots(given: [&Version; 3], chunks: &[Chunks; 3]) -> JoinedSlots {
    let [common, ours, theirs] = given;
    let mut out = JoinedSlots {
        slots: common.slots.clone(),
        colors: common.colors,
        questions: Vec::new(),
        moved: Vec::new(),
    };
    let slots_same = ours.slots == common.slots && theirs.slots == common.slots;
    if slots_same && ours.colors == common.colors && theirs.colors == common.colors {
        return out;
    }
    let uses = if slots_same {
        [0; 3]
    } else {
        [0, 1, 2].map(|side| used(&chunks[side]))
    };
    let uses_of = |side: Side, slot: u8| uses[side as usize] >> slot & 1 == 1;
    let any_uses = |slot: u8| SIDES.iter().any(|side| uses_of(*side, slot));
    let is_set = |side: Side, slot: u8| given[side as usize].slots.look(slot).is_some();

    // Where a slot of theirs can go: one nobody set and no voxel is of, those never set
    // before those freed.
    let mut free: Vec<u8> = (FIRST_CUSTOM..SLOTS as u8)
        .filter(|&slot| !any_uses(slot) && SIDES.iter().all(|side| !is_set(*side, slot)))
        .collect();
    free.sort_by_key(|&slot| given.iter().any(|v| *v.slots.slot(slot) != Slot::Unset));
    let mut free = free.into_iter();

    let mut painted_by: [Option<Mask>; 3] = [None; 3];
    let mut moved_slots = Vec::new();
    for slot in 2..SLOTS as u8 {
        let held = given.map(|v| v.slots.slot(slot));
        // A slot with voxels is kept as one that they can be of.
        let kept = |held: &Slot| match held {
            Slot::Unset if any_uses(slot) => Slot::Freed,
            other => other.clone(),
        };
        let was_free =
            slot >= FIRST_CUSTOM && !is_set(Side::Common, slot) && !uses_of(Side::Common, slot);
        if was_free {
            // A side with voxels of a slot it freed has filled it too: with purple.
            let fills = |side: Side| is_set(side, slot) || uses_of(side, slot);
            let joined = match (fills(Side::Ours), fills(Side::Theirs)) {
                (true, false) => Some(held[1].clone()),
                (false, true) => Some(held[2].clone()),
                (false, false) => three(held),
                (true, true) => {
                    let (ours, theirs) = (kept(held[1]), kept(held[2]));
                    if ours != theirs {
                        if let Some(to) = free.next() {
                            out.moved.push(Moved { from: slot, to });
                            moved_slots.push((to, theirs));
                            Some(ours)
                        } else {
                            None
                        }
                    } else {
                        Some(ours)
                    }
                }
            };
            if let Some(joined) = joined {
                out.slots.put(slot, joined);
            } else {
                let [common, ours, theirs] = held.map(|held| SlotChoice {
                    slot: kept(held),
                    color: None,
                });
                out.questions.push(SlotQuestion {
                    slot,
                    common,
                    ours,
                    theirs,
                });
            }
            continue;
        }

        // The look and the colour are joined apart; a slot not set in all three, whole.
        let color = Material(slot)
            .color_index()
            .map(|index| given.map(|v| v.colors[index]));
        let color_joined = color.as_ref().map(|[c, o, t]| three([c, o, t]));
        let mut asked = color_joined == Some(None);
        let choices: [Slot; 3] = if let [Slot::Set(c), Slot::Set(o), Slot::Set(t)] = held {
            let looks = [c, o, t];
            let material = three(looks.map(|l| (l.base, &l.variant)).each_ref());
            let tint = three(looks.map(|l| &l.color));
            asked |= material.is_none() || tint.is_none();
            looks.map(|look| {
                let (base, variant) = material.unwrap_or((look.base, &look.variant));
                Slot::Set(crate::SlotLook {
                    base,
                    variant: variant.clone(),
                    color: tint.unwrap_or(look.color),
                })
            })
        } else {
            let mut joined = three(held);
            // One side freed it while the other made more voxels of it.
            for (freed, other) in [(Side::Ours, Side::Theirs), (Side::Theirs, Side::Ours)] {
                let gone = is_set(Side::Common, slot) && !is_set(freed, slot);
                if gone && held[other as usize] == held[0] {
                    let painted = painted_by[other as usize]
                        .get_or_insert_with(|| painted(&chunks[0], &chunks[other as usize]));
                    if *painted >> slot & 1 == 1 {
                        joined = None;
                    }
                }
            }
            asked |= joined.is_none();
            held.map(|held| joined.clone().unwrap_or_else(|| kept(held)))
        };
        let mut side = 0;
        let [common, ours, theirs] = choices.map(|slot| {
            let color = color.map(|of| color_joined.flatten().unwrap_or(of[side]));
            side += 1;
            SlotChoice { slot, color }
        });
        if asked {
            out.questions.push(SlotQuestion {
                slot,
                common,
                ours,
                theirs,
            });
        } else {
            // With nothing to ask the three choices are one.
            put_slot(&mut out.slots, &mut out.colors, slot, &common);
        }
    }
    // Last, since each of these numbers is also joined above, as the free slot it was.
    for (to, held) in moved_slots {
        out.slots.put(to, held);
    }
    out
}

/// Gives the voxels of moved slots their new numbers. No voxel of the common version is of
/// such a slot, so each of them was changed already and none looks changed for having moved.
fn move_slots(chunks: &mut Chunks, moved: &[Moved]) {
    if moved.is_empty() {
        return;
    }
    let to = |voxel: Voxel| {
        let found = moved.iter().find(|m| Material(m.from) == voxel.material);
        found.map(|m| Material(m.to))
    };
    for chunk in chunks.values_mut() {
        if !chunk.holds_any(|material| moved.iter().any(|m| Material(m.from) == material)) {
            continue;
        }
        let mut first = 0;
        let runs: Vec<(Voxel, u32)> = chunk
            .run_ends()
            .iter()
            .map(|&(last, mut voxel)| {
                voxel.material = to(voxel).unwrap_or(voxel.material);
                let length = u32::from(last) + 1 - first;
                first += length;
                (voxel, length)
            })
            .collect();
        *chunk = Arc::new(Chunk::from_runs(runs).expect("the runs cover the chunk"));
    }
}
