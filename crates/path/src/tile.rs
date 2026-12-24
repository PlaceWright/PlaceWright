//! One tile of the world: over each cell, the floors and what stands in the way.

use std::rc::Rc;

use crate::area::Areas;
use crate::{STEEPEST, STEP};

/// How many cells, each a stud wide, a tile has along a side.
pub const TILE: i32 = 16;

/// Cells in a tile.
pub(crate) const CELLS: usize = (TILE * TILE) as usize;

/// The most floors a tile keeps.
pub(crate) const MOST_FLOORS: usize = 4096;

/// How deep water is before an agent swims in it and does not walk on its bed, in studs.
/// No more than a step, so that one gets from the bed to the surface.
const WADED: f32 = STEP;

/// How much of what only touches the side of a cell counts as outside it.
const TOUCH: f32 = 1e-3;

/// Eight ways round a cell, for how far something in it reaches each way.
const AROUND: [[f32; 2]; 8] = {
    const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
    [
        [1.0, 0.0],
        [D, D],
        [0.0, 1.0],
        [-D, D],
        [-1.0, 0.0],
        [-D, -D],
        [0.0, -1.0],
        [D, -D],
    ]
};

/// What a reach is kept in: 127 of these are three quarters of a stud, more than from the
/// middle of a cell to its corner.
const REACH_UNIT: f32 = 0.75 / 127.0;

/// Something solid over one cell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Obstacle {
    pub(crate) low: f32,
    pub(crate) high: f32,
    /// How far it reaches from the middle of the cell each of the eight ways.
    reach: [i8; 8],
}

impl Obstacle {
    /// How far it is, along the ground, from a point given from the middle of its cell:
    /// zero or less from a point it is over. Never more than it is.
    pub(crate) fn distance(&self, x: f32, z: f32) -> f32 {
        let mut most = f32::MIN;
        for (way, reach) in AROUND.iter().zip(self.reach) {
            most = most.max(x * way[0] + z * way[1] - f32::from(reach) * REACH_UNIT);
        }
        most
    }
}

/// Somewhere to stand, at the middle of a cell.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Floor {
    pub(crate) y: f32,
    /// How much it rises in a stud, the steepest way.
    pub(crate) slope: f32,
    pub(crate) area: u16,
    /// Whether it is the surface of water.
    pub(crate) swum: bool,
}

/// What a tile holds, cell by cell.
#[derive(Debug, Default)]
pub(crate) struct Tile {
    floor_ends: Vec<u32>,
    pub(crate) floors: Vec<Floor>,
    obstacle_ends: Vec<u32>,
    obstacles: Vec<Obstacle>,
}

fn part<T>(all: &[T], ends: &[u32], cell: usize) -> std::ops::Range<usize> {
    let start = if cell == 0 { 0 } else { ends[cell - 1] };
    start as usize..(ends[cell] as usize).min(all.len())
}

impl Tile {
    /// The places in `floors` of those over a cell, the lowest first.
    pub(crate) fn floors_of(&self, cell: usize) -> std::ops::Range<usize> {
        part(&self.floors, &self.floor_ends, cell)
    }

    /// The cell a floor is over.
    pub(crate) fn place_of(&self, floor: u32) -> usize {
        self.floor_ends.partition_point(|end| *end <= floor)
    }

    pub(crate) fn obstacles(&self, cell: usize) -> &[Obstacle] {
        &self.obstacles[part(&self.obstacles, &self.obstacle_ends, cell)]
    }
}

/// Where something is and how it is turned: each column of `axes` is where one of its own
/// axes points in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Its middle.
    pub position: [f32; 3],
    /// Its three axes.
    pub axes: [[f32; 3]; 3],
}

impl Frame {
    /// One that is not turned.
    pub fn at(position: [f32; 3]) -> Frame {
        Frame {
            position,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        }
    }

    fn point(&self, local: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|n| {
            let along = (0..3).map(|axis| self.axes[axis][n] * local[axis]);
            self.position[n] + along.sum::<f32>()
        })
    }

    /// Half the size of the upright box round a box in this frame.
    pub(crate) fn half(&self, size: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|n| {
            let along = (0..3).map(|axis| self.axes[axis][n].abs() * size[axis]);
            along.sum::<f32>() / 2.0
        })
    }

    /// Whether every side of a box in it faces along an axis of the world.
    fn is_square(&self) -> bool {
        let mut all = self.axes.iter().flatten();
        all.all(|n| n.abs() < 1e-4 || n.abs() > 1.0 - 1e-4)
    }

    /// The heights at which an upright line through a point is in a box of the frame.
    fn crossed(&self, size: [f32; 3], x: f32, z: f32) -> Option<[f32; 2]> {
        let from = [x - self.position[0], 0.0, z - self.position[2]];
        let (mut low, mut high) = (f32::MIN, f32::MAX);
        for (axis, size) in self.axes.iter().zip(size) {
            let start = axis[0] * from[0] + axis[2] * from[2];
            let (rise, half) = (axis[1], size / 2.0);
            if rise.abs() < 1e-5 {
                if start.abs() > half {
                    return None;
                }
                continue;
            }
            let ends = [(-half - start) / rise, (half - start) / rise];
            low = low.max(ends[0].min(ends[1]));
            high = high.min(ends[0].max(ends[1]));
        }
        (low < high).then(|| [low + self.position[1], high + self.position[1]])
    }
}

/// A box that says something of the floors and solids in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// Where the box is.
    pub frame: Frame,
    /// Its size.
    pub size: [f32; 3],
    /// What the floors in it are called.
    pub label: Option<Rc<str>>,
    /// Whether an agent passes through what is solid in it.
    pub passes: bool,
}

/// One solid, as it is over a cell.
#[derive(Clone, Copy)]
struct Over {
    low: f32,
    high: f32,
    reach: [f32; 8],
    /// The height and the upward part of the normal of its top at the middle.
    top: Option<[f32; 2]>,
}

const NOTHING: Over = Over {
    low: f32::MAX,
    high: f32::MIN,
    reach: [f32::MIN; 8],
    top: None,
};

type Point = [f32; 3];

/// A triangle cut by up to four lines has at most seven corners.
type Cut = ([Point; 8], usize);

/// Takes the solids of one tile and makes the tile.
pub struct Builder<'a> {
    /// What floors there are, for the numbers of the ones handed over.
    pub areas: &'a mut Areas,
    low: [f32; 2],
    over: Vec<Over>,
    touched: Vec<u16>,
    obstacles: Vec<(u16, Obstacle)>,
    floors: Vec<(u16, Floor)>,
    /// What is too steep to be walked on. By the water it is a bank all the same, which
    /// a swimmer gets out over.
    banks: Vec<(u16, Floor)>,
    water: Vec<(u16, f32)>,
    regions: Vec<Region>,
    work: u32,
}

impl<'a> Builder<'a> {
    pub(crate) fn new(areas: &'a mut Areas, tile: [i32; 2]) -> Builder<'a> {
        Builder {
            areas,
            low: tile.map(|n| (n * TILE) as f32),
            over: vec![NOTHING; CELLS],
            touched: Vec::new(),
            obstacles: Vec::new(),
            floors: Vec::new(),
            banks: Vec::new(),
            water: Vec::new(),
            regions: Vec::new(),
            work: 0,
        }
    }

    /// The least X and Z of the tile, and the most: only what is between counts.
    pub fn bounds(&self) -> ([f32; 2], [f32; 2]) {
        (self.low, self.low.map(|n| n + TILE as f32))
    }

    /// A box whose floor, its upper side, is of an area.
    pub fn block(&mut self, frame: &Frame, size: [f32; 3], area: u16) {
        if frame.is_square() {
            return self.square_block(frame.position, frame.half(size), area);
        }
        let corner = |n: usize| {
            let side = |axis: usize| size[axis] * if n >> axis & 1 == 1 { 0.5 } else { -0.5 };
            frame.point([side(0), side(1), side(2)])
        };
        const SIDES: [[usize; 4]; 6] = [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ];
        let triangles = SIDES.map(|[a, b, c, d]| {
            let [a, b, c, d] = [a, b, c, d].map(corner);
            [[a, b, c], [a, c, d]]
        });
        self.hull(triangles.iter().flatten().copied(), area);
    }

    fn square_block(&mut self, middle: Point, half: Point, area: u16) {
        let (low, high) = (middle[1] - half[1], middle[1] + half[1]);
        let ends = [0, 2].map(|n| [middle[n] - half[n], middle[n] + half[n]]);
        let (Some(xs), Some(zs)) = (self.cells(0, ends[0]), self.cells(1, ends[1])) else {
            return;
        };
        for z in zs {
            for x in xs.clone() {
                let middle = [x, z].map(|n| n as f32 + 0.5);
                let side = |n: usize| {
                    let from = self.low[n] + middle[n];
                    [(ends[n][0] - from).max(-0.5), (ends[n][1] - from).min(0.5)]
                };
                let (along_x, along_z) = (side(0), side(1));
                let covers = |[from, to]: [f32; 2]| from <= 0.0 && to >= 0.0;
                let mut over = NOTHING;
                (over.low, over.high) = (low, high);
                for (reach, way) in over.reach.iter_mut().zip(AROUND) {
                    let most = |ends: [f32; 2], way: f32| (ends[0] * way).max(ends[1] * way);
                    *reach = most(along_x, way[0]) + most(along_z, way[1]);
                }
                if covers(along_x) && covers(along_z) {
                    over.top = Some([high, 1.0]);
                }
                self.keep(z * TILE as usize + x, over, area);
            }
        }
    }

    /// A solid with no hollows, by the triangles of its surface.
    pub fn hull(&mut self, triangles: impl Iterator<Item = [Point; 3]>, area: u16) {
        for triangle in triangles {
            self.spread(&triangle, true);
        }
        self.flush(area);
    }

    /// One triangle of a surface that has an outside, such as the ground's, whose corners
    /// go anticlockwise seen from there.
    pub fn ground(&mut self, triangle: &[Point; 3], area: u16) {
        self.spread(triangle, normal(triangle)[1] > 0.0);
        self.flush(area);
    }

    /// One triangle of the surface of water.
    pub fn water(&mut self, triangle: &[Point; 3]) {
        if normal(triangle)[1] <= 0.0 {
            return;
        }
        self.spread(triangle, true);
        for cell in self.touched.drain(..) {
            let over = std::mem::replace(&mut self.over[usize::from(cell)], NOTHING);
            if let Some([y, _]) = over.top {
                self.water.push((cell, y));
            }
        }
    }

    /// Says something of the floors and solids in a box.
    pub fn region(&mut self, region: Region) {
        self.regions.push(region);
    }

    /// The cells of the tile between two places along an axis.
    fn cells(&self, axis: usize, [from, to]: [f32; 2]) -> Option<std::ops::Range<usize>> {
        let (from, to) = (from - self.low[axis], to - self.low[axis]);
        if !(from < TILE as f32 && to > 0.0) {
            return None;
        }
        let first = (from + TOUCH).floor().max(0.0) as usize;
        let last = ((to - TOUCH).floor().max(0.0) as usize).max(first);
        (first < TILE as usize).then(|| first..(last + 1).min(TILE as usize))
    }

    /// Spreads a triangle over the cells it crosses. It may be the top of what it is of
    /// if `up`.
    fn spread(&mut self, triangle: &[Point; 3], up: bool) {
        if !triangle.iter().flatten().all(|n| n.is_finite()) {
            return;
        }
        let ends = |axis: usize| {
            let all = triangle.map(|corner| corner[axis]);
            [
                all[0].min(all[1]).min(all[2]),
                all[0].max(all[1]).max(all[2]),
            ]
        };
        let (Some(xs), Some(zs)) = (self.cells(0, ends(0)), self.cells(1, ends(2))) else {
            return;
        };
        let steep = normal(triangle)[1].abs();
        for z in zs {
            let from = self.low[1] + z as f32;
            let row = between(&start(triangle), 2, from, from + 1.0);
            if row.1 < 3 {
                continue;
            }
            self.work += 1;
            for x in xs.clone() {
                let left = self.low[0] + x as f32;
                let (corners, count) = between(&row, 0, left, left + 1.0);
                if count < 3 {
                    continue;
                }
                let cell = z * TILE as usize + x;
                let over = &mut self.over[cell];
                if over.low == f32::MAX {
                    self.touched.push(cell as u16);
                }
                let middle = [left + 0.5, from + 0.5];
                for corner in &corners[..count] {
                    over.low = over.low.min(corner[1]);
                    over.high = over.high.max(corner[1]);
                    let (x, z) = (corner[0] - middle[0], corner[2] - middle[1]);
                    for (reach, way) in over.reach.iter_mut().zip(AROUND) {
                        *reach = reach.max(x * way[0] + z * way[1]);
                    }
                }
                if up && steep > 1e-4 {
                    if let Some(y) = height(triangle, middle) {
                        if over.top.is_none_or(|top| top[0] < y) {
                            over.top = Some([y, steep]);
                        }
                    }
                }
            }
        }
    }

    fn flush(&mut self, area: u16) {
        for cell in std::mem::take(&mut self.touched) {
            let over = std::mem::replace(&mut self.over[usize::from(cell)], NOTHING);
            self.keep(usize::from(cell), over, area);
        }
    }

    fn keep(&mut self, cell: usize, over: Over, area: u16) {
        self.work += 1;
        let reach = over
            .reach
            .map(|n| (n / REACH_UNIT).ceil().clamp(-127.0, 127.0) as i8);
        let obstacle = Obstacle {
            low: over.low,
            high: over.high,
            reach,
        };
        self.obstacles.push((cell as u16, obstacle));
        if let Some([y, up]) = over.top.filter(|top| top[1] > 0.1) {
            let floor = Floor {
                y,
                slope: (1.0 - up * up).max(0.0).sqrt() / up,
                area,
                swum: false,
            };
            let to = if up >= STEEPEST {
                &mut self.floors
            } else {
                &mut self.banks
            };
            to.push((cell as u16, floor));
        }
    }

    /// The tile, and what it cost to make.
    pub(crate) fn finish(mut self) -> (Tile, u32) {
        self.pass_through();
        let mut tile = Tile::default();
        self.obstacles.sort_by_key(|(cell, _)| *cell);
        let mut floors: Vec<Vec<Floor>> = vec![Vec::new(); CELLS];
        for (cell, floor) in &self.floors {
            floors[usize::from(*cell)].push(*floor);
        }
        let mut water: Vec<Vec<f32>> = vec![Vec::new(); CELLS];
        for (cell, y) in &self.water {
            water[usize::from(*cell)].push(*y);
        }
        for (cell, floor) in &self.banks {
            let mut water = water[usize::from(*cell)].iter();
            if water.any(|surface| (surface - floor.y).abs() <= STEP) {
                floors[usize::from(*cell)].push(*floor);
            }
        }
        let mut next = 0;
        for cell in 0..CELLS {
            let first = next;
            while next < self.obstacles.len() && usize::from(self.obstacles[next].0) == cell {
                tile.obstacles.push(self.obstacles[next].1);
                next += 1;
            }
            tile.obstacle_ends.push(tile.obstacles.len() as u32);
            let mine = &mut floors[cell];
            mine.sort_by(|one, two| one.y.total_cmp(&two.y));
            self.flood(mine, &water[cell]);
            let solids = &tile.obstacles[first..next];
            keep_open(mine, solids);
            self.label(cell, mine);
            let room = MOST_FLOORS - tile.floors.len();
            tile.floors.extend(mine.iter().take(room));
            tile.floor_ends.push(tile.floors.len() as u32);
        }
        (tile, self.work)
    }

    /// Takes out of each solid what is inside a region that is passed through.
    fn pass_through(&mut self) {
        for region in self.regions.iter().filter(|region| region.passes) {
            // A cell the region only covers a part of is passed too.
            let size = [region.size[0] + 1.0, region.size[1], region.size[2] + 1.0];
            let mut left = Vec::with_capacity(self.obstacles.len());
            for (cell, obstacle) in self.obstacles.drain(..) {
                let [x, z] = middle(self.low, usize::from(cell));
                let Some([low, high]) = region.frame.crossed(size, x, z) else {
                    left.push((cell, obstacle));
                    continue;
                };
                if obstacle.low < low {
                    let high = obstacle.high.min(low);
                    left.push((cell, Obstacle { high, ..obstacle }));
                }
                if obstacle.high > high {
                    let low = obstacle.low.max(high);
                    left.push((cell, Obstacle { low, ..obstacle }));
                }
            }
            self.obstacles = left;
        }
    }

    /// Puts water over the floors of a cell: a bed near its surface is waded over, and
    /// over one deeper the surface is swum on.
    fn flood(&mut self, floors: &mut Vec<Floor>, water: &[f32]) {
        for surface in water {
            let bed = floors.iter().rposition(|floor| floor.y < *surface);
            let area = match bed {
                Some(bed) => {
                    let area = self.areas.made_of(floors[bed].area, "Water");
                    floors[bed].area = area;
                    if surface - floors[bed].y <= WADED {
                        continue;
                    }
                    floors.remove(bed);
                    area
                }
                None => self.areas.number("Water", &[]),
            };
            let at = floors.partition_point(|floor| floor.y < *surface);
            let swum = Floor {
                y: *surface,
                slope: 0.0,
                area,
                swum: true,
            };
            floors.insert(at, swum);
        }
    }

    fn label(&mut self, cell: usize, floors: &mut [Floor]) {
        let [x, z] = middle(self.low, cell);
        for region in &self.regions {
            let Some(label) = &region.label else {
                continue;
            };
            let Some([low, high]) = region.frame.crossed(region.size, x, z) else {
                continue;
            };
            // One that floats a little over the floor covers who stands there.
            for floor in floors.iter_mut() {
                if floor.y < high && floor.y + STEP > low {
                    floor.area = self.areas.with(floor.area, label);
                }
            }
        }
    }
}

/// Leaves out the floors nobody can stand on: those inside a solid, and those with
/// another so little above them that one stands on that.
fn keep_open(floors: &mut Vec<Floor>, solids: &[Obstacle]) {
    let heights: Vec<f32> = floors.iter().map(|floor| floor.y).collect();
    let mut at = 0;
    floors.retain(|floor| {
        at += 1;
        let above = heights.get(at).is_some_and(|next| next - floor.y <= STEP);
        let inside = solids.iter().any(|solid| {
            solid.low <= floor.y + 0.01
                && solid.high > floor.y + STEP
                && solid.distance(0.0, 0.0) < 0.0
        });
        !above && !inside
    });
}

fn middle(low: [f32; 2], cell: usize) -> [f32; 2] {
    let (x, z) = (cell % TILE as usize, cell / TILE as usize);
    [low[0] + x as f32 + 0.5, low[1] + z as f32 + 0.5]
}

fn normal([a, b, c]: &[Point; 3]) -> Point {
    let (e, f) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    let n = [
        e[1] * f[2] - e[2] * f[1],
        e[2] * f[0] - e[0] * f[2],
        e[0] * f[1] - e[1] * f[0],
    ];
    let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if long > 0.0 {
        n.map(|n| n / long)
    } else {
        [0.0; 3]
    }
}

/// The height of a triangle over a point it covers.
fn height([a, b, c]: &[Point; 3], [x, z]: [f32; 2]) -> Option<f32> {
    let side = |p: &Point, q: &Point| (q[0] - p[0]) * (z - p[2]) - (q[2] - p[2]) * (x - p[0]);
    let (u, v, w) = (side(b, c), side(c, a), side(a, b));
    let all = u + v + w;
    if all == 0.0 {
        return None;
    }
    let shares = [u / all, v / all, w / all];
    let inside = shares.iter().all(|share| *share >= -1e-5);
    inside.then(|| a[1] * shares[0] + b[1] * shares[1] + c[1] * shares[2])
}

fn start(triangle: &[Point; 3]) -> Cut {
    let mut corners = [[0.0; 3]; 8];
    corners[..3].copy_from_slice(triangle);
    (corners, 3)
}

/// The part of a polygon between two places along an axis.
fn between(of: &Cut, axis: usize, from: f32, to: f32) -> Cut {
    cut(&cut(of, axis, from, 1.0), axis, to, -1.0)
}

/// The part of a polygon on one side of a place along an axis.
fn cut((corners, count): &Cut, axis: usize, at: f32, way: f32) -> Cut {
    let mut out = [[0.0; 3]; 8];
    let mut made = 0;
    for n in 0..*count {
        let (one, two) = (corners[n], corners[(n + 1) % count]);
        let (here, there) = ((one[axis] - at) * way, (two[axis] - at) * way);
        if here >= 0.0 && made < 8 {
            out[made] = one;
            made += 1;
        }
        if (here > 0.0 && there < 0.0) || (here < 0.0 && there > 0.0) {
            let share = here / (here - there);
            if made < 8 {
                out[made] = [0, 1, 2].map(|k| one[k] + (two[k] - one[k]) * share);
                out[made][axis] = at;
                made += 1;
            }
        }
    }
    (out, made)
}
