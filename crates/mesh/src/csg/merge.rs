//! Putting back together the pieces of one flat face that cutting left.

use std::collections::HashMap;
use std::rc::Rc;

use super::seams::{Seams, Weld};
use super::{cross, dot, sides, sub, Face, Point, Solid, ON};

/// How many times over the faces are looked through.
const ROUNDS: usize = 4;

/// A face by the numbers of its corners.
struct Numbered {
    ends: Vec<usize>,
    of: Face,
}

/// Whether two faces lie in one plane and show the same.
fn alike(a: &Face, b: &Face) -> bool {
    let laid = match (&a.laid, &b.laid) {
        (None, None) => true,
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        _ => false,
    };
    laid && a.color == b.color
        && dot(a.plane.normal, b.plane.normal) > 0.999_999
        && b.corners
            .iter()
            .all(|at| a.plane.over(*at).abs() <= ON * 0.1)
}

/// How far a corner is out of the line between those beside it, to the outside.
fn out(before: Point, at: Point, after: Point, normal: Point) -> f64 {
    let way = sub(after, before);
    let long = dot(way, way).sqrt();
    if long < ON {
        return f64::NEG_INFINITY;
    }
    dot(cross(sub(at, before), way), normal) / long
}

fn around(ends: &[usize], n: usize) -> [usize; 3] {
    let count = ends.len();
    [
        ends[(n + count - 1) % count],
        ends[n],
        ends[(n + 1) % count],
    ]
}

/// Two faces that share the side from the corner `from` of the first as one, if that
/// has no hollow.
fn together(a: &Numbered, from: usize, b: &Numbered, places: &[Point]) -> Option<Vec<usize>> {
    let (start, end) = (a.ends[from], a.ends[(from + 1) % a.ends.len()]);
    let mut ends: Vec<usize> = a
        .ends
        .iter()
        .copied()
        .cycle()
        .skip(from + 1)
        .take(a.ends.len())
        .collect();
    let back = b.ends.iter().position(|n| *n == start)?;
    let rest = b
        .ends
        .iter()
        .copied()
        .cycle()
        .skip(back + 1)
        .take(b.ends.len());
    ends.extend(rest.take_while(|n| *n != end));
    // Where they share more than one side, the corners between are gone to and back.
    while let Some(n) = (0..ends.len()).find(|n| {
        let [before, _, after] = around(&ends, *n);
        before == after
    }) {
        let next = (n + 1) % ends.len();
        ends.remove(n.max(next));
        ends.remove(n.min(next));
        if ends.len() < 3 {
            return None;
        }
    }
    let sound = (0..ends.len()).all(|n| {
        let [before, at, after] = around(&ends, n).map(|n| places[n]);
        out(before, at, after, a.of.plane.normal) >= -ON * 0.01
    });
    let mut once = ends.clone();
    once.sort_unstable();
    once.dedup();
    (sound && once.len() == ends.len()).then_some(ends)
}

impl Solid {
    /// The same solid with the pieces of each flat face joined where the whole has no
    /// hollow. What is made of a solid that was cut many times would have more faces
    /// each time without it.
    pub fn merged(self) -> Solid {
        let by = Solid::even([&self]);
        let mut whole = self.sized(by);
        for _ in 0..ROUNDS {
            let before = whole.faces.len();
            whole = whole.merged_once();
            if whole.faces.len() == before {
                break;
            }
        }
        whole.sized(1.0 / by)
    }

    fn merged_once(self) -> Solid {
        let seams = Seams::of(&self.faces);
        let mut weld = Weld::default();
        let mut faces: Vec<Option<Numbered>> = Vec::new();
        let mut by_side: HashMap<[usize; 2], usize> = HashMap::new();
        for (number, of) in self.faces.into_iter().enumerate() {
            let corners = seams.along(&of.corners);
            let mut ends: Vec<usize> = corners.iter().map(|at| weld.number(*at)).collect();
            ends.dedup();
            if ends.len() > 1 && ends.first() == ends.last() {
                ends.pop();
            }
            by_side.extend(sides(&ends).map(|(a, b)| ([a, b], number)));
            faces.push(Some(Numbered { ends, of }));
        }
        let places = weld.places;
        for number in 0..faces.len() {
            let Some(mut face) = faces[number].take() else {
                continue;
            };
            let mut at = 0;
            while at < face.ends.len() {
                let [_, a, b] = around(&face.ends, at);
                let other = by_side.get(&[b, a]).copied().filter(|n| *n != number);
                let next = other.and_then(|n| Some((n, faces[n].as_ref()?)));
                let whole = next
                    .filter(|(_, other)| alike(&face.of, &other.of))
                    .and_then(|(n, other)| Some((n, together(&face, at, other, &places)?)));
                let Some((other, ends)) = whole else {
                    at += 1;
                    continue;
                };
                faces[other] = None;
                by_side.extend(sides(&ends).map(|(a, b)| ([a, b], number)));
                face.ends = ends;
                face.of.corners = face.ends.iter().map(|n| places[*n]).collect();
                at = 0;
            }
            faces[number] = Some(face);
        }
        let straight = |face: Numbered| {
            let mut ends = face.ends;
            let mut n = 0;
            while n < ends.len() && ends.len() > 3 {
                let [before, at, after] = around(&ends, n).map(|n| places[n]);
                if out(before, at, after, face.of.plane.normal).abs() < ON * 0.01 {
                    ends.remove(n);
                } else {
                    n += 1;
                }
            }
            let corners = ends.iter().map(|n| places[*n]).collect();
            Face { corners, ..face.of }
        };
        Solid {
            faces: faces.into_iter().flatten().map(straight).collect(),
        }
    }
}
