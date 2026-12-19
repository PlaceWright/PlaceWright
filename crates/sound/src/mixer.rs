//! Mixing voices into one stream of samples, for an output that is handed a buffer
//! to fill, as an audio device is.

use std::sync::Arc;

use crate::{Clip, Output, Settings, VoiceId};

/// The most any one sample of the mix may be, either way.
const LIMIT: f32 = 1.0;

struct Voice {
    id: VoiceId,
    clip: Arc<Clip>,
    settings: Settings,
    /// Where it is in the clip, in the clip's frames.
    at: f64,
}

/// Every voice that plays, mixed at one rate into one number of channels.
pub struct Mixer {
    rate: u32,
    channels: u16,
    voices: Vec<Voice>,
}

impl Mixer {
    /// A mixer for a stream of `rate` frames a second of `channels` channels.
    pub fn new(rate: u32, channels: u16) -> Mixer {
        Mixer {
            rate: rate.max(1),
            channels: channels.max(1),
            voices: Vec::new(),
        }
    }

    /// How many voices play.
    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    /// Fills `out`, interleaved frames of the mixer's channels, with the next of the
    /// mix, and lets that much time pass for every voice. A voice that is not looped
    /// is gone once it has played to its end.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let channels = usize::from(self.channels);
        for voice in &mut self.voices {
            let clip = &voice.clip;
            let frames = clip.frames() as f64;
            if frames == 0.0 {
                voice.at = f64::INFINITY;
                continue;
            }
            let step = f64::from(clip.rate) / f64::from(self.rate)
                * f64::from(voice.settings.speed.max(0.0));
            let volume = voice.settings.volume.max(0.0);
            for frame in out.chunks_exact_mut(channels) {
                if voice.at >= frames {
                    if voice.settings.looped && step > 0.0 {
                        voice.at %= frames;
                    } else {
                        break;
                    }
                }
                let whole = voice.at.floor();
                let part = (voice.at - whole) as f32;
                let index = whole as usize;
                // The frame after the last is the first again for a loop.
                let next = if index + 1 >= clip.frames() && voice.settings.looped {
                    0
                } else {
                    index + 1
                };
                for (channel, sample) in frame.iter_mut().enumerate() {
                    let value = |at: usize| match (clip.channels, self.channels) {
                        (1, _) => clip.sample(at, 0),
                        // More channels than the output has: their average.
                        (from, 1) => {
                            (0..from).map(|c| clip.sample(at, c)).sum::<f32>() / f32::from(from)
                        }
                        _ => clip.sample(at, channel as u16),
                    };
                    let here = value(index);
                    let there = value(next);
                    *sample += (here + (there - here) * part) * volume;
                }
                voice.at += step;
            }
        }
        for sample in out.iter_mut() {
            *sample = sample.clamp(-LIMIT, LIMIT);
        }
        self.voices.retain(|voice| {
            voice.settings.looped && voice.at.is_finite() || voice.at < voice.clip.frames() as f64
        });
    }
}

impl Output for Mixer {
    fn play(&mut self, voice: VoiceId, _: &str, clip: Arc<Clip>, settings: Settings, from: f64) {
        self.voices.retain(|playing| playing.id != voice);
        let at = (from.max(0.0) * f64::from(clip.rate)).min(clip.frames() as f64);
        self.voices.push(Voice {
            id: voice,
            clip,
            settings,
            at,
        });
    }

    fn set(&mut self, voice: VoiceId, settings: Settings) {
        for playing in &mut self.voices {
            if playing.id == voice {
                playing.settings = settings;
            }
        }
    }

    fn stop(&mut self, voice: VoiceId) {
        self.voices.retain(|playing| playing.id != voice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(samples: &[f32]) -> Arc<Clip> {
        Arc::new(Clip::mono(4, samples.to_vec()))
    }

    #[test]
    fn a_voice_plays_once_at_its_volume_and_is_gone() {
        let mut mixer = Mixer::new(4, 1);
        let settings = Settings {
            volume: 0.5,
            ..Settings::default()
        };
        mixer.play(VoiceId(1), "a", clip(&[1.0, 0.5, -1.0]), settings, 0.0);
        let mut out = [9.0; 5];
        mixer.fill(&mut out);
        assert_eq!(out, [0.5, 0.25, -0.5, 0.0, 0.0]);
        assert_eq!(mixer.voices(), 0);
    }

    #[test]
    fn a_loop_goes_round_and_voices_add_up_to_the_limit() {
        let mut mixer = Mixer::new(4, 2);
        let looped = Settings {
            looped: true,
            ..Settings::default()
        };
        mixer.play(VoiceId(1), "a", clip(&[0.75, 0.25]), looped, 0.0);
        mixer.play(VoiceId(2), "b", clip(&[0.5]), Settings::default(), 0.0);
        let mut out = [0.0; 8];
        mixer.fill(&mut out);
        // One channel is heard in both; the two voices add, held to the limit.
        assert_eq!(out, [1.0, 1.0, 0.25, 0.25, 0.75, 0.75, 0.25, 0.25]);
        assert_eq!(mixer.voices(), 1);
        mixer.stop(VoiceId(1));
        assert_eq!(mixer.voices(), 0);
    }

    #[test]
    fn speed_and_rate_step_through_the_clip_between_its_samples() {
        // A clip at twice the mixer's rate, played at half speed: one frame a frame.
        let mut mixer = Mixer::new(2, 1);
        let slow = Settings {
            speed: 0.25,
            ..Settings::default()
        };
        mixer.play(VoiceId(1), "a", clip(&[0.0, 1.0]), slow, 0.0);
        let mut out = [0.0; 2];
        mixer.fill(&mut out);
        assert_eq!(out, [0.0, 0.5]);
        // Started part way in.
        mixer.play(
            VoiceId(2),
            "b",
            clip(&[0.0, 0.0, 1.0]),
            Settings::default(),
            0.5,
        );
        mixer.stop(VoiceId(1));
        let mut out = [0.0; 1];
        mixer.fill(&mut out);
        assert_eq!(out, [1.0]);
    }
}
