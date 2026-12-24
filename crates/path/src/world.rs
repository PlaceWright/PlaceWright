//! The tiles read so far, and which of them are still true.

use std::collections::HashMap;
use std::rc::Rc;

use crate::area::Areas;
use crate::found::Leg;
use crate::graph::{split, Graph, Near, Room};
use crate::jump;
use crate::tile::{Builder, Tile, CELLS, TILE};
use crate::{Agent, STEP};

/// Hands over what is solid.
pub trait Source {
    /// Gives the builder every solid, the ground, the water and the regions that reach
    /// into its [`bounds`](Builder::bounds), and returns what that cost beyond the
    /// builder's own work.
    fn gather(&mut self, into: &mut Builder<'_>) -> u32;
}

/// The most tiles kept. Past it those not used of late go.
const MOST_TILES: usize = 2048;

/// How many times [`World::begin`] is called before a tile not used is an old one.
const OLD: u64 = 120;

/// What reading a tile costs at the least, in nodes looked at, and then what working out
/// where an agent can be in it does, and where it can jump to from one floor.
const TILE_WORK: i64 = 200;
const GRAPH_WORK: i64 = 70;

/// How many crossings of a cell cost as much as one node.
const CELL_WORK: i64 = 8;

/// The number of a kind of agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Size(usize);

#[derive(Debug)]
struct Sized {
    key: [u32; 2],
    room: Rc<Room>,
    /// How many tiles away what a graph is made from can be.
    reach: i32,
    graphs: HashMap<[i32; 2], (Rc<Graph>, u64)>,
}

/// The world as searches know it.
#[derive(Debug, Default)]
pub struct World {
    pub(crate) areas: Areas,
    tiles: HashMap<[i32; 2], (Rc<Tile>, u64)>,
    sizes: Vec<Sized>,
    now: u64,
    built: u64,
}

/// Takes out what is kept for the tiles between two and up to `by` round them.
fn forget<T>(kept: &mut HashMap<[i32; 2], T>, low: [i32; 2], high: [i32; 2], by: i32) {
    let low = low.map(|n| n.saturating_sub(by));
    let high = high.map(|n| n.saturating_add(by));
    let wide = |n: usize| (i64::from(high[n]) - i64::from(low[n]) + 1).max(0) as u64;
    if wide(0).saturating_mul(wide(1)) > kept.len() as u64 {
        kept.retain(|at, _| !(0..2).all(|n| at[n] >= low[n] && at[n] <= high[n]));
        return;
    }
    for z in low[1]..=high[1] {
        for x in low[0]..=high[0] {
            kept.remove(&[x, z]);
        }
    }
}

impl World {
    /// Begins a round of searches: tiles not used for many rounds may go.
    pub fn begin(&mut self) {
        self.now += 1;
        let now = self.now;
        let graphs: usize = self.sizes.iter().map(|size| size.graphs.len()).sum();
        if self.tiles.len().max(graphs) > MOST_TILES {
            self.tiles.retain(|_, (_, used)| *used + OLD > now);
            for size in &mut self.sizes {
                size.graphs.retain(|_, (_, used)| *used + OLD > now);
            }
        }
    }

    /// Says something changed between two corners along the ground.
    pub fn changed(&mut self, low: [f32; 2], high: [f32; 2]) {
        if !low.iter().chain(&high).all(|n| n.is_finite()) {
            return self.clear();
        }
        let tile = |n: f32| (n / TILE as f32).floor() as i32;
        // What only touches a tile's side may be in the cell on either side of it.
        let low = low.map(|n| tile(n - 0.01));
        let high = high.map(|n| tile(n + 0.01));
        forget(&mut self.tiles, low, high, 0);
        for size in &mut self.sizes {
            forget(&mut size.graphs, low, high, size.reach);
        }
    }

    /// Forgets every tile.
    pub fn clear(&mut self) {
        self.tiles.clear();
        for size in &mut self.sizes {
            size.graphs.clear();
        }
    }

    /// Whether nothing is kept.
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// How many tiles were read so far, counting each time one is read again.
    pub fn tiles_built(&self) -> u64 {
        self.built
    }

    pub(crate) fn size(&mut self, agent: &Agent) -> Size {
        let key = [agent.room().to_bits(), agent.tall().to_bits()];
        if let Some(at) = self.sizes.iter().position(|size| size.key == key) {
            return Size(at);
        }
        let room = Rc::new(Room::of(agent));
        self.sizes.push(Sized {
            key,
            reach: jump::tiles_near(&room),
            room,
            graphs: HashMap::new(),
        });
        Size(self.sizes.len() - 1)
    }

    pub(crate) fn tile(
        &mut self,
        source: &mut dyn Source,
        at: [i32; 2],
        work: &mut i64,
    ) -> Rc<Tile> {
        let now = self.now;
        if let Some((tile, used)) = self.tiles.get_mut(&at) {
            *used = now;
            return Rc::clone(tile);
        }
        let mut builder = Builder::new(&mut self.areas, at);
        let gathered = source.gather(&mut builder);
        let (tile, crossed) = builder.finish();
        self.built += 1;
        *work -= TILE_WORK + (i64::from(gathered) + i64::from(crossed)) / CELL_WORK;
        let tile = Rc::new(tile);
        self.tiles.insert(at, (Rc::clone(&tile), now));
        tile
    }

    pub(crate) fn room(&self, size: Size) -> Rc<Room> {
        Rc::clone(&self.sizes[size.0].room)
    }

    pub(crate) fn near(
        &mut self,
        source: &mut dyn Source,
        at: [i32; 2],
        reach: i32,
        work: &mut i64,
    ) -> Near {
        Near::new(at, reach, |at| self.tile(source, at, work))
    }

    pub(crate) fn graph(
        &mut self,
        source: &mut dyn Source,
        size: Size,
        at: [i32; 2],
        work: &mut i64,
    ) -> Rc<Graph> {
        let now = self.now;
        if let Some((graph, used)) = self.sizes[size.0].graphs.get_mut(&at) {
            *used = now;
            return Rc::clone(graph);
        }
        let room = Rc::clone(&self.sizes[size.0].room);
        let reach = (room.reach() + 1 + TILE - 1) / TILE;
        let near = self.near(source, at, reach, work);
        let (graph, looked) = Graph::new(at, &near, &room);
        *work -= GRAPH_WORK + i64::from(looked) / CELL_WORK;
        let graph = Rc::new(graph);
        let kept = (Rc::clone(&graph), now);
        self.sizes[size.0].graphs.insert(at, kept);
        graph
    }

    /// The open node of a cell nearest to a height, no further from it than a step.
    pub(crate) fn node_at(
        &mut self,
        source: &mut dyn Source,
        size: Size,
        cell: [i32; 2],
        y: f32,
        work: &mut i64,
    ) -> Option<(Rc<Graph>, u32)> {
        let (tile, place) = split(cell);
        debug_assert!(place < CELLS);
        let graph = self.graph(source, size, tile, work);
        let off = |node: &u32| (graph.floor(*node).y - y).abs();
        let nearest = graph
            .open(place)
            .min_by(|a, b| off(a).total_cmp(&off(b)))
            .filter(|node| off(node) <= STEP)?;
        Some((graph, nearest))
    }

    /// Whether a part of a path that was found can still be walked by that agent.
    pub fn is_open(
        &mut self,
        source: &mut dyn Source,
        agent: &Agent,
        leg: &Leg,
        work: &mut i64,
    ) -> bool {
        let size = self.size(agent);
        *work -= leg.cells.len() as i64;
        let all_open = leg
            .cells
            .iter()
            .all(|(cell, y)| self.node_at(source, size, *cell, *y, work).is_some());
        let (Some(from), Some(to)) = (leg.cells.first(), leg.cells.last()) else {
            return true;
        };
        if !all_open || !leg.jumps {
            return all_open;
        }
        let room = Rc::clone(&self.sizes[size.0].room);
        let near = self.near(source, split(from.0).0, jump::tiles_near(&room), work);
        jump::is_clear(&near, &room, *from, *to)
    }
}
