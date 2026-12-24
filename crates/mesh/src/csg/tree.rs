//! Space halved again and again by the planes of a solid, and where a face lies in it.

use super::{dot, Face, Plane, Side, ON};

/// How many faces are tried as the one to split by, for the one that cuts fewest.
const TRIED: usize = 12;

/// Space halved by the planes of a solid's faces until each piece is all inside it or
/// all outside.
pub(super) struct Tree {
    pub(super) nodes: Vec<Node>,
}

pub(super) struct Node {
    pub(super) plane: Plane,
    pub(super) front: Next,
    pub(super) back: Next,
}

#[derive(Clone, Copy)]
pub(super) enum Next {
    Node(usize),
    /// Whether the piece is inside.
    Leaf(bool),
}

/// Where a piece of a face lies: whether what is just before it, and what is just
/// behind it, is inside the other solid.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Lies {
    pub(super) before: bool,
    pub(super) behind: bool,
}

/// The node a branch hangs from, and whether it is the side before it.
type Under = Option<(usize, bool)>;

impl Tree {
    pub(super) fn of(faces: &[Face]) -> Tree {
        let mut nodes: Vec<Node> = Vec::new();
        // The faces still to place, and which side of which node they go on.
        let mut left: Vec<(Vec<Face>, Under)> = vec![(faces.to_vec(), None)];
        while let Some((faces, under)) = left.pop() {
            let Some(chosen) = splitter(&faces) else {
                continue;
            };
            let plane = faces[chosen].plane;
            let at = nodes.len();
            nodes.push(Node {
                plane,
                front: Next::Leaf(false),
                back: Next::Leaf(true),
            });
            match under {
                Some((node, true)) => nodes[node].front = Next::Node(at),
                Some((node, false)) => nodes[node].back = Next::Node(at),
                None => {}
            }
            let (mut front, mut back) = (Vec::new(), Vec::new());
            for (number, face) in faces.into_iter().enumerate() {
                // The one whose plane it is is used up, whatever rounding says of it.
                if number == chosen {
                    continue;
                }
                match face.about(&plane) {
                    Side::Front => front.push(face),
                    Side::Back => back.push(face),
                    Side::On => {}
                    Side::Across(ahead, behind) => {
                        front.extend(ahead);
                        back.extend(behind);
                    }
                }
            }
            left.push((front, Some((at, true))));
            left.push((back, Some((at, false))));
        }
        Tree { nodes }
    }

    /// Cuts a face where the solid's surface meets it, and says where each piece lies.
    pub(super) fn place(&self, face: &Face) -> Vec<(Face, Lies)> {
        struct Item {
            face: Face,
            next: Next,
            /// Of a face in one of the planes: what is still to be asked of what is
            /// behind it, once what is before it is known, and then what that is.
            behind: Option<Next>,
            before: Option<bool>,
        }
        let mut out = Vec::new();
        let mut left = vec![Item {
            face: face.clone(),
            next: if self.nodes.is_empty() {
                Next::Leaf(false)
            } else {
                Next::Node(0)
            },
            behind: None,
            before: None,
        }];
        while let Some(item) = left.pop() {
            let at = match (item.next, item.behind) {
                (Next::Node(at), _) => at,
                (Next::Leaf(inside), Some(behind)) => {
                    left.push(Item {
                        next: behind,
                        behind: None,
                        before: Some(inside),
                        ..item
                    });
                    continue;
                }
                (Next::Leaf(inside), None) => {
                    let lies = Lies {
                        before: item.before.unwrap_or(inside),
                        behind: inside,
                    };
                    out.push((item.face, lies));
                    continue;
                }
            };
            let node = &self.nodes[at];
            match item.face.about(&node.plane) {
                Side::Front => left.push(Item {
                    next: node.front,
                    ..item
                }),
                Side::Back => left.push(Item {
                    next: node.back,
                    ..item
                }),
                Side::On => {
                    let same = dot(item.face.plane.normal, node.plane.normal) > 0.0;
                    let (ahead, back) = if same {
                        (node.front, node.back)
                    } else {
                        (node.back, node.front)
                    };
                    left.push(match (item.behind, item.before) {
                        (None, None) => Item {
                            next: ahead,
                            behind: Some(back),
                            ..item
                        },
                        // Its plane came before, by a hair another: only the side now
                        // asked of matters.
                        (Some(_), _) => Item {
                            next: ahead,
                            ..item
                        },
                        (None, Some(_)) => Item { next: back, ..item },
                    });
                }
                Side::Across(ahead, behind) => {
                    for (face, next) in [(ahead, node.front), (behind, node.back)] {
                        if let Some(face) = face {
                            left.push(Item {
                                face,
                                next,
                                behind: item.behind,
                                before: item.before,
                            });
                        }
                    }
                }
            }
        }
        out
    }
}

/// The face whose plane to split the others by: of a few, the one that cuts fewest and keeps
/// the two sides most alike.
fn splitter(faces: &[Face]) -> Option<usize> {
    let step = (faces.len() / TRIED).max(1);
    let worth = |plane: &Plane| {
        let (mut cut, mut front, mut back) = (0_i64, 0_i64, 0_i64);
        // A sample says enough of many.
        for face in faces.iter().step_by((faces.len() / 256).max(1)) {
            let (mut over, mut under) = (false, false);
            for at in &face.corners {
                let n = plane.over(*at);
                over |= n > ON;
                under |= n < -ON;
            }
            match (over, under) {
                (true, true) => cut += 1,
                (true, false) => front += 1,
                (false, true) => back += 1,
                (false, false) => {}
            }
        }
        cut * 8 + (front - back).abs()
    };
    let tried = (0..faces.len()).step_by(step);
    tried.min_by_key(|n| worth(&faces[*n].plane))
}
