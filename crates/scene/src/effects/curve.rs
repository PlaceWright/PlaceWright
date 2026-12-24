//! Number and colour sequences, made quick to read many times a frame.

use placewright_core::value::{ColorSequenceKeypoint, NumberSequenceKeypoint};

use super::math::{hashed, mix};

/// How many steps a sequence is read in.
const STEPS: usize = 64;

/// A `NumberSequence`.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    /// Its value at each step, where no key of it has an envelope.
    table: [f32; STEPS + 1],
    /// Its keys, where one has.
    keys: Option<Vec<NumberSequenceKeypoint>>,
}

/// The value at `at` of a list of points in order of `time`.
fn read<K>(keys: &[K], at: f32, time: impl Fn(&K) -> f32, value: impl Fn(usize) -> f32) -> f32 {
    let next = keys.iter().position(|key| time(key) >= at);
    match next {
        None => value(keys.len().saturating_sub(1)),
        Some(0) => value(0),
        Some(next) => {
            let (from, to) = (time(&keys[next - 1]), time(&keys[next]));
            let share = if to > from {
                (at - from) / (to - from)
            } else {
                1.0
            };
            mix(value(next - 1), value(next), share)
        }
    }
}

fn stepped(table: &[f32; STEPS + 1], at: f32) -> f32 {
    let place = at.clamp(0.0, 1.0) * STEPS as f32;
    let step = (place as usize).min(STEPS - 1);
    mix(table[step], table[step + 1], place - step as f32)
}

impl Curve {
    pub fn flat(value: f32) -> Curve {
        Curve {
            table: [value; STEPS + 1],
            keys: None,
        }
    }

    /// Through these points, each a time and a value, in order of time.
    pub fn through(points: &[(f32, f32)]) -> Curve {
        let keys: Vec<_> = points
            .iter()
            .map(|(time, value)| NumberSequenceKeypoint {
                time: *time,
                value: *value,
                envelope: 0.0,
            })
            .collect();
        Curve::new(&keys)
    }

    pub fn new(keys: &[NumberSequenceKeypoint]) -> Curve {
        if keys.is_empty() {
            return Curve::flat(0.0);
        }
        Curve {
            table: std::array::from_fn(|step| {
                let at = step as f32 / STEPS as f32;
                read(keys, at, |key| key.time, |index| keys[index].value)
            }),
            keys: keys
                .iter()
                .any(|key| key.envelope != 0.0)
                .then(|| keys.to_vec()),
        }
    }

    /// Every value times `by`.
    pub fn times(mut self, by: f32) -> Curve {
        self.table = self.table.map(|value| value * by);
        for key in self.keys.iter_mut().flatten() {
            key.value *= by;
            key.envelope *= by;
        }
        self
    }

    /// Its value at `at`, from 0 to 1, for the particle `seed`: each key off by a share
    /// of its envelope that is the particle's own.
    pub fn at(&self, at: f32, seed: u32) -> f32 {
        let Some(keys) = &self.keys else {
            return stepped(&self.table, at);
        };
        read(
            keys,
            at,
            |key| key.time,
            |index| {
                let key = &keys[index];
                key.value + key.envelope * (hashed(seed, index as u32) * 2.0 - 1.0)
            },
        )
    }

    /// The greatest it can be.
    pub fn most(&self) -> f32 {
        let table = self.table.iter().fold(0.0_f32, |most, v| most.max(*v));
        let keys = self.keys.iter().flatten();
        keys.fold(table, |most, key| most.max(key.value + key.envelope))
    }

    /// The farthest from 0 it can be, either way.
    pub fn farthest(&self) -> f32 {
        let table = self.table.iter().fold(0.0_f32, |most, v| most.max(v.abs()));
        let keys = self.keys.iter().flatten();
        keys.fold(table, |most, key| most.max(key.value.abs() + key.envelope))
    }

    /// Whether it is 0 throughout.
    pub fn is_nothing(&self) -> bool {
        self.keys.is_none() && self.table.iter().all(|value| *value == 0.0)
    }
}

/// A `ColorSequence`.
#[derive(Clone, Debug, PartialEq)]
pub struct Colors([[f32; STEPS + 1]; 3]);

impl Colors {
    pub fn flat(color: [f32; 3]) -> Colors {
        Colors(color.map(|c| [c; STEPS + 1]))
    }

    pub fn new(keys: &[ColorSequenceKeypoint]) -> Colors {
        if keys.is_empty() {
            return Colors::flat([1.0; 3]);
        }
        Colors([0, 1, 2].map(|channel| {
            std::array::from_fn(|step| {
                let at = step as f32 / STEPS as f32;
                read(keys, at, |key| key.time, |i| keys[i].color[channel])
            })
        }))
    }

    pub fn at(&self, at: f32) -> [f32; 3] {
        let place = at.clamp(0.0, 1.0) * STEPS as f32;
        let step = (place as usize).min(STEPS - 1);
        let share = place - step as f32;
        [0, 1, 2].map(|c| mix(self.0[c][step], self.0[c][step + 1], share))
    }
}

/// A colour and how much of it is hidden, as the renderer takes them.
pub fn packed(color: [f32; 3], transparency: f32) -> [u8; 4] {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [
        byte(color[0]),
        byte(color[1]),
        byte(color[2]),
        byte(1.0 - transparency),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(time: f32, value: f32, envelope: f32) -> NumberSequenceKeypoint {
        NumberSequenceKeypoint {
            time,
            value,
            envelope,
        }
    }

    #[test]
    fn a_curve_runs_straight_from_key_to_key() {
        let curve = Curve::new(&[key(0.0, 1.0, 0.0), key(0.5, 3.0, 0.0), key(1.0, 0.0, 0.0)]);
        for (at, value) in [(0.0, 1.0), (0.25, 2.0), (0.5, 3.0), (0.75, 1.5), (1.0, 0.0)] {
            assert!((curve.at(at, 9) - value).abs() < 1e-4, "{at}");
        }
        assert_eq!(curve.most(), 3.0);
        assert!(!curve.is_nothing() && Curve::flat(0.0).is_nothing());
    }

    #[test]
    fn an_envelope_is_each_particles_own_and_stays_its_own() {
        let curve = Curve::new(&[key(0.0, 5.0, 2.0), key(1.0, 5.0, 2.0)]);
        let values: Vec<f32> = (0..50).map(|seed| curve.at(0.3, seed)).collect();
        assert!(values.iter().all(|v| (3.0..=7.0).contains(v)));
        assert!(values.iter().any(|v| (v - values[0]).abs() > 0.5));
        assert_eq!(curve.at(0.3, 4), curve.at(0.3, 4));
    }

    #[test]
    fn colours_mix_channel_by_channel() {
        let key = |time, color| ColorSequenceKeypoint { time, color };
        let colors = Colors::new(&[key(0.0, [1.0, 0.0, 0.0]), key(1.0, [0.0, 0.0, 1.0])]);
        assert_eq!(packed(colors.at(0.0), 0.0), [255, 0, 0, 255]);
        assert_eq!(packed(colors.at(0.5), 0.5), [128, 0, 128, 128]);
    }
}
