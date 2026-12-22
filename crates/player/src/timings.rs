//! A load's timeline on standard error, with `--timings`: when each step of the
//! startup ends, and every frame that takes longer than [`LONG_FRAME`], with what it
//! spent its time on.

use std::time::{Duration, Instant};

/// A frame longer than this is told of.
pub const LONG_FRAME: Duration = Duration::from_millis(50);

/// Tells, if asked to, when each step happens, in seconds from the program's start.
pub struct Timings {
    on: bool,
    from: Instant,
    /// The last step told of, so each is told once.
    said: String,
    /// How many frames there have been.
    frames: u64,
    /// What the frame going on has spent its time on so far.
    parts: Vec<(&'static str, Duration)>,
}

impl Timings {
    pub fn new(on: bool) -> Timings {
        Timings {
            on,
            from: Instant::now(),
            said: String::new(),
            frames: 0,
            parts: Vec::new(),
        }
    }

    /// Tells of a step.
    pub fn mark(&self, what: &str) {
        self.mark_at(what, Instant::now());
    }

    /// Tells of a step that happened at `at`, as on another thread.
    pub fn mark_at(&self, what: &str, at: Instant) {
        if self.on {
            eprintln!(
                "placewright-player: timings {:8.3} s  {what}",
                at.saturating_duration_since(self.from).as_secs_f64()
            );
        }
    }

    /// Tells of a step, unless it is the one told of last, as the loading screen's
    /// words are from frame to frame.
    pub fn step(&mut self, what: &str) {
        if self.on && self.said != what {
            self.mark(what);
            self.said = what.to_owned();
        }
    }

    /// Runs `work`, a part of the frame going on, and notes how long it took.
    pub fn part<T>(&mut self, name: &'static str, work: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let done = work();
        if self.on {
            self.parts.push((name, started.elapsed()));
        }
        done
    }

    /// Counts a frame that took `took`, done while `during`, and tells of it if it
    /// was long, with the parts it spent the most on.
    pub fn frame(&mut self, took: Duration, during: &str) {
        self.frames += 1;
        let parts = std::mem::take(&mut self.parts);
        if self.on && took > LONG_FRAME {
            let ms = |took: Duration| took.as_secs_f64() * 1000.0;
            let parts: Vec<String> = parts
                .iter()
                .filter(|(_, took)| ms(*took) >= 1.0)
                .map(|(name, took)| format!("{name} {:.0}", ms(*took)))
                .collect();
            eprintln!(
                "placewright-player: timings {:8.3} s  frame {} took {:.0} ms ({during}): {}",
                self.from.elapsed().as_secs_f64(),
                self.frames,
                ms(took),
                parts.join(", ")
            );
        }
    }
}
