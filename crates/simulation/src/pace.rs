//! Turns real time into whole simulation steps.

/// Steps per second of simulated time.
pub const STEP_RATE: f64 = 60.0;

/// The most real time one frame may feed in. After a long stall (a dragged window, a
/// breakpoint) the simulation carries on from where it was and does not race to catch
/// up.
const LONGEST_FRAME: f64 = 0.25;

/// Counts how many fixed steps are owed for the real time that has passed.
#[derive(Debug, Default)]
pub struct Pace {
    last: Option<f64>,
    owed: f64,
}

impl Pace {
    /// The length of one step, in seconds.
    pub fn step_length() -> f64 {
        1.0 / STEP_RATE
    }

    /// How long, in seconds, from the last reading until the next step is due.
    pub fn until_next(&self) -> f64 {
        (Self::step_length() - self.owed).max(0.0)
    }

    /// How far the last reading was into the step that is not yet due, from 0, the
    /// last step has only just run, to 1, the next is due.
    pub fn into_next(&self) -> f64 {
        (self.owed / Self::step_length()).clamp(0.0, 1.0)
    }

    /// Takes the clock's reading, in seconds, and returns the steps to run now.
    pub fn steps_due(&mut self, now: f64) -> u32 {
        let passed = match self.last.replace(now) {
            Some(last) => (now - last).clamp(0.0, LONGEST_FRAME),
            None => 0.0,
        };
        self.owed += passed;
        let step = Self::step_length();
        let mut steps = 0;
        // The small allowance keeps a frame of exactly one step from rounding to none.
        while self.owed + 1e-9 >= step {
            self.owed -= step;
            steps += 1;
        }
        steps
    }
}

#[cfg(test)]
mod tests {
    use super::Pace;

    #[test]
    fn the_first_reading_runs_nothing() {
        let mut pace = Pace::default();
        assert_eq!(pace.steps_due(100.0), 0);
    }

    #[test]
    fn one_step_per_sixtieth_of_a_second() {
        let mut pace = Pace::default();
        pace.steps_due(0.0);
        let mut total = 0;
        for frame in 1..=60 {
            total += pace.steps_due(f64::from(frame) / 60.0);
        }
        assert_eq!(total, 60);
    }

    #[test]
    fn fast_frames_share_a_step_and_slow_frames_run_several() {
        let mut pace = Pace::default();
        pace.steps_due(0.0);
        // 240 frames a second: a step every fourth frame.
        let steps: Vec<u32> = (1..=8)
            .map(|i| pace.steps_due(f64::from(i) / 240.0))
            .collect();
        assert_eq!(steps.iter().sum::<u32>(), 2);
        // One frame of a twentieth of a second: three steps.
        assert_eq!(pace.steps_due(8.0 / 240.0 + 0.05), 3);
    }

    #[test]
    fn a_stall_does_not_race_to_catch_up() {
        let mut pace = Pace::default();
        pace.steps_due(0.0);
        assert_eq!(pace.steps_due(10.0), 15);
    }

    #[test]
    fn a_clock_that_goes_back_runs_nothing() {
        let mut pace = Pace::default();
        pace.steps_due(5.0);
        assert_eq!(pace.steps_due(4.0), 0);
    }
}
