//! How a sound heard from a place fades with how far away it is.

/// How loud `mode`, by its number in `Enum.RollOffMode`, leaves a sound `distance` studs
/// away that fades between two distances. `steeper` is how much faster than the distance
/// alone says it does.
pub fn rolled_off(mode: u32, distance: f32, [least, most]: [f32; 2], steeper: f32) -> f32 {
    if distance <= least {
        return 1.0;
    }
    if distance >= most {
        return 0.0;
    }
    let as_far = least + (distance - least) * steeper.max(0.0);
    let inverse = least / as_far;
    let linear = ((most - as_far) / (most - least)).clamp(0.0, 1.0);
    match mode {
        1 => linear,
        2 => linear * linear,
        3 => inverse.min(linear * linear),
        _ => inverse,
    }
}

/// How wide a sound so many studs away is, in degrees to each side: 180 is all round.
pub fn spread(distance: f32) -> f32 {
    if distance <= 0.0 {
        180.0
    } else {
        2.0 * (1.0 / distance).atan().to_degrees()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_fades_as_the_reference_has_it() {
        let at = |mode, distance| rolled_off(mode, distance, [10.0, 110.0], 1.0);
        for mode in 0..4 {
            assert_eq!([at(mode, 5.0), at(mode, 110.0)], [1.0, 0.0]);
        }
        assert_eq!(at(0, 40.0), 0.25);
        assert_eq!(at(1, 60.0), 0.5);
        assert_eq!(at(2, 60.0), 0.25);
        assert!((at(3, 100.0) - 0.01).abs() < 1e-6);
        assert_eq!(rolled_off(0, 20.0, [10.0, 110.0], 3.0), 0.25);
        assert_eq!(spread(0.0), 180.0);
    }
}
