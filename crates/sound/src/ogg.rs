//! Reading an Ogg Vorbis file, a stretch at a time: a long piece of music takes far
//! longer to read than a frame lasts.

use std::io::Cursor;

use lewton::inside_ogg::OggStreamReader;

use crate::Clip;

/// How many packets one step reads, each a fiftieth of a second or so.
const PACKETS: usize = 64;

/// An Ogg Vorbis file being read.
pub(crate) struct Ogg {
    stream: OggStreamReader<Cursor<Vec<u8>>>,
    clip: Clip,
}

fn failed(error: impl std::fmt::Display) -> String {
    format!("it is not an Ogg Vorbis file, or it is damaged: {error}")
}

impl Ogg {
    /// Reads what the file says of itself, and none of its samples.
    pub(crate) fn open(bytes: Vec<u8>) -> Result<Ogg, String> {
        let stream = OggStreamReader::new(Cursor::new(bytes)).map_err(failed)?;
        let head = &stream.ident_hdr;
        if head.audio_channels == 0 || head.audio_sample_rate == 0 {
            return Err("it has no channels or no rate".to_owned());
        }
        let clip = Clip {
            rate: head.audio_sample_rate,
            channels: head.audio_channels.into(),
            samples: Vec::new(),
        };
        Ok(Ogg { stream, clip })
    }

    /// Reads on, and gives the whole once there is no more.
    pub(crate) fn step(&mut self) -> Result<Option<Clip>, String> {
        for _ in 0..PACKETS {
            let Some(packet) = self.stream.read_dec_packet_itl().map_err(failed)? else {
                let done = Clip {
                    samples: std::mem::take(&mut self.clip.samples),
                    ..self.clip
                };
                return Ok(Some(done));
            };
            // One file may hold several streams, one after another.
            let head = &self.stream.ident_hdr;
            if u16::from(head.audio_channels) != self.clip.channels
                || head.audio_sample_rate != self.clip.rate
            {
                return Err("its channels or its rate change part way".to_owned());
            }
            let samples = packet.into_iter().map(|n| f32::from(n) / 32768.0);
            self.clip.samples.extend(samples);
        }
        Ok(None)
    }
}
