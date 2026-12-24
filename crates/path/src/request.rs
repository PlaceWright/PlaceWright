//! What a search is asked for.

use std::rc::Rc;

use crate::area::Costs;
use crate::tile::Frame;
use crate::Agent;

/// A way of the game's own between two places.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// Where it leads from.
    pub from: [f32; 3],
    /// Where it leads to.
    pub to: [f32; 3],
    /// Its name.
    pub label: Rc<str>,
    /// Whether it leads back too.
    pub both_ways: bool,
}

/// A truss that can be climbed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Climb {
    pub(crate) middle: [f32; 2],
    pub(crate) half: [f32; 2],
    pub(crate) low: f32,
    pub(crate) high: f32,
}

impl Climb {
    /// A truss of a size.
    pub fn new(frame: &Frame, size: [f32; 3]) -> Climb {
        let half = frame.half(size);
        let at = frame.position;
        Climb {
            middle: [at[0], at[2]],
            half: [half[0], half[2]],
            low: at[1] - half[1],
            high: at[1] + half[1],
        }
    }

    /// Joins trusses that stand on each other into one.
    pub fn stack(mut all: Vec<Climb>) -> Vec<Climb> {
        all.sort_by(|one, two| one.low.total_cmp(&two.low));
        let mut stacked: Vec<Climb> = Vec::new();
        for climb in all {
            let under = stacked.iter_mut().find(|under| {
                (0..2).all(|n| (under.middle[n] - climb.middle[n]).abs() < 1.0)
                    && (under.high - climb.low).abs() < 0.5
            });
            match under {
                Some(under) => under.high = under.high.max(climb.high),
                None => stacked.push(climb),
            }
        }
        stacked
    }
}

/// What is asked of a search.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// Who walks.
    pub agent: Agent,
    /// What it costs to walk where.
    pub costs: Costs,
    /// How far apart the points on a straight way are. Infinite for none on it.
    pub spacing: f32,
    /// Where from.
    pub start: [f32; 3],
    /// Where to.
    pub goal: [f32; 3],
    /// The game's own ways.
    pub links: Rc<[Link]>,
    /// What can be climbed.
    pub climbs: Rc<[Climb]>,
}
