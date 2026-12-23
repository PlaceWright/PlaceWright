//! The water's look, its swell and its ripples.

use crate::Color;

/// The water's look, as the `Terrain` states it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    pub color: Color,
    /// 0 is opaque, 1 clear.
    pub transparency: f32,
    /// How much of the sky the water mirrors, 0 to 1.
    pub reflectance: f32,
    /// How tall the waves are, 0 to 1.
    pub wave_size: f32,
    /// How fast the waves move, 0 to 100.
    pub wave_speed: f32,
}

impl Default for Water {
    /// The water of a new place.
    fn default() -> Self {
        Water {
            color: Color::new(12.0 / 255.0, 84.0 / 255.0, 92.0 / 255.0),
            transparency: 0.3,
            reflectance: 1.0,
            wave_size: 0.15,
            wave_speed: 10.0,
        }
    }
}

/// How high the swell rises above the water's still level, in studs, for each
/// `WaterWaveSize`, as Studio's was measured against a wall; between them a straight line.
const SWELL_RISE: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.05, 0.03),
    (0.15, 0.15),
    (0.25, 0.41),
    (0.5, 0.87),
    (0.75, 1.16),
    (1.0, 1.47),
];

/// How many studs from crest to crest the swell is at a `WaterWaveSize` of 1; it goes by
/// the size's square root.
const SWELL_LENGTH: f32 = 85.6;

/// How many studs the swell runs while the ripples play once.
const RIPPLE_LOOP: f64 = 20.0;

/// The water's swell and ripples as they stand at one moment.
///
/// The swell is one train of waves that runs along -X at `WaterWaveSpeed` studs a second,
/// its crests along Z. The ripples play in place, over and over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Waves {
    /// How high the swell rises above the still level, in studs.
    pub rise: f32,
    /// How many crests there are to a stud.
    pub crests: f32,
    /// How far the swell has run, in crests, from 0 to 1.
    pub run: f32,
    /// How far the ripples are through their loop, from 0 to 1.
    pub ripple: f32,
}

impl Waves {
    /// The waves once a swell has run `studs`, for a `WaterWaveSize`.
    pub fn new(size: f32, studs: f64) -> Waves {
        let size = size.clamp(0.0, 1.0);
        let mut rise = 0.0;
        for pair in SWELL_RISE.windows(2) {
            let ((a, low), (b, high)) = (pair[0], pair[1]);
            if size > a {
                rise = low + (high - low) * ((size - a) / (b - a)).min(1.0);
            }
        }
        // A swell with no height may be as long as any.
        let length = SWELL_LENGTH * size.max(0.01).sqrt();
        Waves {
            rise,
            crests: 1.0 / length,
            run: (studs / f64::from(length)).fract() as f32,
            ripple: (studs / RIPPLE_LOOP).fract() as f32,
        }
    }

    /// How far the swell lifts the water's surface at a place along X, in studs, as
    /// `terrain.wgsl` does.
    #[cfg(test)]
    pub fn height(&self, x: f32) -> f32 {
        self.rise * (std::f32::consts::TAU * (x * self.crests + self.run)).sin()
    }
}

/// How many studs the swell has run: `WaterWaveSpeed` each second, so a change of speed
/// changes how fast the waves move from where they are, and a speed of 0 holds them
/// where they are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WaveClock {
    last: Option<f64>,
    studs: f64,
}

impl WaveClock {
    /// Moves the waves on to a frame's `time` at `speed`, and gives how far they have
    /// run. Time that goes back, or jumps more than a second, does not move them.
    pub fn advance(&mut self, time: f64, speed: f32) -> f64 {
        // At first as if they had run since the game's time began, so they stand the same
        // at one time whenever the terrain was first drawn.
        let step = time - self.last.unwrap_or(0.0);
        if self.last.is_none() || (0.0..=1.0).contains(&step) {
            self.studs += step * f64::from(speed.clamp(0.0, 100.0));
        }
        self.last = Some(time);
        self.studs
    }
}

/// The side of each image of the water's ripples, in pixels, and how many there are.
pub(crate) const RIPPLE_SIDE: u32 = 256;

pub(crate) const RIPPLE_LAYERS: u32 = 4;

/// How many times the spread of a ripple image's slopes its bytes reach either way.
/// `terrain.wgsl` holds the same number.
const RIPPLE_REACH: f32 = 4.0;

/// How far a train of ripples may run aside from the image's height, in radians, so
/// their crests lie more across the image than up it.
const RIPPLE_SPREAD: f32 = 1.2;

/// The water's ripples as images that tile, one for each number of times its waves pass
/// a point while the ripples play once: one for the first, two for the second, and so on.
///
/// Each is many trains of waves running up and down the image, more or less, each a whole number of times across
/// the image so that it tiles. A wave that moves is the sum of two that stand, one a
/// quarter of a wave behind the other, so an image holds the slope of the surface along
/// its two sides twice: red and green when the loop begins, blue and alpha a quarter of a
/// pass later. The cosine and sine of the time mix the two into every moment between, and
/// the loop closes with no seam. Slopes are held as shares of [`RIPPLE_REACH`] times
/// their spread, from -1 at 0 to 1 at 255.
pub(crate) fn ripple_images() -> Vec<crate::Image> {
    use std::f32::consts::TAU;
    let side = RIPPLE_SIDE as usize;
    // The same numbers each time, from a small generator of our own.
    let mut seed: u32 = 0x9e37_79b9;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    (0..RIPPLE_LAYERS)
        .map(|_| {
            let mut slopes = vec![[0.0f32; 4]; side * side];
            let mut waves: Vec<(i32, i32)> = Vec::new();
            while waves.len() < 24 {
                let cycles = 6.0 * 2.0f32.powf(next());
                let angle = (next() * 2.0 - 1.0) * RIPPLE_SPREAD;
                let ahead = if next() < 0.5 { 1.0 } else { -1.0 };
                let kx = (cycles * angle.sin()).round() as i32;
                let ky = (cycles * angle.cos() * ahead).round() as i32;
                if waves.contains(&(kx, ky)) {
                    continue;
                }
                waves.push((kx, ky));
                let k = ((kx * kx + ky * ky) as f32).sqrt();
                let lean = [kx as f32 / k, ky as f32 / k];
                // The phase splits into a part along x and a part along y, so a pixel
                // needs only products of what the two tables hold.
                let along = |k: i32, offset: f32| -> Vec<(f32, f32)> {
                    (0..side)
                        .map(|i| (TAU * k as f32 * i as f32 / side as f32 + offset).sin_cos())
                        .collect()
                };
                let (xs, ys) = (along(kx, next() * TAU), along(ky, 0.0));
                for (row, &(sin_b, cos_b)) in slopes.chunks_mut(side).zip(&ys) {
                    for (slope, &(sin_a, cos_a)) in row.iter_mut().zip(&xs) {
                        let sin = sin_a * cos_b + cos_a * sin_b;
                        let cos = cos_a * cos_b - sin_a * sin_b;
                        slope[0] += lean[0] * cos;
                        slope[1] += lean[1] * cos;
                        slope[2] += lean[0] * sin;
                        slope[3] += lean[1] * sin;
                    }
                }
            }
            let sum: f32 = slopes.iter().flatten().map(|v| v * v).sum();
            let spread = (sum / (slopes.len() * 4) as f32).sqrt();
            crate::Image::from_fn(RIPPLE_SIDE, RIPPLE_SIDE, |x, y| {
                slopes[y as usize * side + x as usize].map(|v| {
                    let share = v / (spread * RIPPLE_REACH);
                    ((share * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8
                })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ripples_tile_and_lean_every_way() {
        let images = ripple_images();
        assert_eq!(images.len(), RIPPLE_LAYERS as usize);
        let side = RIPPLE_SIDE;
        for image in &images {
            // Across each edge the slope changes no more than between two pixels inside.
            let step = |a: [u8; 4], b: [u8; 4]| (i32::from(a[0]) - i32::from(b[0])).abs();
            let inside = (0..side - 1)
                .flat_map(|x| (0..side).map(move |y| (x, y)))
                .map(|(x, y)| step(image.pixel(x, y), image.pixel(x + 1, y)))
                .max()
                .unwrap();
            let across = (0..side)
                .map(|y| step(image.pixel(side - 1, y), image.pixel(0, y)))
                .max()
                .unwrap();
            assert!(across <= inside + 1, "{across} > {inside}");
            // Slopes run both ways about evenly, as far one way as the other.
            let pixels = f64::from(side * side);
            for channel in 0..4 {
                let values = || {
                    image
                        .rgba()
                        .chunks(4)
                        .map(|p| f64::from(p[channel]) - 127.5)
                };
                assert!((values().sum::<f64>() / pixels).abs() < 2.0);
                let spread = (values().map(|v| v * v).sum::<f64>() / pixels).sqrt();
                assert!((15.0..44.0).contains(&spread), "{spread}");
            }
        }
    }

    #[test]
    fn the_swell_is_as_tall_and_as_long_as_studios() {
        // Studio, on a white wall in the water: how high the crests rose above the still
        // level and how far apart they were.
        for (size, rise, length) in [
            (0.05, 0.03, 19.1),
            (0.15, 0.15, 33.2),
            (0.25, 0.41, 42.8),
            (0.5, 0.87, 60.5),
            (0.75, 1.16, 74.1),
            (1.0, 1.47, 85.6),
        ] {
            let waves = Waves::new(size, 0.0);
            assert!((waves.rise - rise).abs() < 1e-3, "{size}: {}", waves.rise);
            assert!((1.0 / waves.crests - length).abs() < 0.1, "{size}");
            let top = (0..2000)
                .map(|i| waves.height(i as f32 * 0.1))
                .fold(0.0, f32::max);
            assert!((top - rise).abs() < 0.01, "{size}: {top}");
        }
        assert_eq!(Waves::new(0.0, 12.0).height(3.0), 0.0);
    }

    #[test]
    fn the_swell_runs_along_minus_x_at_the_wave_speed() {
        for speed in [2.0, 10.0, 50.0, 100.0] {
            let mut clock = WaveClock::default();
            clock.advance(5.0, speed);
            let before = Waves::new(1.0, clock.advance(5.1, speed));
            let after = Waves::new(1.0, clock.advance(5.6, speed));
            for x in [0.0, 17.0, 40.0, 300.0] {
                let there = before.height(x);
                let here = after.height(x - speed * 0.5);
                assert!((here - there).abs() < 1e-3, "{speed}, {x}: {here} {there}");
            }
        }
    }

    #[test]
    fn the_ripples_play_once_in_20_studs_of_the_swells_run() {
        // Studio: every 2 seconds at WaterWaveSpeed 10, every 0.4 at 50.
        let mut clock = WaveClock::default();
        clock.advance(0.0, 10.0);
        clock.advance(1.0, 10.0);
        assert!((Waves::new(0.15, clock.advance(1.5, 10.0)).ripple - 0.75).abs() < 1e-6);
        clock.advance(2.0, 10.0);
        assert!((Waves::new(0.15, clock.advance(2.2, 50.0)).ripple - 0.5).abs() < 1e-6);
    }

    #[test]
    fn a_wave_speed_of_0_holds_the_waves_still_where_they_are() {
        let mut clock = WaveClock::default();
        for frame in 0..100 {
            clock.advance(frame as f64 / 30.0, 10.0);
        }
        let held = clock.advance(100.0 / 30.0, 0.0);
        assert!(held > 30.0, "the swell had moved before it was held");
        for frame in 101..200 {
            assert_eq!(clock.advance(frame as f64 / 30.0, 0.0), held);
        }
        // Started again, they go on from where they stood.
        let next = clock.advance(200.0 / 30.0, 10.0);
        assert!(next > held && next - held < 0.4);
        // Time that goes back or leaps ahead does not move them.
        assert_eq!(clock.advance(1.0, 10.0), next);
        assert_eq!(clock.advance(50.0, 10.0), next);
    }

    #[test]
    fn the_shader_reads_the_ripples_as_the_renderer_makes_them() {
        let shader = include_str!("terrain.wgsl");
        assert!(shader.contains(&format!("const RIPPLE_LAYERS: i32 = {RIPPLE_LAYERS};")));
        assert!(shader.contains(&format!("const RIPPLE_REACH: f32 = {RIPPLE_REACH:?};")));
    }
}
