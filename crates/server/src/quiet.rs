//! Lines of the log that somebody on the network can cause, held to a few a minute of each
//! kind for each of them: the first are written and the rest are counted, and how many were
//! left out is said once the minute is over. So nobody fills the log, and nobody's lines
//! hide another's.

use std::collections::HashMap;
use std::hash::Hash;

/// How long the first lines are counted for, in seconds. **Proposed:** short enough that
/// what goes on for an hour is seen to, and long enough that it is a line a minute.
pub const WINDOW: f64 = 60.0;

/// The most that are counted apart. Of more at once the lines are left out and counted
/// together. **Proposed:** more than any server has players, at about 100 bytes each.
const MOST_APART: usize = 10_000;

/// The lines of some kind, told apart by a `K`: who caused them, and what of.
#[derive(Debug)]
pub struct Few<K> {
    most: u32,
    counts: HashMap<K, Count>,
    /// Those of whoever there was no room for.
    others: u64,
}

#[derive(Debug)]
struct Count {
    since: f64,
    came: u64,
}

/// Lines that were left out.
#[derive(Debug, PartialEq, Eq)]
pub struct LeftOut<K> {
    /// None for those of many, which are not told apart.
    pub of: Option<K>,
    pub lines: u64,
}

impl<K: Eq + Hash> Few<K> {
    /// So many of each in a [`WINDOW`].
    pub fn new(most: u32) -> Few<K> {
        Few {
            most,
            counts: HashMap::new(),
            others: 0,
        }
    }

    /// Counts a line at `now`, in seconds, and says whether it is written.
    pub fn may(&mut self, of: K, now: f64) -> bool {
        if self.counts.len() >= MOST_APART && !self.counts.contains_key(&of) {
            self.others += 1;
            return false;
        }
        let count = self.counts.entry(of).or_insert(Count {
            since: now,
            came: 0,
        });
        count.came += 1;
        count.came <= u64::from(self.most)
    }

    /// What was left out of each whose minute is over, who is then forgotten. Called
    /// every now and then, or the minute never ends.
    pub fn left_out(&mut self, now: f64) -> Vec<LeftOut<K>> {
        let most = u64::from(self.most);
        let over = |_: &K, count: &mut Count| now - count.since >= WINDOW;
        let over = self.counts.extract_if(over);
        let mut all: Vec<_> = over
            .filter(|(_, count)| count.came > most)
            .map(|(of, count)| LeftOut {
                of: Some(of),
                lines: count.came - most,
            })
            .collect();
        if self.others > 0 && self.counts.len() < MOST_APART {
            all.push(LeftOut {
                of: None,
                lines: std::mem::take(&mut self.others),
            });
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_are_written_and_the_rest_counted_for_each_apart() {
        let mut few = Few::new(3);
        let written = (0..1000).filter(|_| few.may("greedy", 0.0)).count();
        assert_eq!(written, 3);
        assert!((0..3).all(|_| few.may("other", 30.0)));
        assert_eq!(few.left_out(59.0), []);
        let of = Some("greedy");
        assert_eq!(few.left_out(60.0), [LeftOut { of, lines: 997 }]);
        // Another minute begins, and who stayed within it is never told of.
        assert!(few.may("greedy", 61.0));
        assert_eq!(few.left_out(1000.0), []);
        assert!(few.counts.is_empty());
    }

    #[test]
    fn of_very_many_the_last_are_counted_together() {
        let mut few = Few::new(1);
        for n in 0..MOST_APART + 50 {
            few.may(n, 0.0);
        }
        assert_eq!(few.counts.len(), MOST_APART);
        assert!(few.may(0, 0.0) == few.may(0, 0.0));
        let out = few.left_out(60.0);
        assert!(
            out.contains(&LeftOut {
                of: None,
                lines: 50
            }),
            "{out:?}"
        );
    }
}
