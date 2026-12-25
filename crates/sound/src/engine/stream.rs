//! A short stretch of sound in however many channels.

use crate::layout::{Layout, Speaker};

/// How many frames the engine works out at a time.
pub(super) const BLOCK: usize = 128;

pub(super) type Channel = [f32; BLOCK];

#[derive(Clone, Default)]
pub(super) struct Stream {
    pub(super) layout: Layout,
    /// Its channels, in the layout's order; none while it is silent.
    channels: Vec<Channel>,
}

impl Stream {
    pub(super) fn is_silent(&self) -> bool {
        self.channels.is_empty()
    }

    pub(super) fn silence(&mut self, layout: Layout) {
        self.layout = layout;
        self.channels.clear();
    }

    pub(super) fn channels(&self) -> &[Channel] {
        &self.channels
    }

    /// Its channels, there to be written to even if it was silent.
    pub(super) fn channels_mut(&mut self) -> &mut [Channel] {
        self.channels.resize(self.layout.channels(), [0.0; BLOCK]);
        &mut self.channels
    }

    pub(super) fn channel(&self, speaker: Speaker) -> Option<&Channel> {
        self.channels.get(self.layout.index(speaker)?)
    }

    /// Makes room for at least the channels of `layout`.
    pub(super) fn widen(&mut self, layout: Layout) {
        if layout <= self.layout {
            return;
        }
        if self.is_silent() {
            self.layout = layout;
            return;
        }
        let was = std::mem::take(self);
        self.layout = layout;
        self.add(&was);
    }

    /// Adds one channel, heard from a speaker.
    pub(super) fn add_channel(&mut self, speaker: Speaker, of: &Channel) {
        let layout = self.layout;
        let channels = self.channels_mut();
        Layout::heard(layout, speaker, &mut |index, by| {
            for (out, x) in channels[index].iter_mut().zip(of) {
                *out += x * by;
            }
        });
    }

    /// Adds another stream, folded into the channels this one has.
    pub(super) fn add(&mut self, other: &Stream) {
        for (speaker, channel) in other.layout.speakers().iter().zip(&other.channels) {
            self.add_channel(*speaker, channel);
        }
    }

    /// It in one channel, as loud as the mean of its own.
    pub(super) fn mean(&self) -> Channel {
        let mut out = [0.0; BLOCK];
        for channel in &self.channels {
            for (out, x) in out.iter_mut().zip(channel) {
                *out += x;
            }
        }
        let by = 1.0 / self.channels.len().max(1) as f32;
        out.map(|x| x * by)
    }

    /// The loudest sample, and the mean of the squares of all of them.
    pub(super) fn level(&self) -> (f32, f32) {
        let (mut peak, mut power) = (0.0f32, 0.0);
        for x in self.channels.iter().flatten() {
            peak = peak.max(x.abs());
            power += x * x;
        }
        (peak, power / (BLOCK * self.channels.len().max(1)) as f32)
    }
}
