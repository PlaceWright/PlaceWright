//! Where the sun and the moon stand, by what the `Lighting` service says.

/// The service that holds the time of day.
pub const SERVICE: &str = "Lighting";

/// The phase of the moon, which never changes: what `Lighting:GetMoonPhase` gives.
pub const MOON_PHASE: f64 = 0.75;

/// How far the sun's path is tilted from the equator's sky, in degrees.
const TILT: f64 = 23.5;

/// The direction from the scene towards the sun, at unit length.
///
/// `clock_time` is hours after midnight and `latitude` is `GeographicLatitude`, in
/// degrees. The sun goes round the world's Z axis once a day: it is in +X at 06:00,
/// highest at noon and in -X at 18:00. The latitude leans that circle along Z; at 23.5
/// the sun passes straight overhead. These are the numbers `Lighting:GetSunDirection`
/// gives in Studio.
pub fn sun_direction(clock_time: f64, latitude: f64) -> [f32; 3] {
    let turn = clock_time / 24.0 * std::f64::consts::TAU;
    let lean = (latitude - TILT).to_radians();
    [
        (lean.cos() * turn.sin()) as f32,
        (-lean.cos() * turn.cos()) as f32,
        lean.sin() as f32,
    ]
}

/// The direction from the scene towards the moon: across the day's circle from the
/// sun, as `Lighting:GetMoonDirection` gives it.
pub fn moon_direction(clock_time: f64, latitude: f64) -> [f32; 3] {
    let [x, y, z] = sun_direction(clock_time, latitude);
    [-x, -y, z]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-4)
    }

    /// Each row is a latitude, a clock time and what `Lighting:GetSunDirection` gave
    /// for them in Studio.
    #[test]
    fn the_sun_is_where_studio_has_it() {
        let measured = [
            (0.0, 14.5, [-0.55828, 0.72756, -0.39873]),
            (41.73, 9.0, [0.67161, 0.67161, 0.31284]),
            (90.0, 0.0, [0.0, -0.39875, 0.91706]),
            (-30.0, 18.0, [-0.59485, 0.0, -0.80384]),
        ];
        for (latitude, clock_time, direction) in measured {
            let ours = sun_direction(clock_time, latitude);
            assert!(close(ours, direction), "{latitude} {clock_time}: {ours:?}");
        }
    }

    #[test]
    fn the_sun_is_overhead_at_noon_on_the_tilt() {
        assert!(close(sun_direction(12.0, 23.5), [0.0, 1.0, 0.0]));
        assert!(close(sun_direction(6.0, 23.5), [1.0, 0.0, 0.0]));
    }

    #[test]
    fn the_moon_is_across_the_circle_from_the_sun() {
        let [x, y, z] = sun_direction(14.5, 0.0);
        assert_eq!(moon_direction(14.5, 0.0), [-x, -y, z]);
        assert!(moon_direction(0.0, 0.0)[1] > 0.9);
    }
}
