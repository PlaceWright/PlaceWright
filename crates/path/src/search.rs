//! The search: from floor to floor, the likeliest first, a little at a time.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::rc::Rc;

use crate::found::Found;
use crate::graph::{centre, split, Graph, Near};
use crate::pocket::{Pocket, PATIENCE};
use crate::request::Request;
use crate::world::{Size, Source, World};
use crate::{CLIMB, STEP};

/// The most nodes a search looks at before it gives up.
pub const MOST_NODES: u32 = 250_000;

/// How many nodes a search looks at for the cheapest way of all. From then on it makes for
/// the end more and more, until it has looked at `HASTY` and is as hasty as it gets.
const CAREFUL: u32 = 2000;
const HASTY: u32 = 12_000;

/// How many times what is left counts in the end.
const HASTE: f32 = 3.0;

/// The furthest apart the ends of a path may be, in studs, and the furthest up or down.
const FURTHEST: f32 = 3000.0;
const HIGHEST: f32 = 65_536.0;

/// How much walking along the brink of a drop costs over walking elsewhere.
const EDGE: f32 = 1.5;

/// How far below an end of the path its floor may be, and how far above, in studs.
pub(crate) const BELOW: f32 = 16.0;
pub(crate) const ABOVE: f32 = 2.0;

/// How much deeper than its floor a place may be under water and still be swum to.
const UNDER_WATER: f32 = 64.0;

/// A node of a search: the number of its tile among those the search has been to, and of
/// its floor there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct At(u32);

/// Tiles a search can go to: 12 bits of a node's number are for the floor.
const MOST_PLACES: usize = 1 << 20;

impl At {
    const NOWHERE: At = At(u32::MAX);

    pub(crate) fn new(place: u32, node: u32) -> At {
        At(place << 12 | node)
    }

    pub(crate) fn place(self) -> usize {
        (self.0 >> 12) as usize
    }

    pub(crate) fn node(self) -> u32 {
        self.0 & 0xfff
    }
}

/// How a node was come to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    Walked,
    Jumped,
    Climbed(u32),
    Linked(u32),
}

#[derive(Clone, Copy, Debug)]
struct State {
    cost: f32,
    from: At,
    how: How,
    done: bool,
}

const UNSEEN: State = State {
    cost: f32::INFINITY,
    from: At::NOWHERE,
    how: How::Walked,
    done: false,
};

/// A tile a search has been to.
pub(crate) struct Place {
    pub(crate) graph: Rc<Graph>,
    /// The tiles each way of it, once they were gone to.
    pub(crate) beside: [u32; 8],
    states: Vec<State>,
}

struct Next {
    /// What the whole way costs at the least through here, and what is behind.
    whole: f32,
    cost: f32,
    at: At,
}

impl PartialEq for Next {
    fn eq(&self, other: &Next) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Next {}

impl PartialOrd for Next {
    fn partial_cmp(&self, other: &Next) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Next {
    /// The least whole cost comes first, and of two alike the one that has come further.
    fn cmp(&self, other: &Next) -> Ordering {
        let whole = other.whole.total_cmp(&self.whole);
        whole
            .then(self.cost.total_cmp(&other.cost))
            .then(other.at.cmp(&self.at))
    }
}

/// One step of the way that was found.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stop {
    pub(crate) at: At,
    pub(crate) how: How,
    /// What the way costs up to here.
    pub(crate) cost: f32,
}

/// A search under way.
pub struct Search {
    pub(crate) request: Request,
    pub(crate) places: Vec<Place>,
    numbers: HashMap<[i32; 2], u32>,
    pub(crate) nears: HashMap<[i32; 2], Rc<Near>>,
    pub(crate) size: Option<Size>,
    /// What each kind of floor costs, once it was asked.
    area_costs: Vec<f32>,
    least: f32,
    goal: Option<(At, [i32; 2])>,
    start: At,
    open: BinaryHeap<Next>,
    looked: u32,
    /// Whether the end is closed off, while that is being found out.
    pocket: Option<Box<Pocket>>,
    /// The links from each node, by their number and whether they are gone back along.
    pub(crate) links_from: HashMap<At, Vec<(u32, bool)>>,
    /// The nodes from which each truss is climbed, once they were asked for.
    pub(crate) climbs_from: HashMap<At, Vec<u32>>,
    stops: HashMap<u32, Vec<At>>,
    /// The links and trusses by the tile they start in, until it is gone to.
    links_in: HashMap<[i32; 2], Vec<(u32, bool)>>,
    climbs_in: HashMap<[i32; 2], Vec<u32>>,
}

/// What a search needs of the world for a moment.
pub(crate) struct With<'a> {
    pub(crate) world: &'a mut World,
    pub(crate) source: &'a mut dyn Source,
    pub(crate) work: &'a mut i64,
}

fn cell_at(point: [f32; 3]) -> [i32; 2] {
    [point[0], point[2]].map(|n| n.floor() as i32)
}

impl Search {
    /// Begins a search.
    pub fn new(request: Request) -> Search {
        let mut links_in: HashMap<[i32; 2], Vec<(u32, bool)>> = HashMap::new();
        for (n, link) in request.links.iter().enumerate() {
            if request.costs.of(&link.label).is_infinite() {
                continue;
            }
            let ends = [(link.from, false), (link.to, true)];
            for (end, back) in ends.into_iter().take(1 + usize::from(link.both_ways)) {
                if end.iter().all(|n| n.is_finite()) {
                    let tile = split(cell_at(end)).0;
                    links_in.entry(tile).or_default().push((n as u32, back));
                }
            }
        }
        let mut climbs_in: HashMap<[i32; 2], Vec<u32>> = HashMap::new();
        if request.agent.climbs && request.costs.of(CLIMB).is_finite() {
            // A truss near the side of a tile is climbed from the tile beside it too.
            let by = request.agent.room() + 2.0;
            for (n, climb) in request.climbs.iter().enumerate() {
                let tile = |way: f32| {
                    let at = [0, 1].map(|n| climb.middle[n] + (climb.half[n] + by) * way);
                    split(at.map(|n| n.floor() as i32)).0
                };
                let (low, high) = (tile(-1.0), tile(1.0));
                for z in low[1]..=high[1] {
                    for x in low[0]..=high[0] {
                        climbs_in.entry([x, z]).or_default().push(n as u32);
                    }
                }
            }
        }
        Search {
            least: request.costs.least(),
            request,
            places: Vec::new(),
            numbers: HashMap::new(),
            nears: HashMap::new(),
            size: None,
            area_costs: Vec::new(),
            goal: None,
            start: At::NOWHERE,
            open: BinaryHeap::new(),
            looked: 0,
            pocket: None,
            links_from: HashMap::new(),
            climbs_from: HashMap::new(),
            stops: HashMap::new(),
            links_in,
            climbs_in,
        }
    }

    /// How many nodes it has looked at.
    pub fn looked(&self) -> u32 {
        self.looked
    }

    /// Goes on until it ends or `work`, counted in nodes looked at, is used up; it may
    /// go a tile or two past that. `None` while it has not ended.
    pub fn go_on(
        &mut self,
        world: &mut World,
        source: &mut dyn Source,
        work: &mut i64,
    ) -> Option<Found> {
        let with = &mut With {
            world,
            source,
            work,
        };
        if self.goal.is_none() && !self.begin(with) {
            return Some(Found::nothing());
        }
        let (goal, _) = self.goal?;
        while *with.work > 0 {
            if let Some(mut pocket) = self.pocket.take() {
                match pocket.go_on(self, with) {
                    Some(true) => return Some(Found::nothing()),
                    Some(false) => {}
                    None => self.pocket = Some(pocket),
                }
                continue;
            }
            let Some(next) = self.open.pop() else {
                return Some(Found::nothing());
            };
            let state = self.state(next.at);
            if state.done {
                continue;
            }
            state.done = true;
            if next.at == goal {
                return Some(self.found(with, goal));
            }
            self.looked += 1;
            *with.work -= 1;
            if self.looked > MOST_NODES {
                return Some(Found::nothing());
            }
            self.expand(with, next.at, next.cost);
            if let Some(size) = self.size.filter(|_| self.looked == PATIENCE) {
                let pocket = Pocket::new(size, self.start, goal, self.cell(goal));
                self.pocket = Some(Box::new(pocket));
            }
        }
        None
    }

    /// Finds the floors at the two ends. False if there is no way to look for.
    fn begin(&mut self, with: &mut With<'_>) -> bool {
        let (start, goal) = (self.request.start, self.request.goal);
        let all = start.iter().chain(&goal);
        let apart = (0..3).map(|n| (start[n] - goal[n]).powi(2)).sum::<f32>();
        if !all.clone().all(|n| n.is_finite())
            || apart.sqrt() > FURTHEST
            || [start[1], goal[1]].iter().any(|y| y.abs() > HIGHEST)
        {
            return false;
        }
        self.size = Some(with.world.size(&self.request.agent));
        // The end first: most ways that are not there fail at it.
        let Some(goal) = self.end(with, goal) else {
            return false;
        };
        let Some(start) = self.end(with, start) else {
            return false;
        };
        self.goal = Some((goal, self.cell(goal)));
        self.start = start;
        self.reach(start, 0.0, At::NOWHERE, How::Walked);
        true
    }

    /// The floor an end of the path is on; none for one inside something solid.
    fn end(&mut self, with: &mut With<'_>, point: [f32; 3]) -> Option<At> {
        let cell = cell_at(point);
        let (tile, place) = split(cell);
        let tile = with.world.tile(with.source, tile, with.work);
        let middle = centre(cell);
        let (x, z) = (point[0] - middle[0], point[2] - middle[1]);
        let inside = tile.obstacles(place).iter().any(|solid| {
            solid.low + 0.55 < point[1]
                && point[1] < solid.high - 0.55
                && solid.distance(x, z) < 0.0
        });
        if inside {
            return None;
        }
        let near = self.request.agent.room() + 2.0;
        self.nearest(with, point, near, [BELOW, ABOVE])
    }

    /// The node nearest to a point: up to `near` studs along the ground, and so far below
    /// and above it.
    pub(crate) fn nearest(
        &mut self,
        with: &mut With<'_>,
        point: [f32; 3],
        near: f32,
        [below, above]: [f32; 2],
    ) -> Option<At> {
        let cell = cell_at(point);
        let reach = near.ceil() as i32;
        let mut best: Option<(f32, At)> = None;
        for z in -reach..=reach {
            for x in -reach..=reach {
                let cell = [cell[0] + x, cell[1] + z];
                let middle = centre(cell);
                let away = (middle[0] - point[0]).hypot(middle[1] - point[2]);
                if away > near + 0.5 || best.is_some_and(|(best, _)| away >= best) {
                    continue;
                }
                let (tile, place) = split(cell);
                let Some(number) = self.place(with, tile) else {
                    continue;
                };
                let graph = &self.places[number as usize].graph;
                for node in graph.open(place) {
                    let floor = graph.floor(node);
                    let up = floor.y - point[1];
                    let most = if floor.swum { UNDER_WATER } else { above };
                    if up < -below || up > most {
                        continue;
                    }
                    let score = away + up.abs() * 0.25;
                    if best.is_none_or(|(best, _)| score < best) {
                        best = Some((score, At::new(number, node)));
                    }
                }
            }
        }
        best.map(|(_, at)| at)
    }

    /// The number of a tile, which the search goes to if it has not been there.
    pub(crate) fn place(&mut self, with: &mut With<'_>, tile: [i32; 2]) -> Option<u32> {
        if let Some(number) = self.numbers.get(&tile) {
            return Some(*number);
        }
        if self.places.len() >= MOST_PLACES {
            return None;
        }
        let graph = with.world.graph(with.source, self.size?, tile, with.work);
        let number = self.places.len() as u32;
        self.places.push(Place {
            states: vec![UNSEEN; graph.nodes.len()],
            graph,
            beside: [u32::MAX; 8],
        });
        self.numbers.insert(tile, number);
        for (link, back) in self.links_in.remove(&tile).unwrap_or_default() {
            let of = &self.request.links[link as usize];
            let from = if back { of.to } else { of.from };
            let near = self.request.agent.room() + 2.0;
            if let Some(from) = self.nearest(with, from, near, [BELOW, ABOVE]) {
                self.links_from.entry(from).or_default().push((link, back));
                self.again(from);
            }
        }
        for climb in self.climbs_in.remove(&tile).unwrap_or_default() {
            for stop in self.stops_of(with, climb) {
                let from = self.climbs_from.entry(stop).or_default();
                if !from.contains(&climb) {
                    from.push(climb);
                    self.again(stop);
                }
            }
        }
        Some(number)
    }

    /// Looks at a node again that was done before all that leads on from it was known.
    fn again(&mut self, at: At) {
        let state = self.state(at);
        if state.done {
            state.done = false;
            let cost = state.cost;
            self.open.push(Next {
                whole: cost,
                cost,
                at,
            });
        }
    }

    /// The floors from which a truss is climbed or left: on its sides and over its top.
    pub(crate) fn stops_of(&mut self, with: &mut With<'_>, climb: u32) -> Vec<At> {
        if let Some(stops) = self.stops.get(&climb) {
            return stops.clone();
        }
        // Finding them may lead here again, by the tile they are in.
        self.stops.insert(climb, Vec::new());
        let of = self.request.climbs[climb as usize];
        let by = self.request.agent.room() + 0.75;
        let mut stops: Vec<At> = Vec::new();
        let sides = [[0.0, 0.0], [1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
        for side in sides {
            let at = [0, 1].map(|n| of.middle[n] + side[n] * (of.half[n] + by));
            let (tile, place) = split(at.map(|n| n.floor() as i32));
            let Some(number) = self.place(with, tile) else {
                continue;
            };
            let graph = &self.places[number as usize].graph;
            for node in graph.open(place) {
                let y = graph.floor(node).y;
                let stop = At::new(number, node);
                if y >= of.low - 2.5 && y <= of.high + STEP && !stops.contains(&stop) {
                    stops.push(stop);
                }
            }
        }
        self.stops.insert(climb, stops.clone());
        stops
    }

    fn state(&mut self, at: At) -> &mut State {
        &mut self.places[at.place()].states[at.node() as usize]
    }

    pub(crate) fn cell(&self, at: At) -> [i32; 2] {
        self.places[at.place()].graph.cell_of(at.node())
    }

    pub(crate) fn height(&self, at: At) -> f32 {
        self.places[at.place()].graph.floor(at.node()).y
    }

    /// What a stud of walking costs on a node.
    pub(crate) fn cost_of(&mut self, world: &World, at: At) -> f32 {
        let graph = &self.places[at.place()].graph;
        let area = usize::from(graph.floor(at.node()).area);
        let edge = if graph.nodes[at.node() as usize].edge {
            EDGE
        } else {
            1.0
        };
        if self.area_costs.len() <= area {
            self.area_costs.resize(area + 1, f32::NAN);
        }
        if self.area_costs[area].is_nan() {
            self.area_costs[area] = self.request.costs.of_area(world.areas.get(area as u16));
        }
        self.area_costs[area] * edge
    }

    /// The least it can still cost from a cell.
    fn left(&self, cell: [i32; 2]) -> f32 {
        let Some((_, goal)) = self.goal else {
            return 0.0;
        };
        let [x, z] = [0, 1].map(|n| (cell[n] - goal[n]).abs() as f32);
        let (more, less) = (x.max(z), x.min(z));
        // A hair more than it is, so that of ways alike one is gone to its end.
        (more + less * (std::f32::consts::SQRT_2 - 1.0)) * self.least * 1.001
    }

    pub(crate) fn reach(&mut self, at: At, cost: f32, from: At, how: How) {
        let state = self.state(at);
        if state.done || state.cost <= cost {
            return;
        }
        *state = State {
            cost,
            from,
            how,
            done: false,
        };
        let hurry = self.looked.saturating_sub(CAREFUL) as f32 / (HASTY - CAREFUL) as f32;
        let haste = 1.0 + (HASTE - 1.0) * hurry.min(1.0);
        let whole = cost + self.left(self.cell(at)) * haste;
        self.open.push(Next { whole, cost, at });
    }

    /// The steps of the way to a node.
    pub(crate) fn way_to(&mut self, end: At) -> Vec<Stop> {
        let mut stops = Vec::new();
        let mut at = end;
        while at != At::NOWHERE {
            let State {
                cost, from, how, ..
            } = *self.state(at);
            stops.push(Stop { at, how, cost });
            at = from;
        }
        stops.reverse();
        stops
    }
}
