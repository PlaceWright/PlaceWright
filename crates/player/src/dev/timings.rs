//! A load's timeline on standard error, with `--timings`: when each step of the
//! startup ends, and every frame that takes longer than [`LONG_FRAME`], with what it
//! spent its time on; and at the end of the run what the frames of play cost.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use placewright_view::Meter;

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
    /// What each frame of play took in all, and each of its parts, a frame without
    /// a part counting none of it.
    played: Vec<Duration>,
    played_parts: BTreeMap<&'static str, Vec<Duration>>,
    /// What each part of each frame of play cost the graphics device, in the order
    /// drawn, where it was measured: in milliseconds, a frame without a part counting
    /// none of it.
    device_parts: Vec<(&'static str, Vec<f64>)>,
    /// What the frame going on cost the device, part by part.
    device: Vec<(&'static str, f64)>,
}

/// The frame during which the world is shown, whose costs are summed up.
pub const PLAYING: &str = "playing";

impl Timings {
    pub fn new(on: bool) -> Timings {
        Timings {
            on,
            from: Instant::now(),
            said: String::new(),
            frames: 0,
            parts: Vec::new(),
            played: Vec::new(),
            played_parts: BTreeMap::new(),
            device_parts: Vec::new(),
            device: Vec::new(),
        }
    }

    /// Whether the timeline is told.
    pub fn on(&self) -> bool {
        self.on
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

    /// Notes what each part of the frame going on cost the graphics device, in
    /// milliseconds.
    pub fn device(&mut self, parts: Vec<(&'static str, f64)>) {
        self.device.extend(parts);
    }

    /// Counts a frame that took `took`, done while `during`, and tells of it if it
    /// was long, with the parts it spent the most on.
    pub fn frame(&mut self, took: Duration, during: &str) {
        self.frames += 1;
        let parts = std::mem::take(&mut self.parts);
        let device = std::mem::take(&mut self.device);
        if self.on && during == PLAYING {
            let before = self.played.len();
            for (name, _) in &device {
                if !self.device_parts.iter().any(|(known, _)| known == name) {
                    self.device_parts.push((name, vec![0.0; before]));
                }
            }
            for (name, times) in &mut self.device_parts {
                times.push(
                    device
                        .iter()
                        .filter(|(part, _)| part == name)
                        .map(|(_, ms)| ms)
                        .sum(),
                );
            }
            let before = self.played.len();
            self.played.push(took);
            for (name, _) in &parts {
                self.played_parts
                    .entry(name)
                    .or_insert_with(|| vec![Duration::ZERO; before]);
            }
            for (name, times) in &mut self.played_parts {
                let spent = parts
                    .iter()
                    .filter(|(part, _)| part == name)
                    .map(|(_, took)| *took)
                    .sum();
                times.push(spent);
            }
        }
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

    /// What the frames of play cost, in lines to tell: for the whole frame's work,
    /// the wait that paces frames left out, and each part, the mean, median, 95th
    /// percentile and worst in milliseconds. Nothing without frames of play.
    pub fn summary(&self) -> Vec<String> {
        if self.played.is_empty() {
            return Vec::new();
        }
        let line = |name: &str, times: &[Duration]| {
            let [mean, median, high, worst] = spread(times);
            format!("{name:<26}{mean:8.2}{median:8.2}{high:8.2}{worst:8.2}")
        };
        let mut lines = vec![
            format!(
                "over {} frames of play, ms:    mean  median    95th   worst",
                self.played.len()
            ),
            line("frame", &self.played),
        ];
        for (name, times) in &self.played_parts {
            lines.push(line(&format!("  {name}"), times));
        }
        if !self.device_parts.is_empty() {
            let as_times = |ms: &[f64]| -> Vec<Duration> {
                ms.iter()
                    .map(|ms| Duration::from_secs_f64(ms / 1000.0))
                    .collect()
            };
            let totals: Vec<f64> = (0..self.played.len())
                .map(|frame| self.device_parts.iter().map(|(_, ms)| ms[frame]).sum())
                .collect();
            lines.push(line("on the device", &as_times(&totals)));
            for (name, ms) in &self.device_parts {
                lines.push(line(&format!("  {name}"), &as_times(ms)));
            }
        }
        lines
    }

    /// Tells [`summary`](Self::summary), if the timeline is told.
    pub fn tell_summary(&self) {
        if self.on {
            for line in self.summary() {
                eprintln!("placewright-player: timings {line}");
            }
        }
    }
}

impl Meter for Timings {
    fn part<T>(&mut self, name: &'static str, work: impl FnOnce() -> T) -> T {
        Timings::part(self, name, work)
    }
}

/// The mean, median, 95th percentile (the nearest rank) and greatest of `times`, in
/// milliseconds.
fn spread(times: &[Duration]) -> [f64; 4] {
    let mut ms: Vec<f64> = times.iter().map(|t| t.as_secs_f64() * 1000.0).collect();
    if ms.is_empty() {
        return [0.0; 4];
    }
    ms.sort_by(f64::total_cmp);
    let rank = |share: f64| ms[((share * ms.len() as f64).ceil() as usize).clamp(1, ms.len()) - 1];
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    [mean, rank(0.5), rank(0.95), ms[ms.len() - 1]]
}
