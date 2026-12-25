//! A terrain's voxels across the wire.
//!
//! A running place keeps its terrain's voxels in a [`Live`] grid with the `Terrain`
//! instance, and writes go to that grid, leaving `SmoothGrid` as it was. So the
//! server tells a client the grid as it is now wherever it would tell `SmoothGrid`,
//! and after that sends only the chunks that changed, as [`ToClient::Terrain`]. A
//! chunk's bytes replace it whole, so sending one twice does no harm.
//!
//! With `Workspace.StreamingEnabled` off, one record of what was sent serves every
//! client. With it on, each client is sent only the chunks near its focus, nearest
//! first, as Roblox streams content: see [`Streaming`]. Of the chunks beyond, it is
//! sent the [gist](placewright_terrain::far), in the same message, to draw them by.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use placewright_core::humanoid::ROOT_PART_NAME;
use placewright_core::{DataModel, InstanceId};
use placewright_terrain::far::{self, FAR_BYTE};
use placewright_terrain::{Grid, Live, CHUNK_STUDS};

use crate::messages::message::ToClient;
use crate::messages::wire::NetId;

/// The class of the instance that holds a place's terrain.
pub const CLASS: &str = "Terrain";

/// The property that holds a terrain's voxels as a place file stores them.
pub const GRID: &str = "SmoothGrid";

/// The most bytes of changed chunks a server sends a client in one turn.
/// **Proposed.** What does not fit waits for the next turn; a turn sends at least
/// one chunk, however large. At 60 turns a second it is about 2 MB a second.
pub const TERRAIN_BYTES_PER_TURN: usize = 32 * 1024;

/// The most bytes of chunks one [`ToClient::Terrain`] holds, unless it holds one
/// chunk alone. **Proposed.** Kept small so that one message does not hold up those
/// behind it on the reliable channel for long.
pub const TERRAIN_BYTES_PER_MESSAGE: usize = 8 * 1024;

/// The most bytes of far chunks' gists a server sends a client in one turn, besides
/// [`TERRAIN_BYTES_PER_TURN`]. **Proposed.** A gist is some 20 to 200 bytes, so a turn
/// sends about 50 chunks, and a terrain of 1000 far chunks is seen whole in half a
/// second.
pub const FAR_BYTES_PER_TURN: usize = 4 * 1024;

/// The bytes of a grid with no chunks: its version and its chunk size.
const GRID_HEADER: usize = 2;

/// `Workspace.StreamingMinRadius` and `StreamingTargetRadius` when a place does not
/// set them, in studs, as Roblox's reference gives them.
const DEFAULT_MIN_RADIUS: f32 = 64.0;
const DEFAULT_TARGET_RADIUS: f32 = 1024.0;

/// The live grid of a `Terrain`, brought up to date with its `SmoothGrid`: a new
/// value of the property replaces the grid. `None` for an instance that is not a
/// terrain.
pub fn live(model: &DataModel, terrain: InstanceId) -> Option<Rc<RefCell<Live>>> {
    if model.class_name(terrain).ok().as_deref() != Some(CLASS) {
        return None;
    }
    let live = model.attached::<RefCell<Live>>(terrain).ok()?;
    if let Some(bytes) = model.read(terrain).bytes(GRID) {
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

/// How a place streams its terrain, from `Workspace`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Streaming {
    /// `StreamingMinRadius`: chunks this near a focus are in the joining snapshot,
    /// and are never streamed out.
    pub min_radius: f32,
    /// `StreamingTargetRadius`, at least the least radius: chunks this near a focus
    /// are sent.
    pub target_radius: f32,
    /// Whether `StreamOutBehavior` is `Opportunistic`, so that chunks beyond the
    /// target radius are taken off the client. Otherwise it keeps them: `LowMemory`
    /// streams out only when the client is short of memory, which no client here
    /// says.
    pub drop_beyond: bool,
}

impl Streaming {
    /// How the place streams, or `None` when `Workspace.StreamingEnabled` is off.
    pub fn of(model: &DataModel) -> Option<Streaming> {
        let workspace = model.service("Workspace")?;
        let read = model.read(workspace);
        if !read.flag("StreamingEnabled", false) {
            return None;
        }
        let min_radius = read
            .number("StreamingMinRadius", DEFAULT_MIN_RADIUS)
            .max(0.0);
        let target_radius = read
            .number("StreamingTargetRadius", DEFAULT_TARGET_RADIUS)
            .max(min_radius);
        let drop_beyond = read.item_name("StreamOutBehavior").as_deref() == Some("Opportunistic");
        Some(Streaming {
            min_radius,
            target_radius,
            drop_beyond,
        })
    }
}

/// The bytes of one empty chunk in a message.
fn empty_chunk_size() -> usize {
    Grid::new().encode_chunks([[0; 3]]).len() - GRID_HEADER
}

/// The square of the distance from a point to the nearest point of a chunk, in
/// studs.
fn distance2(chunk: [i32; 3], point: [f32; 3]) -> f32 {
    let mut sum = 0.0;
    for axis in 0..3 {
        let low = chunk[axis] as f32 * CHUNK_STUDS;
        let near = point[axis].clamp(low, low + CHUNK_STUDS);
        sum += (near - point[axis]).powi(2);
    }
    sum
}

/// The square of the distance from the nearest focus to a chunk.
fn nearest2(chunk: [i32; 3], foci: &[[f32; 3]]) -> f32 {
    foci.iter()
        .map(|focus| distance2(chunk, *focus))
        .fold(f32::INFINITY, f32::min)
}

fn within(chunk: [i32; 3], foci: &[[f32; 3]], radius: f32) -> bool {
    nearest2(chunk, foci) <= radius * radius
}

fn chunk_of(point: [f32; 3]) -> [i32; 3] {
    point.map(|v| (v / CHUNK_STUDS).floor() as i32)
}

/// Calls `each` with every chunk place within `radius` of a focus, each once for each
/// focus it is near. Costs by the radius, not by the grid.
fn around(foci: &[[f32; 3]], radius: f32, mut each: impl FnMut([i32; 3])) {
    let reach = (radius / CHUNK_STUDS).ceil() as i32;
    for focus in foci {
        let home = chunk_of(*focus);
        for x in home[0] - reach..=home[0] + reach {
            for y in home[1] - reach..=home[1] + reach {
                for z in home[2] - reach..=home[2] + reach {
                    let chunk = [x, y, z];
                    if distance2(chunk, *focus) <= radius * radius {
                        each(chunk);
                    }
                }
            }
        }
    }
}

/// Where a focus instance is: a part's position, or a model's primary part's, or
/// for a character with none, its root part's.
fn position(model: &DataModel, id: InstanceId) -> Option<[f32; 3]> {
    let place = |id| Some(model.read(id).cframe("CFrame")?.position);
    if let Some(position) = place(id) {
        return Some(position);
    }
    let primary = model.read(id).instance("PrimaryPart");
    let part = primary
        .filter(|part| model.contains(*part))
        .or_else(|| model.find_first_child(id, ROOT_PART_NAME).ok().flatten());
    place(part?)
}

/// The focus of a player: its `ReplicationFocus` if that is set, else its
/// character.
pub(crate) fn player_focus(model: &DataModel, player: InstanceId) -> Option<[f32; 3]> {
    let named = |name: &str| {
        let named = model.read(player).instance(name);
        named.filter(|id| model.contains(*id))
    };
    let focus = named("ReplicationFocus").or_else(|| named("Character"))?;
    position(model, focus)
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

/// What one client holds of the terrain while the place streams. About 40 bytes a
/// chunk it holds, and as much again for one waiting to be sent.
#[derive(Debug, Default)]
pub(crate) struct ViewTerrain {
    /// The terrain whose grid the client was told while the place streams; none
    /// until then, and nothing is streamed to it.
    terrain: Option<InstanceId>,
    /// The chunks the client holds, each with the server's stamp of the chunk when
    /// it was sent. The client may hold a chunk that is no longer what the server
    /// has: one out of range that changed, kept under `LowMemory`.
    held: HashMap<[i32; 3], u64>,
    /// The chunks of the foci when the range was last worked out.
    homes: Vec<[i32; 3]>,
    /// The foci last known, kept while the player has none.
    foci: Vec<[f32; 3]>,
    /// Chunks to send, nearest first once sorted, each once.
    waiting: VecDeque<[i32; 3]>,
    queued: HashSet<[i32; 3]>,
    sorted: bool,
    /// Held chunks beyond the range, to be dropped, nearest first.
    leaving: Vec<[i32; 3]>,
    /// Places the server asked to stream around, each until a time by the server's
    /// clock.
    requests: Vec<([f32; 3], f64)>,
    /// The chunks the client was sent the gist of, each with the server's stamp of the
    /// chunk then; those to send it of, nearest first at the start; and whether it has
    /// been sent any since it was told the terrain.
    gists: HashMap<[i32; 3], u64>,
    far: VecDeque<[i32; 3]>,
    far_queued: HashSet<[i32; 3]>,
    far_begun: bool,
}

impl ViewTerrain {
    /// Asks that the chunks around a point be streamed to the client until a time,
    /// as well as those around its focus.
    pub(crate) fn request(&mut self, position: [f32; 3], until: f64) {
        self.requests.push((position, until));
    }

    /// Queues a chunk whose gist the client is to be sent.
    fn want_gist(&mut self, chunk: [i32; 3]) {
        if self.far_queued.insert(chunk) {
            self.far.push_back(chunk);
        }
    }

    /// How many chunks the client holds while the place streams.
    pub(crate) fn held(&self) -> usize {
        self.held.len()
    }

    /// The foci now: the player's, kept from before if it has none now, and the
    /// places asked for.
    fn foci(&mut self, model: &DataModel, player: Option<InstanceId>) -> Vec<[f32; 3]> {
        let own = player.and_then(|player| player_focus(model, player));
        let mut foci: Vec<[f32; 3]> = match own {
            Some(focus) => vec![focus],
            None => self.foci.iter().take(1).copied().collect(),
        };
        foci.extend(self.requests.iter().map(|(at, _)| *at));
        self.foci.clone_from(&foci);
        foci
    }
}

/// What the server has sent of its terrain.
#[derive(Debug, Default)]
pub(crate) struct TerrainSends {
    /// The terrain followed.
    terrain: Option<InstanceId>,
    /// Its `SmoothGrid` when last looked at. Another value crosses whole.
    property: Option<Rc<[u8]>>,
    /// The grid's revision when last looked at.
    seen: u64,
    /// For each chunk changed since the terrain was followed, the revision at which
    /// it last did; a chunk not here has its stamp 0.
    stamps: HashMap<[i32; 3], u64>,
    /// The chunks changed in this turn, each once.
    changed: Vec<[i32; 3]>,
    /// While the place does not stream: the chunks changed and not yet sent, oldest
    /// change first, each once, and the messages of this turn for every client.
    waiting: VecDeque<[i32; 3]>,
    queued: HashSet<[i32; 3]>,
    shared: Vec<ToClient>,
    /// The bytes of each chunk sent in this turn, so it is measured once.
    sizes: HashMap<[i32; 3], usize>,
    /// Each far chunk's gist and the stamp of the chunk it was made of, kept for every
    /// client.
    gists: HashMap<[i32; 3], (u64, Rc<[u8]>)>,
}

/// Puts chunks into messages: at most [`TERRAIN_BYTES_PER_MESSAGE`] of chunks in
/// one, unless it holds one chunk alone.
struct Packer<'a> {
    grid: &'a Grid,
    name: NetId,
    messages: Vec<ToClient>,
    group: Vec<[i32; 3]>,
    in_group: usize,
}

impl Packer<'_> {
    fn push(&mut self, chunk: [i32; 3], size: usize) {
        if self.in_group > 0 && self.in_group + size > TERRAIN_BYTES_PER_MESSAGE {
            self.flush();
        }
        self.group.push(chunk);
        self.in_group += size;
    }

    fn flush(&mut self) {
        if !self.group.is_empty() {
            self.messages.push(ToClient::Terrain {
                terrain: self.name,
                chunks: self.grid.encode_chunks(self.group.drain(..)),
            });
        }
        self.in_group = 0;
    }

    fn finish(mut self) -> Vec<ToClient> {
        self.flush();
        self.messages
    }
}

impl TerrainSends {
    fn stamp(&self, chunk: [i32; 3]) -> u64 {
        self.stamps.get(&chunk).copied().unwrap_or(0)
    }

    fn size(&mut self, grid: &Grid, chunk: [i32; 3]) -> usize {
        *self
            .sizes
            .entry(chunk)
            .or_insert_with(|| grid.encode_chunks([chunk]).len() - GRID_HEADER)
    }

    /// Reads what changed in the grid since the last turn, and while the place does
    /// not stream, makes this turn's messages for every client.
    pub(crate) fn turn(&mut self, model: &DataModel, name: impl FnOnce(InstanceId) -> NetId) {
        self.shared.clear();
        self.changed.clear();
        self.sizes.clear();
        let found = find(model);
        let Some((terrain, live)) = found.and_then(|id| Some((id, live(model, id)?))) else {
            *self = TerrainSends::default();
            return;
        };
        let live = live.borrow();
        let grid = live.grid();
        let now = grid.revision();
        let property = model.read(terrain).bytes(GRID);
        let same_property = match (&self.property, &property) {
            (Some(old), Some(new)) => Rc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if self.terrain != Some(terrain) || !same_property {
            // A new terrain, or a new value of its property, which crosses whole as a
            // change this same turn with every chunk changed before it.
            *self = TerrainSends {
                terrain: Some(terrain),
                property,
                seen: now,
                ..TerrainSends::default()
            };
            return;
        }
        for chunk in grid.changed_since(self.seen) {
            self.stamps.insert(chunk, now);
            self.changed.push(chunk);
        }
        self.seen = now;
        if Streaming::of(model).is_some() {
            self.waiting.clear();
            self.queued.clear();
            return;
        }
        for &chunk in &self.changed {
            if self.queued.insert(chunk) {
                self.waiting.push_back(chunk);
            }
        }
        if self.waiting.is_empty() {
            return;
        }
        let mut packer = Packer {
            grid,
            name: name(terrain),
            messages: Vec::new(),
            group: Vec::new(),
            in_group: 0,
        };
        let mut in_turn = 0;
        while let Some(&chunk) = self.waiting.front() {
            let size = grid.encode_chunks([chunk]).len() - GRID_HEADER;
            if in_turn > 0 && in_turn + size > TERRAIN_BYTES_PER_TURN {
                break;
            }
            self.waiting.pop_front();
            self.queued.remove(&chunk);
            packer.push(chunk, size);
            in_turn += size;
        }
        self.shared = packer.finish();
    }

    /// What a client is told of the terrain's `SmoothGrid` while the place streams:
    /// the chunks within the least radius of its foci. The rest of its range follows
    /// as chunks. `whole` gives the bytes of the whole grid, for when the near chunks
    /// are all there is.
    pub(crate) fn told_near(
        &self,
        model: &DataModel,
        terrain: InstanceId,
        view: &mut ViewTerrain,
        player: Option<InstanceId>,
        streaming: Streaming,
        whole: impl FnOnce() -> Rc<[u8]>,
    ) -> Rc<[u8]> {
        let Some(live) = live(model, terrain) else {
            return whole();
        };
        let foci = view.foci(model, player);
        let requests = std::mem::take(&mut view.requests);
        *view = ViewTerrain {
            terrain: Some(terrain),
            foci,
            requests,
            ..ViewTerrain::default()
        };
        let bytes = {
            let live = live.borrow();
            let grid = live.grid();
            let mut near = Vec::new();
            around(&view.foci, streaming.min_radius, |chunk| {
                if grid.chunk(chunk).is_some() && !view.held.contains_key(&chunk) {
                    view.held.insert(chunk, self.stamp(chunk));
                    near.push(chunk);
                }
            });
            if near.len() == grid.chunk_count() {
                None
            } else {
                near.sort_unstable();
                Some(Rc::from(grid.encode_chunks(near)))
            }
        };
        bytes.unwrap_or_else(whole)
    }

    /// The messages for one client this turn, after its changes: while the place
    /// streams, the chunks that came into its range or changed in it, nearest first,
    /// and those it is to drop; otherwise what every client is sent. `now` is the
    /// server's clock, for the places asked for.
    pub(crate) fn for_view(
        &mut self,
        model: &DataModel,
        view: &mut ViewTerrain,
        player: Option<InstanceId>,
        now: f64,
        name: impl FnOnce(InstanceId) -> NetId,
    ) -> Vec<ToClient> {
        let Some(streaming) = Streaming::of(model) else {
            return self.shared.clone();
        };
        let Some(terrain) = self
            .terrain
            .filter(|terrain| view.terrain == Some(*terrain))
        else {
            return Vec::new();
        };
        let Some(live) = live(model, terrain) else {
            return Vec::new();
        };
        let live = live.borrow();
        let grid = live.grid();
        let target = streaming.target_radius;

        view.requests.retain(|(_, until)| *until > now);
        let foci = view.foci(model, player);
        let homes: Vec<[i32; 3]> = foci.iter().map(|focus| chunk_of(*focus)).collect();
        if homes != view.homes {
            // The range moved: what came into it is queued, and what left it is to
            // be dropped if the place says so.
            view.homes = homes;
            if !view.far_begun && !foci.is_empty() {
                // The first time it is anywhere: the gist of all that is out of range.
                let mut far: Vec<[i32; 3]> = grid
                    .chunks()
                    .map(|(chunk, _)| chunk)
                    .filter(|chunk| !within(*chunk, &foci, target))
                    .collect();
                far.sort_by_cached_key(|chunk| (nearest2(*chunk, &foci).to_bits(), *chunk));
                far.into_iter().for_each(|chunk| view.want_gist(chunk));
            }
            around(&foci, target, |chunk| {
                let held = view.held.get(&chunk);
                let wanted = grid.chunk(chunk).is_some() || held.is_some();
                if wanted && held != Some(&self.stamp(chunk)) && view.queued.insert(chunk) {
                    view.waiting.push_back(chunk);
                }
            });
            if streaming.drop_beyond {
                view.leaving = view
                    .held
                    .keys()
                    .filter(|chunk| !within(**chunk, &foci, target))
                    .copied()
                    .collect();
                for chunk in view.leaving.clone() {
                    if view.gists.get(&chunk) != Some(&self.stamp(chunk)) {
                        view.want_gist(chunk);
                    }
                }
                // Farthest last, so the farthest go first.
                let order = |chunk: &[i32; 3]| (nearest2(*chunk, &foci), *chunk);
                view.leaving
                    .sort_unstable_by(|a, b| order(a).partial_cmp(&order(b)).expect("finite"));
            }
            view.sorted = false;
        }
        for &chunk in &self.changed {
            let near = within(chunk, &foci, target);
            if near && view.queued.insert(chunk) {
                view.waiting.push_back(chunk);
                view.sorted = false;
            }
            // One in range that is emptied would else be drawn from its old gist.
            if (!near && !foci.is_empty()) || view.gists.contains_key(&chunk) {
                view.want_gist(chunk);
            }
        }
        if view.waiting.is_empty() && view.leaving.is_empty() && view.far.is_empty() {
            return Vec::new();
        }
        if !view.sorted {
            let order = |chunk: &[i32; 3]| (nearest2(*chunk, &foci), *chunk);
            view.waiting
                .make_contiguous()
                .sort_unstable_by(|a, b| order(a).partial_cmp(&order(b)).expect("finite"));
            view.sorted = true;
        }
        let name = name(terrain);
        let mut packer = Packer {
            grid,
            name,
            messages: Vec::new(),
            group: Vec::new(),
            in_group: 0,
        };
        let mut in_turn = 0;
        while let Some(&chunk) = view.waiting.front() {
            let stamp = self.stamp(chunk);
            let exists = grid.chunk(chunk).is_some();
            let held = view.held.get(&chunk).copied();
            let needed =
                within(chunk, &foci, target) && held != Some(stamp) && (exists || held.is_some());
            if needed {
                let size = self.size(grid, chunk);
                if in_turn > 0 && in_turn + size > TERRAIN_BYTES_PER_TURN {
                    break;
                }
                packer.push(chunk, size);
                in_turn += size;
                if exists {
                    view.held.insert(chunk, stamp);
                } else {
                    view.held.remove(&chunk);
                }
            } else if exists && held.is_none() {
                // It left the range before it could be sent.
                view.want_gist(chunk);
            }
            view.waiting.pop_front();
            view.queued.remove(&chunk);
        }
        let mut messages = packer.finish();
        messages.extend(self.far(grid, view, name));

        // What left the range goes as empty chunks, so the client takes them out,
        // in what the turn has left.
        let empty = Grid::new();
        let mut packer = Packer {
            grid: &empty,
            name,
            messages: Vec::new(),
            group: Vec::new(),
            in_group: 0,
        };
        let size = empty_chunk_size();
        while let Some(&chunk) = view.leaving.last() {
            if !within(chunk, &foci, target) && view.held.contains_key(&chunk) {
                if in_turn > 0 && in_turn + size > TERRAIN_BYTES_PER_TURN {
                    break;
                }
                packer.push(chunk, size);
                in_turn += size;
                view.held.remove(&chunk);
            }
            view.leaving.pop();
        }
        messages.extend(packer.finish());
        messages
    }
}

impl TerrainSends {
    /// The message of the gists a client waits for, as many as one turn sends.
    fn far(&mut self, grid: &Grid, view: &mut ViewTerrain, name: NetId) -> Option<ToClient> {
        let mut gists = Vec::new();
        let mut in_turn = 0;
        while in_turn < FAR_BYTES_PER_TURN {
            let Some(chunk) = view.far.pop_front() else {
                break;
            };
            view.far_queued.remove(&chunk);
            let stamp = self.stamp(chunk);
            let sent = view.gists.get(&chunk).copied();
            let exists = grid.chunk(chunk).is_some();
            if sent == Some(stamp) || !(exists || sent.is_some()) {
                continue;
            }
            if exists {
                view.gists.insert(chunk, stamp);
            } else {
                view.gists.remove(&chunk);
            }
            let kept = self.gists.get(&chunk).filter(|(made, _)| *made == stamp);
            let gist = match kept {
                Some((_, gist)) => Rc::clone(gist),
                None => {
                    let gist: Rc<[u8]> = far::gist(grid, chunk).into();
                    self.gists.insert(chunk, (stamp, Rc::clone(&gist)));
                    gist
                }
            };
            in_turn += gist.len();
            gists.push(gist);
        }
        if gists.is_empty() {
            return None;
        }
        // The first lets go of any the client had of the terrain before this.
        let anew = !std::mem::replace(&mut view.far_begun, true);
        Some(ToClient::Terrain {
            terrain: name,
            chunks: far::message(anew, gists.iter().map(|gist| &gist[..])),
        })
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
    let mut live = live.borrow_mut();
    if chunks.first() == Some(&FAR_BYTE) {
        live.far_mut().apply(chunks).is_ok()
    } else {
        live.grid_mut().apply(chunks).is_ok()
    }
}
