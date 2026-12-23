//! The animation tracks of a character, between the `Animator` that plays them and the
//! messages that tell the other side of them. A client reports its own character's and
//! the server mirrors them; the server then does the same for every other client.

use placewright_classdata::wire::{decode_other, encode_other};
use placewright_replication::{TrackReport, WireValue};
use placewright_script::{Priority, TrackMirror};

/// What a track is doing, as the other side is told it.
pub fn report(track: &TrackMirror) -> TrackReport {
    TrackReport {
        key: track.key,
        animation: track.animation.clone(),
        playing: track.playing,
        looped: track.looped,
        // Its place among the priorities, lowest first.
        priority: Priority::ALL
            .iter()
            .position(|p| *p == track.priority)
            .unwrap_or_default() as u8,
        time: track.time as f32,
        speed: track.speed as f32,
        weight: track.weight as f32,
        target: track.target as f32,
        fade_rate: track.fade_rate as f32,
        parameters: {
            let all = track.parameters.iter();
            // One that cannot cross is one no graph reads.
            let told = all.filter_map(|(name, value)| {
                let value = WireValue::from_value(value, |_| None, Some(encode_other))?;
                Some((name.clone(), value))
            });
            told.collect()
        },
    }
}

/// A track the other side said plays on a character, as this side's `Animator` plays
/// it. A priority there is none of is the default one.
pub fn mirror(track: &TrackReport) -> TrackMirror {
    TrackMirror {
        key: track.key,
        animation: track.animation.clone(),
        playing: track.playing,
        looped: track.looped,
        priority: Priority::ALL
            .get(usize::from(track.priority))
            .copied()
            .unwrap_or_default(),
        time: f64::from(track.time),
        speed: f64::from(track.speed),
        weight: f64::from(track.weight),
        target: f64::from(track.target),
        fade_rate: f64::from(track.fade_rate),
        parameters: {
            let all = track.parameters.iter().cloned();
            let read = all.filter_map(|(name, value)| {
                Some((name, value.into_value(|_| None, Some(decode_other))?))
            });
            read.collect()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_reads_back_and_an_unknown_priority_is_the_default() {
        for (number, priority) in Priority::ALL.into_iter().enumerate() {
            let told = TrackReport {
                key: 7,
                animation: "rbxassetid://1".into(),
                playing: true,
                looped: true,
                priority: number as u8,
                time: 0.5,
                speed: 2.0,
                weight: 0.25,
                target: 1.0,
                fade_rate: 4.0,
                parameters: vec![(
                    "Speed".into(),
                    WireValue::Plain(placewright_core::Value::Number(2.5)),
                )],
            };
            let track = mirror(&told);
            assert_eq!(track.priority, priority);
            assert_eq!(report(&track), told);
            let unknown = TrackReport {
                priority: u8::MAX,
                ..told
            };
            assert_eq!(mirror(&unknown).priority, Priority::default());
        }
    }
}
