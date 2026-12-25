//! Reading Vorbis sound whose packets come from something other than an Ogg file, as a
//! video's do.

use lewton::audio::{read_audio_packet_generic, PreviousWindowRight};
use lewton::header::{read_header_ident, read_header_setup, IdentHeader, SetupHeader};
use lewton::samples::InterleavedSamples;

use crate::ogg::order;
use crate::Clip;

/// The most samples of silence put before a sound, some ten minutes of two channels: a
/// damaged file can ask for any number.
const MOST_SILENCE: usize = 1 << 26;

/// A stretch of Vorbis sound being read, a packet at a time.
pub struct Vorbis {
    ident: IdentHeader,
    setup: SetupHeader,
    before: PreviousWindowRight,
    clip: Clip,
}

impl std::fmt::Debug for Vorbis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vorbis").finish_non_exhaustive()
    }
}

impl Vorbis {
    /// Starts with the first and the third of the packets that head such a sound: what it
    /// is and how it is packed. The second is only words about it, which `lewton` would
    /// make room for by whatever count a damaged one gives.
    pub fn new([ident, setup]: [&[u8]; 2]) -> Result<Vorbis, String> {
        let failed = |error| format!("its sound is no Vorbis, or it is damaged: {error}");
        let ident = read_header_ident(ident).map_err(failed)?;

        if ident.audio_channels == 0 || ident.audio_sample_rate == 0 {
            return Err("its sound has no channels or no rate".to_owned());
        }
        let blocks = (ident.blocksize_0, ident.blocksize_1);
        let setup = read_header_setup(setup, ident.audio_channels, blocks).map_err(failed)?;
        let clip = Clip {
            rate: ident.audio_sample_rate,
            channels: ident.audio_channels.into(),
            samples: Vec::new(),
        };
        Ok(Vorbis {
            ident,
            setup,
            before: PreviousWindowRight::new(),
            clip,
        })
    }

    /// Adds silence until the sound is `seconds` long, or [`MOST_SILENCE`].
    pub fn wait_until(&mut self, seconds: f64) {
        let frames = (seconds.max(0.0) * f64::from(self.clip.rate)) as usize;
        let channels = usize::from(self.clip.channels);
        let samples = frames.min(MOST_SILENCE / channels) * channels;
        if samples > self.clip.samples.len() {
            self.clip.samples.resize(samples, 0.0);
        }
    }

    /// Reads on by one packet. A damaged one is left out.
    pub fn read(&mut self, packet: &[u8]) {
        let read = read_audio_packet_generic::<InterleavedSamples<f32>>(
            &self.ident,
            &self.setup,
            packet,
            &mut self.before,
        );
        let Ok(read) = read else {
            return;
        };
        let order = order(self.clip.channels.into());
        if order.is_empty() {
            self.clip.samples.extend(read.samples);
        } else {
            for frame in read.samples.chunks_exact(order.len()) {
                self.clip.samples.extend(order.iter().map(|&at| frame[at]));
            }
        }
    }

    /// All that was read.
    pub fn finish(self) -> Clip {
        self.clip
    }
}
