//! Reading an MP3 file, a stretch at a time, as an Ogg file is.
//!
//! An encoder puts silence before a sound and after it, to fill whole frames. The
//! first frame of most files holds no sound but says how much was put there, and that
//! much is left out, so that a loop has no gap.

use nanomp3::{Channels, Decoder, VbrTag, MAX_SAMPLES_PER_FRAME};

use crate::Clip;

/// How many frames one step reads, each a fortieth of a second or so.
const FRAMES: usize = 64;

/// How much of the file is searched for a frame at once.
const WINDOW: usize = 16 * 1024;

/// How much of a searched window is searched again with what follows it. A frame is
/// known by the ones after it, and the longest is 2304 bytes.
const OVERLAP: usize = 5 * 1024;

/// How many samples of each channel come out of the decoder before the first that went
/// into the encoder, beside the delay the encoder gives.
const DECODER_DELAY: usize = 529;

/// The most samples room is made for before they are read: 12 minutes of two channels
/// at 44.1 kHz. A damaged file can claim any length.
const ROOM: usize = 64 * 1024 * 1024;

/// The most bytes from the start of a frame at 8 kHz to the last [`mixed_at_8_khz`]
/// looks at.
const HEAD: usize = 21;

/// An MP3 file being read.
pub(crate) struct Mp3 {
    bytes: Vec<u8>,
    /// What is left to read: the file without the tags around it.
    at: usize,
    end: usize,
    /// How far the file was gone over for what the decoder cannot take.
    mended: usize,
    decoder: Decoder,
    /// Its rate is 0 until the first frame is found.
    clip: Clip,
    /// How many frames of sound were read.
    frames: usize,
    /// How many samples, of all channels, are still to be left out at the start.
    skip: usize,
    /// How many frames of sound the file says it holds, and how many samples of all
    /// channels are left of them without what the encoder added.
    whole: Option<(usize, usize)>,
}

/// Whether a file starts as an MP3 file does: with a tag, or with a frame of layer 3.
pub(crate) fn is(bytes: &[u8]) -> bool {
    bytes.starts_with(b"ID3") || matches!(bytes, [0xff, second, ..] if second & 0xe6 == 0xe2)
}

fn count(channels: Channels) -> u16 {
    channels.num().into()
}

/// How many samples of each channel a frame of layer 3 holds.
pub(crate) fn samples_at(rate: u32) -> usize {
    if rate >= 32000 {
        1152
    } else {
        576
    }
}

/// Where a frame at 8 kHz that starts at `at` says that its blocks are short and mixed
/// with long ones: the byte and the bit, or nothing when it does not say so. No encoder
/// in use writes that, and `nanomp3` 0.2.0 reads past the end of a table at it, so a
/// damaged file could bring the program down.
fn mixed_at_8_khz(bytes: &[u8], at: usize) -> Option<(usize, u8)> {
    let head = bytes.get(at..at + 4)?;
    if head[0] != 0xff || head[1] & 0xfe != 0xe2 || head[2] & 0x0c != 0x08 {
        return None;
    }
    let channels = if head[3] & 0xc0 == 0xc0 { 1 } else { 2 };
    let checksum = if head[1] & 1 == 0 { 16 } else { 0 };
    let place = |bit: usize| (at + bit / 8, 0x80 >> (bit % 8));
    let set = |bit: usize| {
        let (byte, mask) = place(bit);
        bytes.get(byte).is_some_and(|byte| byte & mask != 0)
    };
    (0..channels).find_map(|channel| {
        // The head, the checksum, where the sound's data starts and the private bits;
        // then 63 bits of each channel, of which 38 come before its kind of block.
        let kind = 32 + checksum + 8 + channels + 63 * channel + 38;
        // It has a kind; the kind is 2, short; and it is mixed.
        let mixed = set(kind) && set(kind + 1) && !set(kind + 2) && set(kind + 3);
        mixed.then(|| place(kind + 3))
    })
}

impl Mp3 {
    /// Finds where the sound is between the file's tags, and reads none of it.
    pub(crate) fn open(bytes: Vec<u8>) -> Mp3 {
        let end = nanomp3::strip_trailing_tags(&bytes).len();
        let mut at = 0;
        while let tag @ 1.. = nanomp3::id3v2_len(&bytes[at..end]) {
            at = (at + tag).min(end);
        }
        Mp3 {
            bytes,
            at,
            end,
            mended: at,
            decoder: Decoder::new(),
            clip: Clip {
                rate: 0,
                channels: 0,
                samples: Vec::new(),
            },
            frames: 0,
            skip: 0,
            whole: None,
        }
    }

    /// Reads on, and gives the whole once there is no more.
    pub(crate) fn step(&mut self) -> Result<Option<Clip>, String> {
        if self.clip.rate == 0 && !self.first()? {
            return Ok(None);
        }
        let (rate, channels) = (self.clip.rate, usize::from(self.clip.channels));
        let mut out = [0.0f32; MAX_SAMPLES_PER_FRAME];
        for _ in 0..FRAMES {
            self.mend();
            let window = &self.bytes[self.at..self.window_end()];
            let (used, read) = self.decoder.decode(window, &mut out);
            match read {
                Ok(frame) => {
                    if usize::from(count(frame.channels)) != channels || frame.sample_rate != rate {
                        return Err("its channels or its rate change part way".to_owned());
                    }
                    self.add(&out[..frame.samples_produced * channels]);
                }
                // A damaged frame is as long a silence.
                Err(error) if error.frame_info().is_some() => {
                    self.add(&[0.0; MAX_SAMPLES_PER_FRAME][..samples_at(rate) * channels]);
                }
                // What is no frame is passed over, a window at each step.
                Err(_) if self.pass() => return Ok(None),
                Err(_) => return self.done().map(Some),
            }
            self.at += used;
        }
        Ok(None)
    }

    /// Makes all that the decoder is shown next safe for it to read.
    fn mend(&mut self) {
        let end = self.window_end();
        while self.mended < end {
            if let Some((byte, mask)) = mixed_at_8_khz(&self.bytes, self.mended) {
                self.bytes[byte] &= !mask;
                // What starts a little before may read otherwise now.
                self.mended = self.mended.saturating_sub(HEAD);
            } else {
                self.mended += 1;
            }
        }
    }

    fn window_end(&self) -> usize {
        self.end.min(self.at + WINDOW)
    }

    /// Goes on past a window that holds no frame; false when it was the last.
    fn pass(&mut self) -> bool {
        let more = self.window_end() < self.end;
        if more {
            self.at += WINDOW - OVERLAP;
        }
        more
    }

    /// Looks for the first frame, and takes from it what the file is; false when it is
    /// still to be found.
    fn first(&mut self) -> Result<bool, String> {
        let window = &self.bytes[self.at..self.window_end()];
        let Some(frame) = nanomp3::frames(window).next() else {
            return if self.pass() {
                Ok(false)
            } else {
                Err("it is not an MP3 file, or it is damaged: it holds no sound".to_owned())
            };
        };
        if frame.layer != 3 {
            return Err(format!("it is MPEG audio of layer {}", frame.layer));
        }
        let tag = VbrTag::parse(frame.data);
        let len = frame.data.len();
        // The frame that holds the tag holds no sound.
        self.at += frame.offset + tag.map_or(0, |_| len);
        self.clip.rate = frame.sample_rate;
        self.clip.channels = count(frame.channels);
        // Growing a long clip as it is read would copy all of it, again and again.
        let frames = tag.and_then(|tag| tag.frames).map(|frames| frames as usize);
        let frames = frames.unwrap_or((self.end - self.at) / len + 1);
        let room =
            frames.saturating_mul(samples_at(self.clip.rate) * usize::from(self.clip.channels));
        // Without the room it is read all the same.
        let _ = self.clip.samples.try_reserve_exact(room.min(ROOM));
        if let Some(VbrTag {
            frames: Some(_),
            encoder_delay_padding: Some((delay, padding)),
        }) = tag
        {
            let channels = usize::from(self.clip.channels);
            let (delay, padding) = (usize::from(delay), usize::from(padding));
            let all = frames.saturating_mul(samples_at(self.clip.rate));
            // One that takes away all there is says nothing.
            if let Some(left @ 1..) = all.checked_sub(delay + padding) {
                self.skip = (delay + DECODER_DELAY) * channels;
                self.whole = Some((frames, left.saturating_mul(channels)));
            }
        }
        Ok(true)
    }

    /// Adds one frame's samples to the clip.
    fn add(&mut self, samples: &[f32]) {
        self.frames += 1;
        let skipped = self.skip.min(samples.len());
        self.skip -= skipped;
        let samples = samples[skipped..].iter().map(|n| n.clamp(-1.0, 1.0));
        self.clip.samples.extend(samples);
    }

    fn done(&mut self) -> Result<Clip, String> {
        let mut samples = std::mem::take(&mut self.clip.samples);
        // One with more frames than it says was added to: its end is not where it says.
        if let Some((frames, left)) = self.whole {
            if self.frames <= frames {
                samples.truncate(left);
            }
        }
        if samples.is_empty() {
            return Err("it is damaged: it holds no sound".to_owned());
        }
        Ok(Clip {
            samples,
            ..self.clip
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{read, Reader};

    /// The engine's own death sound, as an MP3 file of one channel at 64 kbit/s, with an
    /// Info frame and no tag.
    const DEATH_MP3: &[u8] = include_bytes!("../tests/death.mp3");

    /// Heads of frames and how long each frame is: 44.1 and 48 kHz of MPEG-1, 22.05 of
    /// MPEG-2 and 8 of MPEG-2.5.
    const STEREO_44: ([u8; 4], usize) = ([0xff, 0xfb, 0x90, 0x04], 417);
    const MONO_44: ([u8; 4], usize) = ([0xff, 0xfb, 0x90, 0xc4], 417);
    const STEREO_48: ([u8; 4], usize) = ([0xff, 0xfb, 0x94, 0x04], 384);
    const MONO_22: ([u8; 4], usize) = ([0xff, 0xf3, 0x40, 0xc4], 104);
    const MONO_8: ([u8; 4], usize) = ([0xff, 0xe3, 0x18, 0xc4], 72);

    /// `count` frames that hold silence.
    fn silence((head, len): ([u8; 4], usize), count: usize) -> Vec<u8> {
        let mut frame = head.to_vec();
        frame.resize(len, 0);
        frame.repeat(count)
    }

    /// The file without its Info frame.
    fn sound_alone() -> &'static [u8] {
        let info = nanomp3::frames(DEATH_MP3).next().unwrap();
        assert!(VbrTag::parse(info.data).is_some());
        &DEATH_MP3[info.data.len()..]
    }

    fn loud(clip: &Clip) -> f32 {
        let all: f32 = clip.samples.iter().map(|n| n * n).sum();
        (all / clip.samples.len() as f32).sqrt()
    }

    #[test]
    fn a_file_is_the_sound_it_was_made_from_with_nothing_around_it() {
        let from = read(crate::DEATH_WAV).unwrap();
        let clip = read(DEATH_MP3).unwrap();
        assert_eq!((clip.rate, clip.channels), (from.rate, from.channels));
        assert_eq!(clip.frames(), from.frames());
        assert!((loud(&clip) / loud(&from) - 1.0).abs() < 0.1);
        // It is most like the original where it starts with it, and not a sample off.
        let like = |by: i64| -> f64 {
            let pairs = from.samples.iter().enumerate();
            pairs
                .filter_map(|(at, n)| {
                    let other = clip.samples.get(usize::try_from(at as i64 + by).ok()?)?;
                    Some(f64::from(n * other))
                })
                .sum()
        };
        let best = (-1200..=1200).max_by(|a, b| like(*a).total_cmp(&like(*b)));
        assert_eq!(best, Some(0));
    }

    #[test]
    fn without_the_info_frame_all_that_decodes_is_played() {
        let from = read(crate::DEATH_WAV).unwrap();
        let clip = read(sound_alone()).unwrap();
        assert!(clip.frames() > from.frames());
        assert_eq!(clip.frames() % 1152, 0);
    }

    #[test]
    fn tags_around_the_sound_are_passed_over() {
        let plain = read(DEATH_MP3).unwrap();
        // 300,000 bytes that look like frames, as a picture may hold.
        let mut file = b"ID3\x04\0\0\0\x12\x27\x60".to_vec();
        file.extend(silence(STEREO_48, 782).into_iter().take(300_000));
        assert_eq!(file.len(), 300_010);
        file.extend(b"ID3\x03\0\0\0\0\0\x04....");
        file.extend(DEATH_MP3);
        // An APE tag of one item, and an ID3v1 tag.
        file.extend([0xff; 10]);
        file.extend(b"APETAGEX\xd0\x07\0\0\x2a\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0");
        file.extend(b"TAG");
        file.extend([0xff; 125]);
        assert_eq!(read(&file).unwrap(), plain);
        // A tag longer than the file, and one with nothing after it.
        assert!(read(b"ID3\x04\0\0\x7f\x7f\x7f\x7f....").is_err());
        assert!(read(b"ID3\x04\0\0\0\0\0\0").is_err());
    }

    #[test]
    fn one_or_two_channels_of_every_version_are_read() {
        for (kind, rate, channels, each) in [
            (STEREO_44, 44100, 2, 1152),
            (MONO_44, 44100, 1, 1152),
            (STEREO_48, 48000, 2, 1152),
            (MONO_22, 22050, 1, 576),
            (MONO_8, 8000, 1, 576),
        ] {
            let clip = read(&silence(kind, 20)).unwrap();
            assert_eq!((clip.rate, clip.channels), (rate, channels));
            assert_eq!(clip.frames(), 20 * each, "{rate} {channels}");
        }
    }

    #[test]
    fn a_file_that_changes_part_way_is_refused() {
        for other in [STEREO_48, MONO_44] {
            let file = [silence(STEREO_44, 20), silence(other, 20)].concat();
            let why = read(&file).unwrap_err();
            assert_eq!(why, "its channels or its rate change part way");
        }
    }

    #[test]
    fn a_long_file_is_read_a_stretch_at_a_time() {
        let mut reader = Reader::open(silence(STEREO_44, 1000)).unwrap();
        let mut steps = 1;
        let clip = loop {
            if let Some(clip) = reader.step().unwrap() {
                break clip;
            }
            steps += 1;
        };
        assert_eq!(clip.frames(), 1000 * 1152);
        assert_eq!(steps, 1000 / FRAMES + 1);
        // Junk before the sound takes steps too.
        let mut junk = b"ID3\x04\0\0\0\0\0\0".to_vec();
        junk.resize(100_000, 0x55);
        junk.extend(DEATH_MP3);
        let mut reader = Reader::open(junk).unwrap();
        assert_eq!(reader.step(), Ok(None));
        while reader.step().unwrap().is_none() {}
    }

    #[test]
    fn a_file_cut_short_is_a_shorter_clip_or_refused() {
        let whole = read(DEATH_MP3).unwrap();
        for len in 0..DEATH_MP3.len() {
            if let Ok(clip) = read(&DEATH_MP3[..len]) {
                assert!(clip.frames() <= whole.frames());
                assert_eq!(clip.samples, whole.samples[..clip.samples.len()]);
            }
        }
        let half = read(&DEATH_MP3[..DEATH_MP3.len() / 2]).unwrap();
        assert!(half.seconds() > 0.1, "{}", half.seconds());
        assert!(read(&DEATH_MP3[..300]).is_err());
    }

    #[test]
    fn a_damaged_file_ends() {
        for at in (0..DEATH_MP3.len()).step_by(7) {
            for (len, with) in [(1, 0xff), (1, 0), (40, 0xff), (40, 0x5a)] {
                let mut file = DEATH_MP3.to_vec();
                let end = file.len().min(at + len);
                file[at..end].fill(with);
                if let Ok(clip) = read(&file) {
                    assert!(clip.samples.iter().all(|n| n.abs() <= 1.0));
                }
            }
        }
    }

    /// The decoder reads past the end of a table at such a frame.
    #[test]
    fn short_and_mixed_blocks_at_8_khz_do_not_bring_the_program_down() {
        for (head, first) in [(0xe3, 4 * 8), (0xe2, 6 * 8)] {
            for (mode, channels) in [(0xc4, 1), (0x04, 2)] {
                for channel in 0..channels {
                    let mut file = silence(([0xff, head, 0x18, mode], 72), 20);
                    for frame in file.chunks_mut(72) {
                        for bit in [38, 39, 41] {
                            let bit = first + 8 + channels + 63 * channel + bit;
                            frame[bit / 8] |= 0x80 >> (bit % 8);
                        }
                    }
                    assert!(mixed_at_8_khz(&file, 0).is_some());
                    let clip = read(&file).unwrap();
                    assert_eq!(clip.frames(), 20 * 576);
                }
            }
        }
    }
}
