//! Whether a solid is closed, and taking apart one that is of several bodies.

use std::collections::HashMap;

use super::seams::{Seams, Weld};
use super::tree::{Next, Tree};
use super::{dot, sides, sub, Point, Solid, ON};

/// The most of all its sides, by length, that may meet nothing in a solid that is
/// still taken as closed.
const OPEN: f64 = 0.005;

/// Which of some things are of one group.
struct Groups(Vec<usize>);

impl Groups {
    fn of(&mut self, mut one: usize) -> usize {
        while self.0[one] != one {
            self.0[one] = self.0[self.0[one]];
            one = self.0[one];
        }
        one
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b);
    }
}

impl Solid {
    /// Each side of each face, cut where a corner lies along it, as the numbers of its
    /// ends, with the face it is of; and where each number is.
    fn edges(&self) -> (Vec<([usize; 2], usize)>, Vec<Point>) {
        let even = self.sized(Solid::even([self]));
        let seams = Seams::of(&even.faces);
        let mut weld = Weld::default();
        let mut edges = Vec::new();
        for (number, face) in even.faces.iter().enumerate() {
            let corners = seams.along(&face.corners);
            let ends: Vec<usize> = corners.iter().map(|at| weld.number(*at)).collect();
            let of_it = sides(&ends).filter(|(a, b)| a != b);
            edges.extend(of_it.map(|(a, b)| ([a, b], number)));
        }
        (edges, weld.places)
    }

    /// Whether its faces close a space, but for gaps too small to matter: only then has
    /// it an inside, and may be joined with another.
    pub fn is_closed(&self) -> bool {
        let (edges, places) = self.edges();
        let mut met: HashMap<[usize; 2], i32> = HashMap::new();
        let mut whole = 0.0;
        let long = |[a, b]: [usize; 2]| {
            let way = sub(places[a], places[b]);
            dot(way, way).sqrt()
        };
        for ([a, b], _) in edges {
            whole += long([a, b]);
            *met.entry([a.min(b), a.max(b)]).or_default() += if a < b { 1 } else { -1 };
        }
        let open = met.into_iter().filter(|(_, count)| *count != 0);
        let open: f64 = open.map(|(edge, _)| long(edge)).sum();
        !self.faces.is_empty() && open <= whole * OPEN && self.volume() > 0.0
    }

    /// The bodies it is of, those that touch along no side of a face apart. A hollow
    /// stays with the body it is in.
    pub fn split(self) -> Vec<Solid> {
        let mut groups = Groups((0..self.faces.len()).collect());
        let mut first: HashMap<[usize; 2], usize> = HashMap::new();
        for ([a, b], face) in self.edges().0 {
            let other = *first.entry([a.min(b), a.max(b)]).or_insert(face);
            groups.join(face, other);
        }
        let mut place: HashMap<usize, usize> = HashMap::new();
        let mut parts: Vec<Solid> = Vec::new();
        for (number, face) in self.faces.into_iter().enumerate() {
            let at = *place.entry(groups.of(number)).or_insert_with(|| {
                parts.push(Solid::default());
                parts.len() - 1
            });
            parts[at].faces.push(face);
        }
        let (mut bodies, hollows): (Vec<Solid>, Vec<Solid>) =
            parts.into_iter().partition(|part| part.volume() > 0.0);
        if hollows.is_empty() {
            return bodies;
        }
        let trees: Vec<Tree> = bodies.iter().map(|body| Tree::of(&body.faces)).collect();
        let sizes: Vec<f64> = bodies.iter().map(Solid::volume).collect();
        for hollow in hollows {
            let corner = hollow.faces[0].corners[0];
            let round = (0..bodies.len()).filter(|n| trees[*n].holds(corner));
            // Of a body in the hollow of another, the inner one.
            if let Some(inner) = round.min_by(|a, b| sizes[*a].total_cmp(&sizes[*b])) {
                bodies[inner].faces.extend(hollow.faces);
            }
        }
        bodies
    }

    /// The same without the bodies too small to be seen.
    pub fn split_whole(self) -> Vec<Solid> {
        let mut bodies = self.split();
        bodies.retain(|body| {
            let (low, high) = body.bounds();
            (0..3).all(|axis| high[axis] - low[axis] > ON * 10.0)
        });
        bodies
    }
}

impl Tree {
    /// Whether a point is inside.
    pub(super) fn holds(&self, at: Point) -> bool {
        let mut next = if self.nodes.is_empty() {
            Next::Leaf(false)
        } else {
            Next::Node(0)
        };
        loop {
            match next {
                Next::Leaf(inside) => return inside,
                Next::Node(node) => {
                    let node = &self.nodes[node];
                    next = if node.plane.over(at) > 0.0 {
                        node.front
                    } else {
                        node.back
                    };
                }
            }
        }
    }
}
