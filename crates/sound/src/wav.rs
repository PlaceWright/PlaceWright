//! Reading a WAV file: PCM samples of 8, 16, 24 or 32 bits, or 32-bit floats, in
//! any number of channels. Compressed WAV files are refused.

use crate::Clip;

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The format a `fmt ` chunk gives.
struct Format {
    code: u16,
    channels: u16,
    rate: u32,
    bits: u16,
}

fn format(chunk: &[u8]) -> Result<Format, String> {
    let short = || "its format is cut short".to_owned();
    let mut code = u16_at(chunk, 0).ok_or_else(short)?;
    let channels = u16_at(chunk, 2).ok_or_else(short)?;
    let rate = u32_at(chunk, 4).ok_or_else(short)?;
    let bits = u16_at(chunk, 14).ok_or_else(short)?;
    if code == EXTENSIBLE {
        // The real format is the first two bytes of the sub-format's GUID.
        code = u16_at(chunk, 24).ok_or_else(short)?;
    }
    Ok(Format {
        code,
        channels,
        rate,
        bits,
    })
}

/// Reads a WAV file.
pub fn read(bytes: &[u8]) -> Result<Clip, String> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err("it is not a WAV file".to_owned());
    }
    let mut format_chunk = None;
    let mut data = None;
    let mut at = 12;
    while let (Some(id), Some(len)) = (bytes.get(at..at + 4), u32_at(bytes, at + 4)) {
        let start = at + 8;
        let end = start.saturating_add(len as usize).min(bytes.len());
        match id {
            b"fmt " => format_chunk = Some(format(&bytes[start..end])?),
            // A data chunk cut short holds what it holds.
            b"data" => data = Some(&bytes[start..end]),
            _ => {}
        }
        // Chunks are padded to an even length.
        at = start.saturating_add(len as usize + (len as usize & 1));
    }
    let format = format_chunk.ok_or("it has no format")?;
    let data = data.ok_or("it has no samples")?;
    if format.channels == 0 || format.rate == 0 {
        return Err("it has no channels or no rate".to_owned());
    }
    let samples: Vec<f32> = match (format.code, format.bits) {
        (PCM, 8) => data
            .iter()
            .map(|b| (f32::from(*b) - 128.0) / 128.0)
            .collect(),
        (PCM, 16) => data
            .chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
            .collect(),
        (PCM, 24) => data
            .chunks_exact(3)
            .map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0)
            .collect(),
        (PCM, 32) => data
            .chunks_exact(4)
            .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0)
            .collect(),
        (FLOAT, 32) => data
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .map(|s| {
                if s.is_finite() {
                    s.clamp(-1.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect(),
        (PCM | FLOAT, bits) => return Err(format!("its samples of {bits} bits are not read")),
        (code, _) => return Err(format!("its samples are compressed (format {code})")),
    };
    let whole = samples.len() - samples.len() % usize::from(format.channels);
    let mut samples = samples;
    samples.truncate(whole);
    Ok(Clip {
        rate: format.rate,
        channels: format.channels,
        samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clip_is_written_as_a_wav_file_and_read_back() {
        let clip = Clip::mono(8000, vec![0.0, 1.0, -1.0, 2.0]);
        let wav = clip.to_wav();
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(wav[24..28], 8000u32.to_le_bytes());
        assert_eq!(wav[44..46], 0i16.to_le_bytes());
        assert_eq!(wav[46..48], i16::MAX.to_le_bytes());
        assert_eq!(wav[48..50], (-i16::MAX).to_le_bytes());
        // Louder than a file can hold is held to the loudest.
        assert_eq!(wav[50..52], i16::MAX.to_le_bytes());

        let back = read(&wav).unwrap();
        assert_eq!((back.rate, back.channels, back.frames()), (8000, 1, 4));
        for (read, written) in back.samples.iter().zip([0.0, 1.0, -1.0, 1.0]) {
            assert!((read - written).abs() < 1e-4, "{read} {written}");
        }
    }

    #[test]
    fn two_channels_and_other_chunks_are_read() {
        let mut clip = Clip {
            rate: 22050,
            channels: 2,
            samples: vec![0.5, -0.5, 0.25, -0.25],
        }
        .to_wav();
        // A chunk of another kind, of odd length, before the samples.
        let list = [b"LIST".as_slice(), &3u32.to_le_bytes(), &[1, 2, 3, 0]].concat();
        clip.splice(36..36, list);
        let back = read(&clip).unwrap();
        assert_eq!((back.channels, back.frames()), (2, 2));
        assert!((back.sample(1, 1) + 0.25).abs() < 1e-4);
    }

    #[test]
    fn what_is_not_read_says_why() {
        assert_eq!(read(b"hello").unwrap_err(), "it is not a WAV file");
        let mut wav = Clip::mono(8000, vec![0.0]).to_wav();
        // MPEG layer 3 in a WAV file.
        wav[20..22].copy_from_slice(&0x55u16.to_le_bytes());
        assert_eq!(
            read(&wav).unwrap_err(),
            "its samples are compressed (format 85)"
        );
    }

    #[test]
    fn the_death_sound_reads() {
        let clip = read(crate::DEATH_WAV).unwrap();
        assert!(
            clip.seconds() > 0.1 && clip.seconds() < 3.0,
            "{}",
            clip.seconds()
        );
    }
}
