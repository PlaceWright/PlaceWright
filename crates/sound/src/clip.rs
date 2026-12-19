//! A sound held as samples.

/// A sound: `channels` channels of samples from -1 to 1, interleaved, `rate` frames
/// a second. A frame is one sample of each channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl Clip {
    /// A clip of one channel.
    pub fn mono(rate: u32, samples: Vec<f32>) -> Clip {
        Clip {
            rate,
            channels: 1,
            samples,
        }
    }

    /// How many frames it holds.
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    /// How long it lasts, in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate.max(1))
    }

    /// The sample of `channel` in frame `frame`, or silence past the end.
    pub fn sample(&self, frame: usize, channel: u16) -> f32 {
        let channels = usize::from(self.channels.max(1));
        let channel = usize::from(channel).min(channels - 1);
        self.samples
            .get(frame * channels + channel)
            .copied()
            .unwrap_or(0.0)
    }

    /// The clip as a WAV file of 16-bit samples.
    pub fn to_wav(&self) -> Vec<u8> {
        let channels = self.channels.max(1);
        let data = self.samples.len() as u32 * 2;
        let mut out = Vec::with_capacity(44 + data as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        // PCM.
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&(self.rate * 2 * u32::from(channels)).to_le_bytes());
        out.extend_from_slice(&(2 * channels).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        for sample in &self.samples {
            let level = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
            out.extend_from_slice(&level.to_le_bytes());
        }
        out
    }
}
