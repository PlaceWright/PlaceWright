//! Where one kind of agent can be in a tile, and which way it can walk on from there.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::jump::Jump;
use crate::tile::{Floor, Tile, CELLS, TILE};
use crate::{Agent, STEP};

/// The ways from a cell to those round it: the four sides, then the corners, each after
/// the two sides it lies between.
pub(crate) const WAYS: [[i32; 2]; 8] = [
    [1, 0],
    [-1, 0],
    [0, 1],
    [0, -1],
    [1, 1],
    [-1, 1],
    [1, -1],
    [-1, -1],
];

/// The two sides each corner lies between.
const BESIDE: [[usize; 2]; 4] = [[0, 2], [1, 2], [0, 3], [1, 3]];

/// How far the middle of a cell is from its corner. Nothing is between two cells that
/// meet at a corner if both have more room than this.
const CORNER: f32 = 0.71;

/// No way on.
pub(crate) const NONE: u8 = u8::MAX;

/// How far each way of [`WAYS`] is, in studs.
pub(crate) fn stride(way: usize) -> f32 {
    if way < 4 {
        1.0
    } else {
        std::f32::consts::SQRT_2
    }
}

/// The tile a cell is in, and its place there.
pub(crate) fn split(cell: [i32; 2]) -> ([i32; 2], usize) {
    let [x, z] = cell.map(|n| n.rem_euclid(TILE));
    (cell.map(|n| n.div_euclid(TILE)), (z * TILE + x) as usize)
}

/// The middle of a cell.
pub(crate) fn centre(cell: [i32; 2]) -> [f32; 2] {
    cell.map(|n| n as f32 + 0.5)
}

/// A tile and those round it.
pub(crate) struct Near {
    at: [i32; 2],
    reach: i32,
    tiles: Vec<Rc<Tile>>,
}

impl Near {
    /// The tiles up to `reach` away from the one at `at`, as `tile` gives them.
    pub(crate) fn new(
        at: [i32; 2],
        reach: i32,
        mut tile: impl FnMut([i32; 2]) -> Rc<Tile>,
    ) -> Near {
        let side = -reach..=reach;
        let all = side
            .clone()
            .flat_map(|z| side.clone().map(move |x| [at[0] + x, at[1] + z]));
        Near {
            at,
            reach,
            tiles: all.map(&mut tile).collect(),
        }
    }

    /// The tile a cell is in and its place there. The cell is no further than the tiles.
    pub(crate) fn cell(&self, cell: [i32; 2]) -> (&Tile, usize) {
        let (tile, place) = split(cell);
        let wide = self.reach * 2 + 1;
        let [x, z] = [0, 1].map(|n| (tile[n] - self.at[n] + self.reach).clamp(0, wide - 1));
        (&self.tiles[(z * wide + x) as usize], place)
    }

    fn middle(&self) -> &Rc<Tile> {
        &self.tiles[self.tiles.len() / 2]
    }
}

/// The room an agent needs round it: the cells near enough to matter, from the middle
/// outwards, each with the one before it on the way there.
#[derive(Debug)]
pub(crate) struct Room {
    cells: Vec<([i32; 2], usize)>,
    pub(crate) radius: f32,
    pub(crate) height: f32,
}

impl Room {
    pub(crate) fn of(agent: &Agent) -> Room {
        let radius = agent.room();
        let reach = (radius + 0.5).ceil() as i32;
        let near = |n: i32| (n.abs() as f32 - 0.5).max(0.0);
        let mut cells: Vec<[i32; 2]> = (-reach..=reach)
            .flat_map(|z| (-reach..=reach).map(move |x| [x, z]))
            .filter(|[x, z]| near(*x).hypot(near(*z)) < radius)
            .collect();
        cells.sort_by_key(|[x, z]| (x * x + z * z, *z, *x));
        let before = |[x, z]: [i32; 2]| match x.abs().cmp(&z.abs()) {
            std::cmp::Ordering::Greater => [x - x.signum(), z],
            std::cmp::Ordering::Less => [x, z - z.signum()],
            std::cmp::Ordering::Equal => [x - x.signum(), z - z.signum()],
        };
        let places: HashMap<[i32; 2], usize> =
            cells.iter().enumerate().map(|(n, at)| (*at, n)).collect();
        let cells = cells
            .iter()
            .map(|at| (*at, places.get(&before(*at)).copied().unwrap_or(0)))
            .collect();
        Room {
            cells,
            radius,
            height: agent.tall(),
        }
    }

    /// How many cells away what is near can be.
    pub(crate) fn reach(&self) -> i32 {
        (self.radius + 0.5).ceil() as i32
    }

    /// Whether the agent has room on a floor. What it can step onto is not in its way:
    /// the ground is followed outwards from where it stands, so that stairs and slopes
    /// are ground and a wall that stands on them is not.
    fn is_clear(&self, near: &Near, cell: [i32; 2], y: f32, ground: &mut Vec<f32>) -> bool {
        ground.clear();
        for (n, (offset, before)) in self.cells.iter().enumerate() {
            let (tile, place) = near.cell([cell[0] + offset[0], cell[1] + offset[1]]);
            let mut here = if n == 0 { y } else { ground[*before] };
            if n > 0 {
                let floors = tile.floors[tile.floors_of(place)].iter();
                let next = floors
                    .map(|floor| floor.y)
                    .filter(|floor| (floor - here).abs() <= STEP)
                    .min_by(|a, b| (a - here).abs().total_cmp(&(b - here).abs()));
                here = next.unwrap_or(here);
            }
            ground.push(here);
            let (low, high) = (here.max(y) + STEP, y + self.height - 0.05);
            let away = offset.map(|n| -n as f32);
            let hit = tile.obstacles(place).iter().any(|solid| {
                solid.high > low
                    && solid.low < high
                    && solid.distance(away[0], away[1]) < self.radius
            });
            if hit {
                return false;
            }
        }
        true
    }

    /// How high the agent must pass over a cell to clear what is there: `from` or more.
    /// `None` if it would be over `most`.
    pub(crate) fn over(&self, near: &Near, cell: [i32; 2], from: f32, most: f32) -> Option<f32> {
        let mut level = from;
        // Each solid it is lifted over may lift it into another.
        loop {
            let mut next = level;
            for (offset, _) in &self.cells {
                let (tile, place) = near.cell([cell[0] + offset[0], cell[1] + offset[1]]);
                let away = offset.map(|n| -n as f32);
                for solid in tile.obstacles(place) {
                    if solid.high > next + 0.05
                        && solid.low < next + self.height - 0.05
                        && solid.distance(away[0], away[1]) < self.radius
                    {
                        next = solid.high;
                    }
                }
                if next > most {
                    return None;
                }
            }
            if next <= level {
                return Some(level);
            }
            level = next;
        }
    }

    /// Whether nothing is in an upright shaft over a cell, from one height to another.
    pub(crate) fn is_shaft(&self, near: &Near, cell: [i32; 2], low: f32, high: f32) -> bool {
        self.cells.iter().all(|(offset, _)| {
            let (tile, place) = near.cell([cell[0] + offset[0], cell[1] + offset[1]]);
            let away = offset.map(|n| -n as f32);
            !tile.obstacles(place).iter().any(|solid| {
                solid.high > low
                    && solid.low < high
                    && solid.distance(away[0], away[1]) < self.radius
            })
        })
    }
}

/// One floor of a tile, for one kind of agent.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    /// The floor of the cell each way that is walked to, among that cell's; [`NONE`] if
    /// there is none.
    pub(crate) to: [u8; 8],
    /// Whether the agent has room here.
    pub(crate) open: bool,
    /// Whether the ground falls away beside it.
    pub(crate) edge: bool,
}

/// A tile as one kind of agent finds it.
#[derive(Debug)]
pub(crate) struct Graph {
    pub(crate) at: [i32; 2],
    pub(crate) tile: Rc<Tile>,
    pub(crate) nodes: Vec<Node>,
    /// Where one can jump to from a floor, once it was asked.
    pub(crate) jumps: RefCell<HashMap<u32, Rc<[Jump]>>>,
}

/// Whether one walks between two floors that are so far apart along the ground.
pub(crate) fn meet(one: &Floor, two: &Floor, apart: f32) -> bool {
    let rise = (one.y - two.y).abs();
    rise <= STEP || rise <= one.slope.max(two.slope) * apart * 1.1
}

impl Graph {
    pub(crate) fn new(at: [i32; 2], near: &Near, room: &Room) -> (Graph, u32) {
        let mut ground = Vec::new();
        let mut looked = 0;
        // The floors of the tile and of the cells round it, and whether there is room.
        const WIDE: usize = TILE as usize + 2;
        let mut open: Vec<Vec<bool>> = Vec::with_capacity(WIDE * WIDE);
        let corner = at.map(|n| n * TILE);
        for z in -1..=TILE {
            for x in -1..=TILE {
                let cell = [corner[0] + x, corner[1] + z];
                let (tile, place) = near.cell(cell);
                let floors = &tile.floors[tile.floors_of(place)];
                looked += floors.len();
                let clear = |floor: &Floor| room.is_clear(near, cell, floor.y, &mut ground);
                open.push(floors.iter().map(clear).collect());
            }
        }
        let mut nodes = Vec::with_capacity(near.middle().floors.len());
        for place in 0..CELLS {
            let (x, z) = (place as i32 % TILE, place as i32 / TILE);
            let index = |way: [i32; 2]| {
                let (x, z) = (x + 1 + way[0], z + 1 + way[1]);
                z as usize * WIDE + x as usize
            };
            for (n, one) in near.middle().floors_of(place).enumerate() {
                let floor = &near.middle().floors[one];
                let mut node = Node {
                    to: [NONE; 8],
                    open: open[index([0, 0])].get(n) == Some(&true),
                    edge: false,
                };
                if node.open {
                    // The sides with ground to walk on, room or not.
                    let mut ground = [false; 4];
                    for (way, step) in WAYS.iter().enumerate() {
                        let is_cut = |side: &usize| {
                            node.to[*side] == NONE && !(room.radius > CORNER && ground[*side])
                        };
                        if way >= 4 && BESIDE[way - 4].iter().any(is_cut) {
                            continue;
                        }
                        let cell = [corner[0] + x + step[0], corner[1] + z + step[1]];
                        let (tile, place) = near.cell(cell);
                        let floors = &tile.floors[tile.floors_of(place)];
                        let next = floors
                            .iter()
                            .enumerate()
                            .take(usize::from(NONE))
                            .filter(|(_, next)| meet(floor, next, stride(way)))
                            .min_by(|(_, a), (_, b)| {
                                (a.y - floor.y).abs().total_cmp(&(b.y - floor.y).abs())
                            });
                        match next {
                            Some((next, _)) => {
                                if way < 4 {
                                    ground[way] = true;
                                }
                                if open[index(*step)][next] {
                                    node.to[way] = next as u8;
                                }
                            }
                            None if way < 4 => {
                                let solids = tile.obstacles(place);
                                let low = floor.y + STEP;
                                node.edge |= !solids
                                    .iter()
                                    .any(|solid| solid.high > low && solid.low < low);
                            }
                            None => {}
                        }
                    }
                }
                nodes.push(node);
            }
        }
        let graph = Graph {
            at,
            tile: Rc::clone(near.middle()),
            nodes,
            jumps: RefCell::default(),
        };
        (graph, looked as u32)
    }

    /// The cell a node is over.
    pub(crate) fn cell_of(&self, node: u32) -> [i32; 2] {
        let place = self.place_of(node) as i32;
        [
            self.at[0] * TILE + place % TILE,
            self.at[1] * TILE + place / TILE,
        ]
    }

    /// The place in the tile of the cell a node is over.
    pub(crate) fn place_of(&self, node: u32) -> usize {
        self.tile.place_of(node)
    }

    pub(crate) fn floor(&self, node: u32) -> &Floor {
        &self.tile.floors[node as usize]
    }

    /// The open floors over a cell, the lowest first.
    pub(crate) fn open(&self, place: usize) -> impl DoubleEndedIterator<Item = u32> + '_ {
        let all = self.tile.floors_of(place);
        all.filter(|node| self.nodes[*node].open).map(|n| n as u32)
    }
}
