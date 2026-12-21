//! A terrain's voxels across the wire.
//!
//! A running place keeps its terrain's voxels in a [`Live`] grid with the `Terrain`
//! instance, and writes go to that grid, leaving `SmoothGrid` as it was. So the
//! server tells a client the grid as it is now wherever it would tell `SmoothGrid`,
//! and after that sends only the chunks that changed, as [`ToClient::Terrain`]. A
//! chunk's bytes replace it whole, so sending one twice does no harm, and one record
//! of what was sent serves every client.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use placewright_core::{DataModel, InstanceId, Value};
use placewright_terrain::{Grid, Live};

use crate::message::ToClient;
use crate::wire::NetId;

/// The class of the instance that holds a place's terrain.
pub const CLASS: &str = "Terrain";

/// The property that holds a terrain's voxels as a place file stores them.
pub const GRID: &str = "SmoothGrid";

/// The most bytes of changed chunks a server sends in one turn. **Proposed.** What
/// does not fit waits for the next turn, oldest change first; a turn sends at least
/// one chunk, however large. At 60 turns a second it is about 2 MB a second.
pub const TERRAIN_BYTES_PER_TURN: usize = 32 * 1024;

/// The most bytes of chunks one [`ToClient::Terrain`] holds, unless it holds one
/// chunk alone. **Proposed.** Kept small so that one message does not hold up those
/// behind it on the reliable channel for long.
pub const TERRAIN_BYTES_PER_MESSAGE: usize = 8 * 1024;

/// The bytes of a grid with no chunks: its version and its chunk size.
const GRID_HEADER: usize = 2;

/// The live grid of a `Terrain`, brought up to date with its `SmoothGrid`: a new
/// value of the property replaces the grid. `None` for an instance that is not a
/// terrain.
pub fn live(model: &DataModel, terrain: InstanceId) -> Option<Rc<RefCell<Live>>> {
    if model.class_name(terrain).ok().as_deref() != Some(CLASS) {
        return None;
    }
    let live = model.attached::<RefCell<Live>>(terrain).ok()?;
    if let Ok(Value::Bytes(bytes)) = model.get(terrain, GRID) {
        live.borrow_mut().sync(&bytes);
    }
    Some(live)
}

/// The place's terrain: the `Terrain` under `Workspace`.
fn find(model: &DataModel) -> Option<InstanceId> {
    let workspace = model.service("Workspace")?;
    model
        .find_first_child_of_class(workspace, CLASS)
        .ok()
        .flatten()
}

/// Whether a terrain's grid is still what its `SmoothGrid` holds, so that the
/// property's own bytes can cross rather than the grid's made again.
#[derive(Debug, Default)]
pub(crate) struct Unwritten {
    /// The property's value last looked at, and the grid's revision then if the grid
    /// held just what it holds.
    checked: Option<(Rc<[u8]>, Option<u64>)>,
}

impl Unwritten {
    /// What a client is told of a terrain's `SmoothGrid`, whose value is `property`:
    /// that value while nothing has been written to the grid since it was taken,
    /// else the grid as it is now.
    pub(crate) fn told(
        &mut self,
        model: &DataModel,
        terrain: InstanceId,
        property: &Rc<[u8]>,
    ) -> Rc<[u8]> {
        let Some(live) = live(model, terrain) else {
            return Rc::clone(property);
        };
        let mut live = live.borrow_mut();
        let known = self
            .checked
            .as_ref()
            .is_some_and(|(value, _)| Rc::ptr_eq(value, property));
        if !known {
            // Once for each value: the grid may have been written before it was
            // first looked at.
            let same = Grid::decode(property).is_ok_and(|stored| stored == *live.grid());
            let clean = same.then(|| live.grid().revision());
            self.checked = Some((Rc::clone(property), clean));
        }
        let unwritten = self.checked.as_ref().and_then(|(_, clean)| *clean);
        match unwritten {
            Some(at) if live.grid().changed_since(at).next().is_none() => Rc::clone(property),
            _ => live.bytes(),
        }
    }
}

/// What the server has sent of its terrain, for every client at once.
#[derive(Debug, Default)]
pub(crate) struct TerrainSends {
    /// The terrain followed.
    terrain: Option<InstanceId>,
    /// Its `SmoothGrid` when last looked at. Another value crosses whole.
    property: Option<Rc<[u8]>>,
    /// The grid's revision when last looked at.
    seen: u64,
    /// The chunks changed and not yet sent, oldest change first, each once.
    waiting: VecDeque<[i32; 3]>,
    queued: HashSet<[i32; 3]>,
}

impl TerrainSends {
    /// The messages that carry this turn's share of the chunks changed since the
    /// last turn and those still waiting.
    pub(crate) fn turn(
        &mut self,
        model: &DataModel,
        name: impl FnOnce(InstanceId) -> NetId,
    ) -> Vec<ToClient> {
        let found = find(model);
        let Some((terrain, live)) = found.and_then(|id| Some((id, live(model, id)?))) else {
            *self = TerrainSends::default();
            return Vec::new();
        };
        let live = live.borrow();
        let grid = live.grid();
        let now = grid.revision();
        let property = match model.get(terrain, GRID) {
            Ok(Value::Bytes(bytes)) => Some(bytes),
            _ => None,
        };
        let same_property = match (&self.property, &property) {
            (Some(old), Some(new)) => Rc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if self.terrain != Some(terrain) || !same_property {
            // A new terrain, or a new value of its property, which crosses whole as a
            // change this same turn with every chunk waiting here.
            *self = TerrainSends {
                terrain: Some(terrain),
                property,
                seen: now,
                ..TerrainSends::default()
            };
            return Vec::new();
        }
        for chunk in grid.changed_since(self.seen) {
            if self.queued.insert(chunk) {
                self.waiting.push_back(chunk);
            }
        }
        self.seen = now;
        if self.waiting.is_empty() {
            return Vec::new();
        }
        let name = name(terrain);

        let mut messages = Vec::new();
        let mut group: Vec<[i32; 3]> = Vec::new();
        let (mut in_group, mut in_turn) = (0, 0);
        let flush = |group: &mut Vec<[i32; 3]>, messages: &mut Vec<ToClient>| {
            if !group.is_empty() {
                messages.push(ToClient::Terrain {
                    terrain: name,
                    chunks: grid.encode_chunks(group.drain(..)),
                });
            }
        };
        while let Some(&chunk) = self.waiting.front() {
            let size = grid.encode_chunks([chunk]).len() - GRID_HEADER;
            if in_turn > 0 && in_turn + size > TERRAIN_BYTES_PER_TURN {
                break;
            }
            if in_group > 0 && in_group + size > TERRAIN_BYTES_PER_MESSAGE {
                flush(&mut group, &mut messages);
                in_group = 0;
            }
            self.waiting.pop_front();
            self.queued.remove(&chunk);
            group.push(chunk);
            in_group += size;
            in_turn += size;
        }
        flush(&mut group, &mut messages);
        messages
    }
}

/// Puts chunks the server sent into the client's grid of a terrain, after bringing
/// that grid up to date with its `SmoothGrid`. Returns whether it did: not for an
/// instance that is not a terrain, nor for bytes that do not read, which change
/// nothing.
pub fn apply(model: &DataModel, terrain: InstanceId, chunks: &[u8]) -> bool {
    let Some(live) = live(model, terrain) else {
        return false;
    };
    let applied = live.borrow_mut().grid_mut().apply(chunks).is_ok();
    applied
}
