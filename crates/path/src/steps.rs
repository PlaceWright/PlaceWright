//! Where a search goes on from a floor: on foot, by a jump, up a truss or over a link.

use std::rc::Rc;

use crate::graph::{split, stride, Graph, Near, NONE, WAYS};
use crate::jump::{self, Jump};
use crate::search::{At, How, Search, With, ABOVE, BELOW};
use crate::tile::TILE;
use crate::world::Size;
use crate::{CLIMB, JUMP, STEP};

/// What working out where one can jump to from a floor costs, in nodes looked at.
const JUMP_WORK: i64 = 6;

/// How much further one walks to be spared a jump, in studs.
const JUMP_EXTRA: f32 = 10.0;

impl Search {
    /// The node one way from another, which is walked to.
    pub(crate) fn walked(&mut self, with: &mut With<'_>, at: At, way: usize) -> Option<At> {
        let graph = &self.places[at.place()].graph;
        let to = graph.nodes[at.node() as usize].to[way];
        if to == NONE {
            return None;
        }
        let step = WAYS[way];
        let place = graph.place_of(at.node()) as i32;
        let (x, z) = (place % TILE + step[0], place / TILE + step[1]);
        let inside = |n: i32| (0..TILE).contains(&n);
        let number = if inside(x) && inside(z) {
            at.place() as u32
        } else {
            let past = |n: i32| i32::from(n >= TILE) - i32::from(n < 0);
            let past = [past(x), past(z)];
            let side = WAYS.iter().position(|way| *way == past)?;
            let known = self.places[at.place()].beside[side];
            if known != u32::MAX {
                known
            } else {
                let here = self.places[at.place()].graph.at;
                let number = self.place(with, [here[0] + past[0], here[1] + past[1]])?;
                self.places[at.place()].beside[side] = number;
                number
            }
        };
        let graph = &self.places[number as usize].graph;
        let place = z.rem_euclid(TILE) * TILE + x.rem_euclid(TILE);
        // A tile read anew since may have other floors there.
        let node = graph.tile.floors_of(place as usize).nth(usize::from(to))? as u32;
        graph.nodes[node as usize]
            .open
            .then(|| At::new(number, node))
    }

    pub(crate) fn expand(&mut self, with: &mut With<'_>, at: At, cost: f32) {
        let here = self.cost_of(with.world, at);
        // One that starts where it may not be gets out as from anywhere.
        let here = if here.is_finite() { here } else { 1.0 };
        for way in 0..WAYS.len() {
            let Some(to) = self.walked(with, at, way) else {
                continue;
            };
            let there = self.cost_of(with.world, to);
            if there.is_finite() {
                let more = stride(way) * (here + there) / 2.0;
                self.reach(to, cost + more, at, How::Walked);
            }
        }
        let jump = self.request.costs.of(JUMP);
        let graph = Rc::clone(&self.places[at.place()].graph);
        let walled = graph.nodes[at.node() as usize].to.contains(&NONE);
        if self.request.agent.jumps && walled && jump.is_finite() {
            let Some(size) = self.size else {
                return;
            };
            let node = at.node();
            let jumps = self.jumps(with, size, &graph, node);
            for Jump { cell, y, far } in jumps.iter() {
                let (tile, _) = split(*cell);
                let Some(number) = self.place(with, tile) else {
                    continue;
                };
                let Some(to) = self.at_height(number, *cell, *y) else {
                    continue;
                };
                let there = self.cost_of(with.world, to);
                if there.is_finite() {
                    let more = far * there.max(1.0) + JUMP_EXTRA;
                    self.reach(to, cost + more * jump, at, How::Jumped);
                }
            }
        }
        if let Some(links) = self.links_from.get(&at).cloned() {
            for (link, back) in links {
                self.follow(with, at, cost, link, back);
            }
        }
        if let Some(climbs) = self.climbs_from.get(&at).cloned() {
            for climb in climbs {
                self.climb(with, at, cost, climb);
            }
        }
    }

    /// A tile and those round it as far as jumps go. A search keeps them as it first saw
    /// them: one that waits for a tile that changes at every step would not get on.
    pub(crate) fn near(&mut self, with: &mut With<'_>, size: Size, at: [i32; 2]) -> Rc<Near> {
        if let Some(near) = self.nears.get(&at) {
            return Rc::clone(near);
        }
        let reach = jump::tiles_near(&with.world.room(size));
        let near = Rc::new(with.world.near(with.source, at, reach, with.work));
        self.nears.insert(at, Rc::clone(&near));
        near
    }

    /// The jumps from a node, worked out the first time they are asked for.
    fn jumps(&mut self, with: &mut With<'_>, size: Size, graph: &Graph, node: u32) -> Rc<[Jump]> {
        if let Some(jumps) = graph.jumps.borrow().get(&node) {
            return Rc::clone(jumps);
        }
        let near = self.near(with, size, graph.at);
        let room = with.world.room(size);
        *with.work -= JUMP_WORK;
        let open = |tile: [i32; 2], place: usize| {
            let Some(number) = self.place(with, tile) else {
                return Vec::new();
            };
            let there = &self.places[number as usize].graph;
            let heights = there.open(place).rev().map(|n| there.floor(n).y);
            heights.collect::<Vec<f32>>()
        };
        let jumps: Rc<[Jump]> = jump::from(graph, node, &near, &room, open).into();
        graph.jumps.borrow_mut().insert(node, Rc::clone(&jumps));
        jumps
    }

    fn at_height(&self, number: u32, cell: [i32; 2], y: f32) -> Option<At> {
        let graph = &self.places[number as usize].graph;
        let mut all = graph.open(split(cell).1);
        all.find(|node| (graph.floor(*node).y - y).abs() < 0.01)
            .map(|node| At::new(number, node))
    }

    fn follow(&mut self, with: &mut With<'_>, at: At, cost: f32, link: u32, back: bool) {
        let of = self.request.links[link as usize].clone();
        let (from, to) = if back {
            (of.to, of.from)
        } else {
            (of.from, of.to)
        };
        if !to.iter().all(|n| n.is_finite()) {
            return;
        }
        let near = self.request.agent.room() + 2.0;
        let Some(end) = self.nearest(with, to, near, [BELOW, ABOVE]) else {
            return;
        };
        let long = (0..3).map(|n| (to[n] - from[n]).powi(2)).sum::<f32>();
        let cells = [self.cell(at), self.cell(end)];
        let apart = (0..2).map(|n| (cells[0][n] - cells[1][n]) as f32);
        // Never less than what was thought to be left at the least.
        let apart = apart.map(|n| n * n).sum::<f32>().max(long).sqrt();
        let more = apart * self.request.costs.of(&of.label);
        self.reach(end, cost + more, at, How::Linked(link));
    }

    fn climb(&mut self, with: &mut With<'_>, at: At, cost: f32, climb: u32) {
        let price = self.request.costs.of(CLIMB);
        let y = self.height(at);
        for stop in self.stops_of(with, climb) {
            let rise = (self.height(stop) - y).abs();
            if stop == at || rise <= STEP {
                continue;
            }
            let cells = [self.cell(at), self.cell(stop)];
            let apart = (0..2).map(|n| (cells[0][n] - cells[1][n]).pow(2) as f32);
            let along = apart.sum::<f32>().sqrt();
            self.reach(stop, cost + (rise + along) * price, at, How::Climbed(climb));
        }
    }
}
