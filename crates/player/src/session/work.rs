//! The work a game spreads over frames, and the time a frame has for it.

use std::time::Instant;

/// How long a frame under the loading screen may spend on the work it spreads over
/// frames: building the terrain's body, decoding images and giving them to the
/// renderer. A frame overruns it by one piece of work at most.
pub const LOADING_WORK: std::time::Duration = std::time::Duration::from_millis(30);

/// The same, once the world is shown, for what still comes, so the game keeps its
/// pace.
pub const PLAYING_WORK: std::time::Duration = std::time::Duration::from_millis(4);

/// A frame's budget for work spread over frames, from the player's clock: it lasts
/// until a time.
pub struct Budget(Instant);

impl Budget {
    pub fn of(length: std::time::Duration) -> Budget {
        Budget(Instant::now() + length)
    }

    /// Whether there is time for more.
    pub fn more(&self) -> bool {
        Instant::now() < self.0
    }

    /// As [`more`](Self::more) for the work whose `turn` it is, with one piece of it
    /// done even in a frame whose own work leaves no time: a slow computer still
    /// comes to the end of it.
    pub fn in_turn(&self, turn: bool) -> impl FnMut() -> bool + '_ {
        let mut first = true;
        move || turn && (std::mem::take(&mut first) || self.more())
    }
}

/// The kinds of work spread over frames, in the order a frame does them.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Work {
    /// Building the terrain's body.
    Body,
    /// Meshing the terrain.
    Mesh,
    /// Decoding images and giving them to the renderer.
    Images,
    /// Readying what the picture needs on the graphics device: its pipelines, the
    /// terrain's chunks and the grass near the camera.
    Graphics,
}

impl Work {
    const ALL: [Work; 4] = [Work::Body, Work::Mesh, Work::Images, Work::Graphics];

    /// Whose turn follows this one's: the first kind after it, going round, that
    /// `has` work, or `None` if none has.
    pub fn next(self, has: impl Fn(Work) -> bool) -> Option<Work> {
        let at = self as usize;
        (1..=Work::ALL.len())
            .map(|n| Work::ALL[(at + n) % Work::ALL.len()])
            .find(|&work| has(work))
    }

    /// Whether `work` may use the frame's budget when it is `turn`'s: it may in
    /// its own turn, in no one's, and after the kind whose turn it is once that one
    /// has nothing left, as `has` says.
    pub fn may(work: Work, turn: Option<Work>, has: impl Fn(Work) -> bool) -> bool {
        match turn {
            None => true,
            Some(turn) => turn == work || (turn < work && !has(turn)),
        }
    }
}
