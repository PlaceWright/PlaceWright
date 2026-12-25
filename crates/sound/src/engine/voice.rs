//! A clip that plays: where in it the engine is, and what it gives.

use super::stream::{Stream, BLOCK};
use crate::layout::Layout;
use crate::mix::Voice;
use crate::Clip;

#[derive(Default)]
pub(super) struct Playing {
    /// The cue it last went by. None until it has begun.
    cue: Option<u64>,
    /// The frames of the clip it is past.
    at: f64,
    done: bool,
    /// How loud it was when the last stretch ended.
    volume: Option<f32>,
}

/// Between two samples, by the two beside them as well.
fn curve([before, from, to, after]: [f32; 4], along: f32) -> f32 {
    let slope = 0.5 * (to - before);
    let bend = before - 2.5 * from + 2.0 * to - 0.5 * after;
    let turn = 0.5 * (after - before) + 1.5 * (from - to);
    ((turn * along + bend) * along + slope) * along + from
}

impl Playing {
    /// Whether it is to jump to another place while it is heard.
    pub(super) fn jumps(&self, voice: &Voice) -> bool {
        self.cue.is_some_and(|cue| cue != voice.cue) && !self.done
    }

    /// The next stretch of it, at the volume it has. Gives how loud it is without that:
    /// the mean of the squares. `time` is the mixer's.
    pub(super) fn run(
        &mut self,
        voice: &Voice,
        clip: Option<&Clip>,
        (time, rate): (f64, f64),
        out: &mut Stream,
    ) -> f32 {
        // One whose clip has not come waits for it.
        let Some(clip) = clip else {
            return 0.0;
        };
        let own = f64::from(clip.rate.max(1));
        if self.cue != Some(voice.cue) {
            self.cue = Some(voice.cue);
            self.at = (voice.from * own).max(0.0);
            self.done = false;
        }
        let until = |when: Option<f64>, or: usize| {
            when.map_or(or, |when| {
                ((when - time) * rate - 1e-3)
                    .ceil()
                    .clamp(0.0, BLOCK as f64) as usize
            })
        };
        let (first, last) = (until(voice.starts, 0), until(voice.stops, BLOCK));
        if self.done || first >= last || clip.frames() == 0 {
            return 0.0;
        }
        let whole = clip.frames() as f64;
        let (mut low, mut high) = (
            (voice.round[0] * own).clamp(0.0, whole),
            (voice.round[1] * own).clamp(0.0, whole),
        );
        if high - low < 1.0 {
            (low, high) = (0.0, whole);
        }
        let end = if voice.looped {
            high
        } else {
            (voice.end * own).clamp(0.0, whole)
        };
        let step = voice.speed.max(0.0) * own / rate;
        let channels = usize::from(clip.channels.max(1));
        let layout = Layout::of_channels(clip.channels);
        out.silence(layout);
        let kept = layout.channels().min(channels);
        let sample = |frame: i64, channel: usize| {
            let frame = if voice.looped && frame as f64 >= high {
                frame - (high - low) as i64
            } else {
                frame
            };
            usize::try_from(frame)
                .ok()
                .and_then(|frame| clip.samples.get(frame * channels + channel))
                .copied()
                .unwrap_or(0.0)
        };
        for frame in first..last {
            if self.at >= end {
                if !voice.looped {
                    self.done = true;
                    break;
                }
                self.at = low + (self.at - high) % (high - low);
            }
            let whole = self.at.floor();
            let along = (self.at - whole) as f32;
            let near = whole as i64;
            for (channel, to) in out.channels_mut().iter_mut().take(kept).enumerate() {
                to[frame] = if along == 0.0 {
                    sample(near, channel)
                } else {
                    let four = [-1, 0, 1, 2].map(|by| sample(near + by, channel));
                    curve(four, along)
                };
            }
            self.at += step;
        }
        let loud = out.level().1;
        let from = self.volume.unwrap_or(voice.volume);
        self.volume = Some(voice.volume);
        super::ramp(out, from, voice.volume);
        loud
    }
}
