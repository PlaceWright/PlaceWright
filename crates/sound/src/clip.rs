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

    /// What it looks like from `from` to `to`, in seconds: `samples` numbers from -1 to 1,
    /// each the furthest from 0 of its part, over every channel. None where it has nothing.
    pub fn waveform(&self, from: f64, to: f64, samples: usize) -> Vec<f32> {
        let channels = usize::from(self.channels.max(1));
        let frames = self.frames();
        let at = |seconds: f64| {
            let frame = (seconds * f64::from(self.rate)).max(0.0) as usize;
            frame.min(frames)
        };
        let (start, end) = (at(from), at(to));
        if end <= start {
            return Vec::new();
        }
        let edge = |part: usize| start + (end - start) * part / samples;
        let furthest = |part: usize| {
            let low = edge(part);
            // Where more is asked for than there is, one frame is in several parts.
            let high = edge(part + 1).max(low + 1);
            let part = &self.samples[low * channels..high * channels];
            part.iter().fold(0.0_f32, |most, sample| {
                if sample.abs() > most.abs() {
                    *sample
                } else {
                    most
                }
            })
        };
        (0..samples).map(furthest).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waveform_is_the_furthest_of_each_part() {
        let clip = Clip {
            rate: 4,
            channels: 2,
            samples: vec![0.0, 0.1, -0.5, 0.2, 0.3, 0.3, 0.0, -0.1],
        };
        assert_eq!(clip.waveform(0.0, 1.0, 2), [-0.5, 0.3]);
        assert_eq!(clip.waveform(0.25, 0.5, 2), [-0.5, -0.5]);
        assert!(clip.waveform(1.0, 2.0, 3).is_empty());
        assert!(clip.waveform(0.0, 1.0, 0).is_empty());
    }
}
