//! Reading a sound file of any type the engine plays.

use crate::mp3::{self, Mp3};
use crate::ogg::Ogg;
use crate::{wav, Clip};

/// A sound file being read, a stretch at each [`step`](Reader::step).
pub struct Reader(Kind);

enum Kind {
    Wav(Vec<u8>),
    Ogg(Box<Ogg>),
    Mp3(Box<Mp3>),
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reader").finish_non_exhaustive()
    }
}

impl Reader {
    /// Starts on a file, or says why it is none the engine plays.
    pub fn open(bytes: Vec<u8>) -> Result<Reader, String> {
        Ok(Reader(if bytes.starts_with(b"OggS") {
            Kind::Ogg(Box::new(Ogg::open(bytes)?))
        } else if mp3::is(&bytes) {
            Kind::Mp3(Box::new(Mp3::open(bytes)))
        } else {
            Kind::Wav(bytes)
        }))
    }

    /// Reads on, and gives the clip once all of it is read.
    pub fn step(&mut self) -> Result<Option<Clip>, String> {
        match &mut self.0 {
            Kind::Wav(bytes) => wav::read(bytes).map(Some),
            Kind::Ogg(ogg) => ogg.step(),
            Kind::Mp3(mp3) => mp3.step(),
        }
    }
}

/// Reads a whole sound file.
pub fn read(bytes: &[u8]) -> Result<Clip, String> {
    let mut reader = Reader::open(bytes.to_vec())?;
    loop {
        if let Some(clip) = reader.step()? {
            return Ok(clip);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine's own death sound, as an Ogg Vorbis file.
    const DEATH_OGG: &[u8] = include_bytes!("../tests/death.ogg");

    #[test]
    fn an_ogg_file_is_the_sound_it_was_made_from() {
        let from = read(crate::DEATH_WAV).unwrap();
        let clip = read(DEATH_OGG).unwrap();
        assert_eq!((clip.rate, clip.channels), (from.rate, from.channels));
        assert!((clip.seconds() - from.seconds()).abs() < 0.03);
        let loud = |clip: &Clip| {
            let all: f32 = clip.samples.iter().map(|n| n * n).sum();
            (all / clip.samples.len() as f32).sqrt()
        };
        assert!((loud(&clip) / loud(&from) - 1.0).abs() < 0.1);
    }

    #[test]
    fn the_channels_of_an_ogg_file_are_put_in_the_order_of_the_rest() {
        // Its left holds a tone, and its right surround the same at half.
        let clip = read(include_bytes!("../tests/surround.ogg")).unwrap();
        assert_eq!(clip.channels, 6);
        let loud: Vec<f32> = (0..6)
            .map(|channel| {
                let all = (0..clip.frames()).map(|frame| clip.sample(frame, channel).powi(2));
                (all.sum::<f32>() / clip.frames() as f32).sqrt()
            })
            .collect();
        for (channel, wanted) in [0.566, 0.0, 0.0, 0.0, 0.0, 0.283].into_iter().enumerate() {
            assert!((loud[channel] - wanted).abs() < 0.04, "{loud:?}");
        }
    }

    #[test]
    fn a_damaged_file_is_refused() {
        assert!(read(b"OggS").is_err());
        assert!(read(&DEATH_OGG[..60]).is_err());
        assert!(read(b"nothing").is_err());
        let mut worse = DEATH_OGG.to_vec();
        let middle = worse.len() / 2;
        worse[middle..middle + 40].fill(0xff);
        // What is left of it may still be read: it only has to end.
        let _ = read(&worse);
    }
}
