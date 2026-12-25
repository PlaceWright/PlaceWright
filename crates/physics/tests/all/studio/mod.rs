//! Reads Studio's record of a physics place and plays the place in our physics
//! beside it. The places and the record's format are in
//! `.claude/docs/physics-places.md`.

use std::collections::BTreeMap;

use placewright_core::value::CFrame;
use placewright_core::{DataModel, InstanceId, Value};
use placewright_physics::Physics;
use placewright_testkit::places;

/// The folder of the station places in `fixtures/places`.
const FOLDER: &str = "03-physics";

/// Scheduler steps a second.
pub const RATE: f64 = 60.0;

/// One part's path through a run: where it was at each sample, or `None` once it
/// was destroyed.
pub type Track = Vec<Option<[f32; 3]>>;

/// A station played twice: by Studio, from the record, and by us.
pub struct Run {
    station: String,
    /// The simulated time of each sample, the first 0.
    pub times: Vec<f64>,
    /// Each loose part's path below the station folder.
    pub names: Vec<String>,
    /// Where Studio had each part at each sample.
    pub studio: Vec<Track>,
    /// Where we have it.
    pub ours: Vec<Track>,
    /// How we have it turned at each sample, by rows.
    pub turned: Vec<Vec<[[f32; 3]; 3]>>,
    /// How many seconds Studio's own recordings agree about each part. What it does
    /// after that is chance.
    pub agreed: Vec<f64>,
}

/// How far from Studio's part ours may be: half a stud, 15 hundredths of how far
/// Studio's has gone, and how far it goes in a twentieth of a second.
pub fn tolerance(travelled: f32, speed: f32) -> f32 {
    0.5 + 0.15 * travelled + 0.05 * speed
}

fn place(model: &DataModel, id: InstanceId) -> Option<CFrame> {
    match model.get(id, "CFrame") {
        Ok(Value::CFrame(place)) => Some(place),
        _ => None,
    }
}

/// What Studio does that is broken, and that we are not to match: the start of a
/// station's file name, and the start of the names of its parts that nothing is held
/// to. `.claude/docs/physics-places.md` says what Studio does with each.
const BROKEN_IN_STUDIO: &[(&str, &str)] = &[
    // Towers saved at rest sink, sway and fall over.
    ("15-", "Tower"),
    ("15-", "DensityTower"),
    // A ball at rest stays where it is the first time another strikes it.
    ("22-", "Ball"),
    // So does a row of blocks at rest.
    ("22-", "BlockRow"),
    // Fast parts pass through thin walls and fall out of the world.
    ("23-", ""),
];

/// Parts Studio's record has fall late: the start of a station's file name, the start of
/// the parts' names, when the delay is over and how many samples long it is. Studio ran
/// them at half speed for a fifth of a second as the place started. Each is held to our
/// part of that much earlier, or to ours as it is if it was not one of those delayed.
const LATE_IN_STUDIO: &[(&str, &str, f64, usize)] = &[("17-", "Cube", 0.4, 2)];

/// Whether a part is one Studio's [broken behaviour](BROKEN_IN_STUDIO) reaches.
fn broken_in_studio(station: &str, part: &str) -> bool {
    BROKEN_IN_STUDIO
        .iter()
        .any(|(file, name)| station.starts_with(file) && part.starts_with(name))
}

/// Plays the station place of that file name, without its extension, for as long
/// as Studio's record of it runs.
pub fn run(station: &str) -> Run {
    let record = places::text(&format!("{FOLDER}/record/{station}.csv"));
    let mut names = Vec::new();
    let mut index = BTreeMap::new();
    let mut times = Vec::new();
    let mut studio: Vec<Track> = Vec::new();
    let mut now: Vec<Option<[f32; 3]>> = Vec::new();
    let mut agreed = Vec::new();
    let number = |text: &str| -> f64 { text.parse().expect("a number in the record") };
    for line in record.lines() {
        let fields: Vec<&str> = line.split(',').collect();
        match fields[0] {
            "P" => {
                index.insert(fields[1], names.len());
                names.push(fields[2..].join(","));
                studio.push(Vec::new());
                now.push(None);
                agreed.push(0.0);
            }
            "T" => {
                if !times.is_empty() {
                    for (track, at) in studio.iter_mut().zip(&now) {
                        track.push(*at);
                    }
                }
                times.push(number(fields[1]));
            }
            "M" => {
                now[index[fields[1]]] = Some([
                    number(fields[2]) as f32,
                    number(fields[3]) as f32,
                    number(fields[4]) as f32,
                ]);
            }
            "X" => now[index[fields[1]]] = None,
            "A" => agreed[index[fields[1]]] = number(fields[2]),
            _ => {}
        }
    }
    for (track, at) in studio.iter_mut().zip(&now) {
        track.push(*at);
    }
    for (name, agreed) in names.iter().zip(&mut agreed) {
        if broken_in_studio(station, name) {
            *agreed = 0.0;
        }
    }

    let mut model = places::load(&format!("{FOLDER}/{station}.rbxlx"));
    let root = places::stations(&model)[0];
    let parts: Vec<InstanceId> = names
        .iter()
        .map(|path| {
            // A part's name may hold a dot.
            path.split('/').fold(root, |at, name| {
                model
                    .find_first_child(at, name)
                    .unwrap()
                    .unwrap_or_else(|| panic!("no {path} in {station}"))
            })
        })
        .collect();

    let mut physics = Physics::new();
    let mut ours: Vec<Track> = vec![Vec::new(); parts.len()];
    let mut turned = vec![Vec::new(); parts.len()];
    let mut step = 0u32;
    for time in &times {
        let until = (time * RATE).round() as u32;
        while step < until {
            physics.step(&mut model, 1.0 / RATE);
            step += 1;
        }
        for ((track, turned), part) in ours.iter_mut().zip(&mut turned).zip(&parts) {
            let at = place(&model, *part);
            track.push(at.map(|at| at.position));
            turned.push(at.map_or([[0.0; 3]; 3], |at| at.rotation));
        }
    }
    Run {
        station: station.to_string(),
        times,
        names,
        studio,
        ours,
        turned,
        agreed,
    }
}

/// How far apart two points are.
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

impl Run {
    /// How many seconds our part keeps within [`tolerance`] of Studio's, counted no
    /// further than Studio agrees with itself about it.
    pub fn matched(&self, part: usize) -> f64 {
        let late = LATE_IN_STUDIO.iter().find(|(file, name, ..)| {
            self.station.starts_with(file) && self.names[part].starts_with(name)
        });
        let delayed = late.map_or(0.0, |(.., over, by)| self.matched_late(part, *over, *by));
        self.matched_late(part, 0.0, 0).max(delayed)
    }

    /// [`Run::matched`] against our part `late` samples earlier, from `over` seconds on.
    fn matched_late(&self, part: usize, over: f64, late: usize) -> f64 {
        let limit = self.agreed[part];
        let (mut travelled, mut matched) = (0.0f32, 0.0);
        let mut before = self.studio[part][0];
        for (at, time) in self.times.iter().enumerate() {
            if *time > limit {
                break;
            }
            let studio = self.studio[part][at];
            let ours = self.ours[part][at.saturating_sub(late)];
            let near = match (studio, ours, before) {
                (Some(studio), Some(ours), Some(before)) => {
                    let moved = distance(studio, before);
                    travelled += moved;
                    let speed = if at == 0 {
                        0.0
                    } else {
                        moved / (time - self.times[at - 1]) as f32
                    };
                    *time < over || distance(studio, ours) <= tolerance(travelled, speed)
                }
                (None, None, _) => true,
                _ => false,
            };
            if !near {
                return matched;
            }
            matched = *time;
            before = studio;
        }
        limit
    }

    /// Whether our part does what Studio's does for as long as Studio agrees with
    /// itself. `None` for a part Studio does not agree about for even half a second.
    pub fn matches(&self, part: usize) -> Option<bool> {
        (self.agreed[part] >= 0.5).then(|| self.matched(part) >= self.agreed[part])
    }

    /// The parts that match, of those Studio agrees about.
    pub fn score(&self) -> (usize, usize) {
        let all: Vec<bool> = (0..self.names.len())
            .filter_map(|part| self.matches(part))
            .collect();
        (all.iter().filter(|matches| **matches).count(), all.len())
    }
}
