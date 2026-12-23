//! The work a game spreads over frames, and the time a frame has for it.

/// A frame's budget for work spread over frames, on the host's clock, in seconds: it
/// lasts until a time.
pub struct Budget<'a> {
    clock: &'a dyn Fn() -> f64,
    until: f64,
}

impl Budget<'_> {
    /// `length` seconds from now, by `clock`.
    pub fn of(clock: &dyn Fn() -> f64, length: f64) -> Budget<'_> {
        Budget {
            clock,
            until: clock() + length,
        }
    }

    /// Whether there is time for more.
    pub fn more(&self) -> bool {
        (self.clock)() < self.until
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    /// The kinds of work spread over frames take turns at a frame's budget, skipping
    /// those with none; a later kind has what is left once the one whose turn it is is
    /// done, and an earlier one never has it.
    #[test]
    fn the_work_spread_over_frames_takes_turns() {
        let every = |_: Work| true;
        let mut turn = Work::Graphics;
        let mut turns = Vec::new();
        for _ in 0..4 {
            turn = turn.next(every).unwrap();
            turns.push(turn);
        }
        assert_eq!(
            turns,
            [Work::Body, Work::Mesh, Work::Images, Work::Graphics]
        );
        // Only the mesh has work: it has every turn.
        let mesh = |work: Work| work == Work::Mesh;
        assert_eq!(Work::Body.next(mesh), Some(Work::Mesh));
        assert_eq!(Work::Mesh.next(mesh), Some(Work::Mesh));
        assert_eq!(Work::Images.next(|_| false), None);
        // In the body's turn, with the body done, the mesh and the images may work.
        let done = |work: Work| work != Work::Body;
        assert!(Work::may(Work::Mesh, Some(Work::Body), done));
        assert!(Work::may(Work::Images, Some(Work::Body), done));
        // With the body not done, neither may; nor may the body in the images' turn.
        assert!(!Work::may(Work::Mesh, Some(Work::Body), every));
        assert!(!Work::may(Work::Body, Some(Work::Images), |work| work != Work::Images));
        // With no one's turn, all may.
        assert!(Work::may(Work::Body, None, every));
    }

    /// A budget lasts its length of the host's clock; the work whose turn it is does
    /// one piece though it is spent, and other work none.
    #[test]
    fn the_work_whose_turn_it_is_does_a_piece_of_a_spent_budget() {
        let now = Cell::new(5.0);
        let clock = || now.get();
        let budget = Budget::of(&clock, 0.004);
        now.set(5.003);
        assert!(budget.more());
        now.set(5.004);
        assert!(!budget.more());
        let mut mine = budget.in_turn(true);
        assert_eq!([mine(), mine()], [true, false]);
        let mut other = budget.in_turn(false);
        assert!(!other());
    }
}
