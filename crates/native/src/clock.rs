//! The clock a game played here runs by, which stands still while the player is away.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Set in [`Inner::reading`] while the clock stands still.
const STANDS: u64 = 1 << 63;

/// A clock that all of a game's roles in this process share: its servers, its client and
/// their scripts. [`stop`](Self::stop) has it stand still and [`go`](Self::go) has it run on
/// from there, as if no time had passed.
///
/// Who runs by it on a thread of its own [takes part](Self::take_part), and says when it is
/// at rest, so that whoever stopped the clock can wait for that.
#[derive(Clone, Debug)]
pub struct GameClock(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    made: Instant,
    /// In nanoseconds: what the clock reads while it stands, with [`STANDS`] set; else how long
    /// it has stood in all.
    reading: AtomicU64,
    /// How many steps it was moved on by while it stood, and by how many nanoseconds they took
    /// it past the machine's own clock.
    steps: AtomicU64,
    ahead: AtomicU64,
    parts: Mutex<Parts>,
    changed: Condvar,
}

/// Each thread that takes part, by number, and whether it is at rest.
#[derive(Debug, Default)]
struct Parts {
    last: u64,
    all: Vec<(u64, bool)>,
}

impl Default for GameClock {
    fn default() -> GameClock {
        GameClock(Arc::new(Inner {
            made: Instant::now(),
            reading: AtomicU64::new(0),
            steps: AtomicU64::new(0),
            ahead: AtomicU64::new(0),
            parts: Mutex::default(),
            changed: Condvar::new(),
        }))
    }
}

impl Inner {
    fn parts(&self) -> MutexGuard<'_, Parts> {
        self.parts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The nanoseconds since the clock was made, whether or not it stood, and what it was moved
    /// on by past those.
    fn passed(&self) -> u64 {
        let passed = u64::try_from(self.made.elapsed().as_nanos()).unwrap_or(u64::MAX);
        passed.saturating_add(self.ahead.load(Ordering::Acquire)) & !STANDS
    }
}

impl GameClock {
    /// What it reads, in seconds from when it was made.
    pub fn seconds(&self) -> f64 {
        let mut reading = self.0.reading.load(Ordering::Acquire);
        loop {
            let nanoseconds = match reading & STANDS {
                0 => self.0.passed().saturating_sub(reading),
                _ => reading & !STANDS,
            };
            // The system may have held this thread up for all of the time the clock stood.
            let now = self.0.reading.load(Ordering::Acquire);
            if now == reading {
                return Duration::from_nanos(nanoseconds).as_secs_f64();
            }
            reading = now;
        }
    }

    /// Whether it stands still.
    pub fn stands(&self) -> bool {
        self.0.reading.load(Ordering::Acquire) & STANDS != 0
    }

    /// Has it stand still.
    pub fn stop(&self) {
        let _parts = self.0.parts();
        let stood = self.0.reading.load(Ordering::Acquire);
        if stood & STANDS == 0 {
            let reads = self.0.passed().saturating_sub(stood);
            self.0.reading.store(reads | STANDS, Ordering::Release);
            self.0.changed.notify_all();
        }
    }

    /// Has it run on from what it reads.
    pub fn go(&self) {
        let mut parts = self.0.parts();
        let reading = self.0.reading.load(Ordering::Acquire);
        if reading & STANDS != 0 {
            parts.all.iter_mut().for_each(|(_, rests)| *rests = false);
            let stood = self.0.passed().saturating_sub(reading & !STANDS);
            self.0.reading.store(stood, Ordering::Release);
            self.0.changed.notify_all();
        }
    }

    /// Moves a clock that stands still on by `length`, and has all who take part do what is
    /// due by then and rest again. One that runs is left as it is.
    pub fn step(&self, length: Duration) {
        let mut parts = self.0.parts();
        let reading = self.0.reading.load(Ordering::Acquire);
        if reading & STANDS == 0 {
            return;
        }
        let length = u64::try_from(length.as_nanos()).unwrap_or(0);
        let reads = (reading & !STANDS).saturating_add(length);
        let ahead = reads.saturating_sub(self.0.passed());
        self.0.ahead.fetch_add(ahead, Ordering::AcqRel);
        self.0.reading.store(reads | STANDS, Ordering::Release);
        self.0.steps.fetch_add(1, Ordering::AcqRel);
        parts.all.iter_mut().for_each(|(_, rests)| *rests = false);
        self.0.changed.notify_all();
    }

    /// How many [steps](Self::step) it was moved on by in all.
    pub fn steps(&self) -> u64 {
        self.0.steps.load(Ordering::Acquire)
    }

    /// Waits while the clock stands still and was moved on by `steps` steps and no more, for
    /// `most` at most.
    pub fn until_it_moves(&self, steps: u64, most: Duration) {
        let waits = |_: &mut Parts| self.stands() && self.steps() == steps;
        let waited = (self.0.changed).wait_timeout_while(self.0.parts(), most, waits);
        drop(waited);
    }

    /// Takes part in the game from now on, on a thread of its own.
    pub fn take_part(&self) -> Part {
        let mut parts = self.0.parts();
        parts.last += 1;
        let number = parts.last;
        parts.all.push((number, false));
        Part {
            clock: self.clone(),
            number,
        }
    }

    /// Waits until all who take part are at rest, for `most` at most. Says whether they are.
    pub fn until_at_rest(&self, most: Duration) -> bool {
        let busy = |parts: &mut Parts| parts.all.iter().any(|(_, rests)| !rests);
        let waited = (self.0.changed).wait_timeout_while(self.0.parts(), most, busy);
        let (mut parts, _) = waited.unwrap_or_else(PoisonError::into_inner);
        !busy(&mut parts)
    }

    /// Waits while the clock stands still, for `most` at most.
    pub fn until_it_goes(&self, most: Duration) {
        let waited = (self.0.changed).wait_timeout_while(self.0.parts(), most, |_| self.stands());
        drop(waited);
    }
}

/// A thread that takes part in a game: see [`GameClock::take_part`]. It does so until this is
/// dropped.
#[derive(Debug)]
pub struct Part {
    clock: GameClock,
    number: u64,
}

impl Part {
    pub fn clock(&self) -> &GameClock {
        &self.clock
    }

    /// Says that it is at rest: it does nothing more until the clock goes.
    pub fn rests(&self) {
        let mut parts = self.clock.0.parts();
        let own = parts.all.iter_mut().find(|(n, _)| *n == self.number);
        if let Some((_, rests)) = own {
            // One that went on meanwhile is not at rest.
            *rests = self.clock.stands();
            self.clock.0.changed.notify_all();
        }
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let mut parts = self.clock.0.parts();
        parts.all.retain(|(number, _)| *number != self.number);
        self.clock.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TURN: Duration = Duration::from_millis(20);

    #[test]
    fn a_clock_that_stood_goes_on_from_where_it_was() {
        let clock = GameClock::default();
        std::thread::sleep(TURN);
        let before = clock.seconds();
        assert!(before >= 0.02);
        clock.stop();
        let stood = clock.seconds();
        std::thread::sleep(TURN * 5);
        assert!(clock.stands());
        assert_eq!(clock.seconds(), stood);
        // Said twice it means no more.
        clock.stop();
        assert_eq!(clock.seconds(), stood);
        clock.go();
        clock.go();
        let after = clock.seconds();
        assert!((stood..stood + 0.08).contains(&after), "{stood} {after}");
        std::thread::sleep(TURN);
        assert!(clock.seconds() >= after + 0.02);
    }

    #[test]
    fn a_clock_that_stands_is_moved_on_a_step_at_a_time() {
        let clock = GameClock::default();
        let length = Duration::from_millis(10);
        clock.step(length);
        assert_eq!(clock.steps(), 0, "one that runs is not moved");
        let part = clock.take_part();
        clock.stop();
        part.rests();
        let stood = clock.seconds();
        for _ in 0..3 {
            clock.step(length);
            assert!(clock.stands() && !clock.until_at_rest(Duration::ZERO));
            part.rests();
        }
        assert!((clock.seconds() - stood - 0.03).abs() < 1e-6);
        // It is told of at once to who waits for it.
        clock.until_it_moves(2, Duration::from_secs(20));
        clock.until_it_moves(3, Duration::ZERO);
        // It was moved on by more than has passed, and does not go back for that.
        clock.go();
        assert!(clock.seconds() >= stood + 0.03 - 1e-6);
    }

    #[test]
    fn who_stops_the_clock_waits_for_all_who_take_part() {
        let clock = GameClock::default();
        assert!(clock.until_at_rest(Duration::ZERO), "nobody takes part");
        let (one, other) = (clock.take_part(), clock.take_part());
        // Nobody rests while the clock runs.
        one.rests();
        clock.stop();
        one.rests();
        assert!(!clock.until_at_rest(TURN));
        let thread = std::thread::spawn(move || {
            std::thread::sleep(TURN);
            other.rests();
            let clock = other.clock().clone();
            clock.until_it_goes(Duration::from_secs(20));
            clock.stands()
        });
        assert!(clock.until_at_rest(Duration::from_secs(20)));
        clock.go();
        assert!(!thread.join().unwrap());
        // The other has gone, and this one is to rest again.
        clock.stop();
        assert!(!clock.until_at_rest(Duration::ZERO));
        drop(one);
        assert!(clock.until_at_rest(Duration::ZERO));
    }
}
