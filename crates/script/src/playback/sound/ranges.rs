//! How far each number of a sound may be set. A `SoundEffect` keeps what it is given, and
//! is held to its range as it is heard; the rest are held to theirs as they are set.

use placewright_core::value::NumberRange;
use placewright_core::{DataModel, InstanceId, Value};

use super::is;

const LEVEL: [f64; 2] = [-80.0, 10.0];
const SHARE: [f64; 2] = [0.0, 1.0];
const ANY: f64 = f64::INFINITY;

/// The class, the property, and the least and the most it holds.
const RANGES: [(&str, &str, [f64; 2]); 62] = [
    ("Sound", "PlaybackSpeed", [0.0, 20.0]),
    ("Sound", "RollOffMaxDistance", [0.0, ANY]),
    ("Sound", "RollOffMinDistance", [0.0, ANY]),
    ("Sound", "Volume", [0.0, 10.0]),
    ("SoundGroup", "Volume", [0.0, 10.0]),
    ("AudioPlayer", "PlaybackSpeed", [0.0, 20.0]),
    ("AudioPlayer", "Volume", [0.0, 10.0]),
    ("AudioTextToSpeech", "Pitch", [-12.0, 12.0]),
    ("AudioTextToSpeech", "PlaybackSpeed", [0.0, 20.0]),
    ("AudioTextToSpeech", "Speed", [0.5, 2.0]),
    ("AudioTextToSpeech", "Volume", [0.0, 3.0]),
    ("AudioDeviceInput", "Volume", [0.0, 3.0]),
    ("AudioChorus", "Depth", SHARE),
    ("AudioChorus", "Mix", SHARE),
    ("AudioChorus", "Rate", [0.0, 20.0]),
    ("AudioCompressor", "Attack", [0.0001, 0.5]),
    ("AudioCompressor", "MakeupGain", [-30.0, 30.0]),
    ("AudioCompressor", "Ratio", [1.0, 50.0]),
    ("AudioCompressor", "Release", [0.01, 5.0]),
    ("AudioCompressor", "Threshold", [-60.0, 0.0]),
    ("AudioDistortion", "Level", SHARE),
    ("AudioEcho", "DelayTime", [0.001, 5.0]),
    ("AudioEcho", "DryLevel", LEVEL),
    ("AudioEcho", "Feedback", SHARE),
    ("AudioEcho", "RampTime", [0.0, 60_000.0]),
    ("AudioEcho", "WetLevel", LEVEL),
    ("AudioEqualizer", "HighGain", LEVEL),
    ("AudioEqualizer", "LowGain", LEVEL),
    ("AudioEqualizer", "MidGain", LEVEL),
    ("AudioEqualizer", "MidRange", [200.0, 20_000.0]),
    ("AudioFader", "Volume", [0.0, 10.0]),
    ("AudioFilter", "Frequency", [20.0, 22_000.0]),
    ("AudioFilter", "Gain", [-30.0, 30.0]),
    ("AudioFilter", "Q", [0.1, 10.0]),
    ("AudioFlanger", "Depth", [0.01, 1.0]),
    ("AudioFlanger", "Mix", SHARE),
    ("AudioFlanger", "Rate", [0.0, 20.0]),
    ("AudioGate", "Attack", [0.001, 5.0]),
    ("AudioGate", "Release", [0.001, 5.0]),
    ("AudioGate", "Threshold", [-80.0, 30.0]),
    ("AudioLimiter", "MaxLevel", [-12.0, 0.0]),
    ("AudioLimiter", "Release", [0.001, 1.0]),
    ("AudioPitchShifter", "Pitch", [0.5, 2.0]),
    ("AudioReverb", "DecayRatio", [0.1, 1.0]),
    ("AudioReverb", "DecayTime", [0.1, 20.0]),
    ("AudioReverb", "Density", [0.1, 1.0]),
    ("AudioReverb", "Diffusion", [0.1, 1.0]),
    ("AudioReverb", "DryLevel", [-80.0, 20.0]),
    ("AudioReverb", "EarlyDelayTime", [0.0, 0.3]),
    ("AudioReverb", "HighCutFrequency", [20.0, 20_000.0]),
    ("AudioReverb", "LateDelayTime", [0.0, 0.1]),
    ("AudioReverb", "LowShelfFrequency", [20.0, 20_000.0]),
    ("AudioReverb", "LowShelfGain", [-36.0, 12.0]),
    ("AudioReverb", "ReferenceFrequency", [20.0, 20_000.0]),
    ("AudioReverb", "WetLevel", [-80.0, 20.0]),
    ("AudioTremolo", "Depth", SHARE),
    ("AudioTremolo", "Duty", SHARE),
    ("AudioTremolo", "Frequency", [0.1, 20.0]),
    ("AudioTremolo", "Shape", SHARE),
    ("AudioTremolo", "Skew", [-1.0, 1.0]),
    ("AudioTremolo", "Square", SHARE),
    ("AudioWindSynthesizer", "Volume", [0.0, 3.0]),
];

/// The value a script's becomes, if it is set beyond the range of its property.
pub(crate) fn constrained(
    model: &DataModel,
    id: InstanceId,
    property: &str,
    value: &Value,
) -> Option<Value> {
    if !matches!(value, Value::Number(_) | Value::NumberRange(_)) {
        return None;
    }
    let (_, _, [least, most]) = RANGES
        .iter()
        .find(|(class, name, _)| *name == property && is(model, id, class))?;
    let held = |number: f64| {
        if number.is_nan() {
            *least
        } else {
            number.clamp(*least, *most)
        }
    };
    Some(match value {
        Value::Number(number) => Value::Number(held(*number)),
        Value::NumberRange(range) => Value::NumberRange(NumberRange {
            min: held(range.min.into()) as f32,
            max: held(range.max.into()) as f32,
        }),
        other => other.clone(),
    })
}
