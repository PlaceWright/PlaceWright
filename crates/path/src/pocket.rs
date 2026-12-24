//! Whether the end of a path is somewhere nothing leads to: a roof, an island, a closed
//! room. Without it, that there is no way is known only once everywhere else was looked
//! at.

use std::collections::HashSet;
use std::rc::Rc;

use crate::graph::{meet, split, stride, WAYS};
use crate::jump::{self, DROP, FURTHEST, RISE};
use crate::search::{At, Search, With};
use crate::world::Size;
use crate::{CLIMB, JUMP};

/// How many nodes a search looks at before it asks.
pub(crate) const PATIENCE: u32 = 2000;

/// The most floors looked at round the end of the path. A place larger than that is
/// taken to have a way in.
const MOST: usize = 3000;

/// What looking round a floor for jumps to it costs, in nodes.
const ROUND: i64 = 3;

/// The floors from which the end of a path may be come to, from the end outwards.
pub(crate) struct Pocket {
    size: Size,
    start: At,
    all: Vec<At>,
    known: HashSet<At>,
    /// How many of them were looked round for floors to walk from, and to jump from.
    walked: usize,
    jumped: usize,
    low: [i32; 2],
    high: [i32; 2],
}

impl Pocket {
    pub(crate) fn new(size: Size, start: At, goal: At, cell: [i32; 2]) -> Pocket {
        Pocket {
            size,
            start,
            all: vec![goal],
            known: HashSet::from([goal]),
            walked: 0,
            jumped: 0,
            low: cell,
            high: cell,
        }
    }

    /// Goes on looking. Whether the end is closed off, once that is known; `None` while
    /// there is work left to do.
    pub(crate) fn go_on(&mut self, search: &mut Search, with: &mut With<'_>) -> Option<bool> {
        let jumps = search.request.agent.jumps && search.request.costs.of(JUMP).is_finite();
        loop {
            if *with.work <= 0 {
                return None;
            }
            // Walking first: it is cheap, and an end on open ground is known by it.
            if let Some(at) = self.all.get(self.walked).copied() {
                *with.work -= 1;
                self.walked += 1;
                if at == self.start || self.all.len() > MOST {
                    return Some(false);
                }
                self.spread(search, with, at);
                continue;
            }
            match self.all.get(self.jumped).copied().filter(|_| jumps) {
                Some(at) => {
                    self.jumped += 1;
                    self.look_round(search, with, at);
                }
                None => return Some(!self.is_led_to(search)),
            }
        }
    }

    /// Adds every floor that is within a step of one, more than can be walked from. Nobody
    /// comes to one that is not to be crossed.
    fn spread(&mut self, search: &mut Search, with: &mut With<'_>, at: At) {
        let cell = search.cell(at);
        self.low = [self.low[0].min(cell[0]), self.low[1].min(cell[1])];
        self.high = [self.high[0].max(cell[0]), self.high[1].max(cell[1])];
        if search.cost_of(with.world, at).is_infinite() {
            return;
        }
        let graph = Rc::clone(&search.places[at.place()].graph);
        let floor = graph.floor(at.node());
        for (way, step) in WAYS.iter().enumerate() {
            let (tile, place) = split([cell[0] + step[0], cell[1] + step[1]]);
            let Some(number) = search.place(with, tile) else {
                continue;
            };
            let next = &search.places[number as usize].graph;
            for node in next.open(place) {
                let to = At::new(number, node);
                if meet(floor, next.floor(node), stride(way)) && self.known.insert(to) {
                    self.all.push(to);
                }
            }
        }
    }

    /// Whether a link or a truss may lead here.
    fn is_led_to(&self, search: &Search) -> bool {
        let request = &search.request;
        let by = request.agent.room() + 4.0;
        let near = |middle: [f32; 2], half: [f32; 2]| {
            (0..2).all(|n| {
                let by = by + half[n];
                middle[n] >= self.low[n] as f32 - by && middle[n] <= self.high[n] as f32 + by
            })
        };
        let climbs = request.agent.climbs && request.costs.of(CLIMB).is_finite();
        request.links.iter().any(|link| {
            let ends = [link.to, link.from];
            let mut ends = ends.iter().take(1 + usize::from(link.both_ways));
            request.costs.of(&link.label).is_finite()
                && ends.any(|end| near([end[0], end[2]], [0.0; 2]))
        }) || climbs
            && request
                .climbs
                .iter()
                .any(|climb| near(climb.middle, climb.half))
    }

    /// Adds every floor from which one may jump to one.
    fn look_round(&mut self, search: &mut Search, with: &mut With<'_>, at: At) {
        if search.cost_of(with.world, at).is_infinite() {
            return;
        }
        let (cell, y) = (search.cell(at), search.height(at));
        let near = search.near(with, self.size, split(cell).0);
        let room = with.world.room(self.size);
        for (way, step) in WAYS.iter().enumerate() {
            for n in 1..=(FURTHEST / stride(way)) as i32 {
                let from = [cell[0] + step[0] * n, cell[1] + step[1] * n];
                let (tile, place) = split(from);
                let Some(number) = search.place(with, tile) else {
                    continue;
                };
                let graph = Rc::clone(&search.places[number as usize].graph);
                for node in graph.open(place) {
                    let below = y - graph.floor(node).y;
                    if !(-DROP..=RISE).contains(&below)
                        || self.known.contains(&At::new(number, node))
                    {
                        continue;
                    }
                    *with.work -= 1;
                    if jump::is_clear(&near, &room, (from, graph.floor(node).y), (cell, y)) {
                        self.known.insert(At::new(number, node));
                        self.all.push(At::new(number, node));
                    }
                }
            }
        }
        *with.work -= ROUND;
    }
}
