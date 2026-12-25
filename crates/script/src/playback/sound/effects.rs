//! What each effect of the tree is to the output: a `SoundEffect` in a `Sound` or a
//! `SoundGroup`, an audio instance between two wires, and the reverb of the place.

use placewright_core::{DataModel, InstanceId};
use placewright_sound::mix::{Effect, Reverb, Shape, Window};

use super::is;

/// The furthest behind a copy falls at a `Depth` of 1, in seconds: a chorus's, a
/// flanger's, and an older flanger's.
const CHORUS: f32 = 0.1;
const FLANGER: f32 = 0.01;
const OLD_FLANGER: f32 = 0.04;
/// Not heard at all, in decibels.
const SILENT: f32 = -80.0;

const LEVEL: [f32; 2] = [SILENT, 10.0];
const SHARE: [f32; 2] = [0.0, 1.0];

/// The older effects, in the order those of no priority are gone through.
const ORDER: [&str; 9] = [
    "CompressorSoundEffect",
    "DistortionSoundEffect",
    "EqualizerSoundEffect",
    "PitchShiftSoundEffect",
    "FlangeSoundEffect",
    "ChorusSoundEffect",
    "TremoloSoundEffect",
    "EchoSoundEffect",
    "ReverbSoundEffect",
];

/// What a `SoundEffect` does, held to the range of each of its numbers.
fn older(model: &DataModel, id: InstanceId) -> Option<Effect> {
    let read = model.read(id);
    let number = |name: &str, [least, most]: [f32; 2]| read.number(name, least).clamp(least, most);
    let class = model.class_name(id).ok()?;
    Some(match &*class {
        "ChorusSoundEffect" => Effect::Chorus {
            longest: number("Depth", SHARE) * CHORUS,
            mix: number("Mix", SHARE),
            rate: number("Rate", [0.0, 20.0]),
        },
        "CompressorSoundEffect" => Effect::Compressor {
            threshold: number("Threshold", [SILENT, 0.0]),
            ratio: number("Ratio", [1.0, 50.0]),
            attack: number("Attack", [0.001, 1.0]),
            release: number("Release", [0.001, 5.0]),
            makeup: number("GainMakeup", [-30.0, 30.0]),
        },
        "DistortionSoundEffect" => Effect::Distortion {
            level: number("Level", SHARE),
        },
        "EchoSoundEffect" => {
            let feedback = number("Feedback", SHARE);
            Effect::Echo {
                delay: number("Delay", [0.01, 5.0]),
                feedback,
                dry: number("DryLevel", LEVEL),
                // Without feedback the echo is not heard.
                wet: if feedback > 0.0 {
                    number("WetLevel", LEVEL)
                } else {
                    SILENT
                },
                ramp: 0.0,
            }
        }
        "EqualizerSoundEffect" => Effect::Equalizer {
            low: number("LowGain", LEVEL),
            mid: number("MidGain", LEVEL),
            high: number("HighGain", LEVEL),
            between: [400.0, 4000.0],
        },
        "FlangeSoundEffect" => Effect::Flanger {
            longest: number("Depth", [0.01, 1.0]) * OLD_FLANGER,
            mix: number("Mix", SHARE),
            rate: number("Rate", [0.0, 20.0]),
        },
        "PitchShiftSoundEffect" => Effect::Pitch {
            factor: number("Octave", [0.5, 2.0]),
            window: Window::Medium,
        },
        "ReverbSoundEffect" => Effect::Reverb(Reverb {
            decay: number("DecayTime", [0.1, 20.0]),
            density: number("Density", SHARE),
            diffusion: number("Diffusion", SHARE),
            dry: number("DryLevel", LEVEL),
            wet: number("WetLevel", LEVEL),
            ..Reverb::default()
        }),
        "TremoloSoundEffect" => Effect::Tremolo {
            frequency: number("Frequency", [0.1, 20.0]),
            depth: number("Depth", SHARE),
            duty: number("Duty", SHARE),
            shape: 0.0,
            skew: 0.0,
            square: 0.0,
        },
        _ => return None,
    })
}

/// The effects a `Sound` or a `SoundGroup` goes through, in order: those of a higher
/// priority first.
pub(super) fn chain(model: &DataModel, of: InstanceId) -> Vec<(InstanceId, Effect)> {
    let mut found = Vec::new();
    for id in model.children(of).unwrap_or_default() {
        if !is(model, id, "SoundEffect") || !model.read(id).flag("Enabled", true) {
            continue;
        }
        let Some(effect) = older(model, id) else {
            continue;
        };
        let class = model.class_name(id).unwrap_or_default();
        let place = ORDER.iter().position(|name| *name == &*class);
        let priority = model.read(id).whole("Priority", 0);
        found.push((-priority, place, id, effect));
    }
    found.sort_by_key(|(priority, place, ..)| (*priority, *place));
    found
        .into_iter()
        .map(|(_, _, id, effect)| (id, effect))
        .collect()
}

/// What an audio instance does to what is wired through it; none for one that is no
/// effect.
pub(super) fn wired(model: &DataModel, id: InstanceId) -> Option<Effect> {
    let read = model.read(id);
    let number = |name: &str| read.number(name, 0.0);
    let window = || Window::numbered(read.item("WindowSize", 1));
    let class = model.class_name(id).ok()?;
    Some(match &*class {
        "AudioChorus" => Effect::Chorus {
            longest: number("Depth") * CHORUS,
            mix: number("Mix"),
            rate: number("Rate"),
        },
        "AudioCompressor" => Effect::Compressor {
            threshold: number("Threshold"),
            ratio: number("Ratio"),
            attack: number("Attack"),
            release: number("Release"),
            makeup: number("MakeupGain"),
        },
        "AudioDistortion" => Effect::Distortion {
            level: number("Level"),
        },
        "AudioEcho" => Effect::Echo {
            delay: number("DelayTime"),
            feedback: number("Feedback"),
            dry: number("DryLevel"),
            wet: number("WetLevel"),
            ramp: number("RampTime"),
        },
        "AudioEqualizer" => Effect::Equalizer {
            low: number("LowGain"),
            mid: number("MidGain"),
            high: number("HighGain"),
            between: read.range("MidRange", [400.0, 4000.0]),
        },
        "AudioFilter" => Effect::Filter {
            shape: Shape::numbered(read.item("FilterType", 0)),
            frequency: number("Frequency"),
            gain: number("Gain"),
            q: number("Q"),
        },
        "AudioFlanger" => Effect::Flanger {
            longest: number("Depth") * FLANGER,
            mix: number("Mix"),
            rate: number("Rate"),
        },
        "AudioGate" => {
            let [closes, opens] = read.range("Threshold", [-36.0, -24.0]);
            Effect::Gate {
                closes,
                opens,
                attack: number("Attack"),
                release: number("Release"),
            }
        }
        "AudioLimiter" => Effect::Limiter {
            most: number("MaxLevel"),
            release: number("Release"),
        },
        "AudioPitchShifter" => Effect::Pitch {
            factor: number("Pitch"),
            window: window(),
        },
        "AudioReverb" => Effect::Reverb(Reverb {
            decay: number("DecayTime"),
            early: number("EarlyDelayTime"),
            late: number("LateDelayTime"),
            decay_ratio: number("DecayRatio"),
            reference: number("ReferenceFrequency"),
            diffusion: number("Diffusion"),
            density: number("Density"),
            low_shelf: number("LowShelfFrequency"),
            low_gain: number("LowShelfGain"),
            high_cut: number("HighCutFrequency"),
            dry: number("DryLevel"),
            wet: number("WetLevel"),
        }),
        "AudioTremolo" => Effect::Tremolo {
            frequency: number("Frequency"),
            depth: number("Depth"),
            duty: number("Duty"),
            shape: number("Shape"),
            skew: number("Skew"),
            square: number("Square"),
        },
        _ => return None,
    })
}

/// The reverbs of `Enum.ReverbType` after `NoReverb`, in its order, by the numbers FMOD's
/// reference gives for its presets of these names: how long the decay is, the early and
/// the late delay, all in milliseconds; how much sooner the highs decay, the diffusion and
/// the density, in hundredths; the frequency the highs are cut at; and how loud it is.
const PLACES: [[f32; 8]; 23] = [
    [1500.0, 7.0, 11.0, 83.0, 100.0, 100.0, 14_500.0, -8.0],
    [170.0, 1.0, 2.0, 10.0, 100.0, 100.0, 160.0, -7.8],
    [400.0, 2.0, 3.0, 83.0, 100.0, 100.0, 6050.0, -9.4],
    [1500.0, 7.0, 11.0, 54.0, 100.0, 60.0, 2900.0, 0.5],
    [500.0, 3.0, 4.0, 10.0, 100.0, 100.0, 160.0, -19.0],
    [2300.0, 12.0, 17.0, 64.0, 100.0, 100.0, 7800.0, -8.5],
    [4300.0, 20.0, 30.0, 59.0, 100.0, 100.0, 5850.0, -11.7],
    [3900.0, 20.0, 29.0, 70.0, 100.0, 100.0, 5650.0, -9.8],
    [2900.0, 15.0, 22.0, 100.0, 100.0, 100.0, 20_000.0, -11.3],
    [7200.0, 20.0, 30.0, 33.0, 100.0, 100.0, 4500.0, -9.6],
    [10_000.0, 20.0, 30.0, 23.0, 100.0, 100.0, 3400.0, -7.4],
    [300.0, 2.0, 30.0, 10.0, 100.0, 100.0, 500.0, -24.0],
    [1500.0, 7.0, 11.0, 59.0, 100.0, 100.0, 7800.0, -5.5],
    [270.0, 13.0, 20.0, 79.0, 100.0, 100.0, 9000.0, -6.0],
    [1500.0, 7.0, 11.0, 86.0, 100.0, 100.0, 8300.0, -9.8],
    [1500.0, 162.0, 88.0, 54.0, 79.0, 100.0, 760.0, -12.3],
    [1500.0, 7.0, 11.0, 67.0, 50.0, 100.0, 4050.0, -26.0],
    [1500.0, 300.0, 100.0, 21.0, 27.0, 100.0, 1220.0, -24.0],
    [1500.0, 61.0, 25.0, 83.0, 100.0, 100.0, 3400.0, -5.0],
    [1500.0, 179.0, 100.0, 50.0, 21.0, 100.0, 1670.0, -28.0],
    [1700.0, 8.0, 12.0, 100.0, 100.0, 100.0, 20_000.0, -19.5],
    [2800.0, 14.0, 21.0, 14.0, 80.0, 60.0, 3400.0, 1.2],
    [1500.0, 7.0, 11.0, 10.0, 100.0, 100.0, 500.0, 7.0],
];

/// The reverb every `Sound` is heard with, if the place has one.
pub(super) fn ambient(model: &DataModel) -> Option<Effect> {
    let service = model.service(super::SERVICE)?;
    let number = model.read(service).item("AmbientReverb", 0) as usize;
    let &[decay, early, late, ratio, diffusion, density, high_cut, wet] =
        PLACES.get(number.checked_sub(1)?)?;
    Some(Effect::Reverb(Reverb {
        decay: decay / 1000.0,
        early: early / 1000.0,
        late: late / 1000.0,
        decay_ratio: ratio / 100.0,
        diffusion: diffusion / 100.0,
        density: density / 100.0,
        high_cut,
        wet,
        dry: 0.0,
        ..Reverb::default()
    }))
}
