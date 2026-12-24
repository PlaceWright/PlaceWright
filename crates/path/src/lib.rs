//! Finds ways for a walking agent through a world of solids.
//!
//! The world is cut into upright columns a stud wide, [`TILE`] by [`TILE`] of them to a
//! tile. A tile is read from the solids that reach it the first time a search comes there
//! and kept until something in it changes. On its floors a search goes from cell to cell,
//! and what it finds is pulled straight and given as points to walk to.
//!
//! This crate is client-safe: it must build for WebAssembly and must not use files,
//! threads, sockets or the wall clock. It knows nothing of the tree or of the physics
//! engine: whoever owns the solids hands them over as a [`Source`]. How much is done at
//! once is counted in work and not in time, so a run is the same on every machine.
//!
//! The design is in `.claude/docs/design/pathfinding.md`.

mod area;
mod found;
mod graph;
mod jump;
mod pocket;
mod pull;
mod request;
mod search;
mod steps;
mod tile;
mod world;

pub use area::{Areas, Costs};
pub use found::{Action, Found, Leg, Outcome, Waypoint};
pub use request::{Climb, Link, Request};
pub use search::{Search, MOST_NODES};
pub use tile::{Builder, Frame, Region, TILE};
pub use world::{Source, World};

/// How high a step an agent walks up, in studs: a little under the hip height of the
/// default character, below which a step does not touch it.
pub const STEP: f32 = 1.9;

/// The steepest floor an agent walks on, as the upward part of its normal: 60 degrees.
pub const STEEPEST: f32 = 0.5;

/// The label of a waypoint that is jumped to, and the key of the cost of jumping.
pub const JUMP: &str = "Jump";

/// The label of a waypoint that is climbed to, and the key of the cost of climbing.
pub const CLIMB: &str = "Climb";

/// Who walks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    /// Half the width it needs, in studs.
    pub radius: f32,
    /// The height it needs, in studs.
    pub height: f32,
    /// Whether it may jump: up, over a gap, or down from a ledge.
    pub jumps: bool,
    /// Whether it may climb trusses.
    pub climbs: bool,
}

impl Default for Agent {
    fn default() -> Agent {
        Agent {
            radius: 2.0,
            height: 5.0,
            jumps: true,
            climbs: false,
        }
    }
}

/// The widest agent, in studs of radius. A wider one is taken as this wide.
pub(crate) const WIDEST: f32 = 30.0;

impl Agent {
    /// How near to an obstacle the middle of the agent may come. Some is given away to the
    /// grid: the middle of a cell is up to 0.7 studs from the middle of a passage, and one
    /// just wide enough is to be passed.
    pub(crate) fn room(&self) -> f32 {
        let radius = if self.radius.is_finite() {
            self.radius.clamp(0.0, WIDEST)
        } else {
            WIDEST
        };
        (radius - 0.7).max(radius * 0.65).max(0.1)
    }

    pub(crate) fn tall(&self) -> f32 {
        if self.height.is_finite() {
            self.height.max(0.1)
        } else {
            f32::MAX
        }
    }
}
