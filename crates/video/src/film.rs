//! A video, what decodes its pictures, and what reads its sound.

use std::ops::Range;
use std::sync::Arc;

use placewright_sound::{Clip, Vorbis};
use vp8_decoder::{frame_info, Decoder};

use crate::colour::{to_rgba, Planes};
use crate::webm::{self, Packet};
use crate::HOW_TO_MAKE;

/// How many packets of sound one step reads, each a fiftieth of a second or so.
const PACKETS: usize = 64;

/// The most pixels a picture may have: those of the largest screens.
const MOST_PIXELS: u64 = 4096 * 2304;

/// A packed picture of a video.
#[derive(Clone, Debug)]
struct Frame {
    at: f64,
    bytes: Range<usize>,
    /// Whether it needs none before it.
    key: bool,
    /// Whether it is ever seen: some only help others along.
    shows: bool,
}

#[derive(Debug)]
struct Sound {
    /// The first and the third of the packets a Vorbis sound begins with.
    heads: [Range<usize>; 2],
    packets: Vec<Packet>,
}

/// A video: the file, and where in it each picture and each stretch of sound is.
#[derive(Debug)]
pub struct Film {
    bytes: Vec<u8>,
    size: [u32; 2],
    length: f64,
    frames: Vec<Frame>,
    sound: Option<Sound>,
}

/// A decoded picture: rows from the top of red, green, blue and alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}

/// Where the first and the third of the three packets a Vorbis track begins with are in
/// what heads it: a count, how large the first two are, each a run of bytes of 255 and one
/// below, and the packets.
fn heads(all: &[u8], private: Range<usize>) -> Option<[Range<usize>; 2]> {
    let bytes = &all[private.clone()];
    if *bytes.first()? != 2 {
        return None;
    }
    let mut at = 1;
    let mut size = || {
        let mut size = 0;
        loop {
            let byte = *bytes.get(at)?;
            at += 1;
            size += usize::from(byte);
            if byte < 255 {
                return Some(size);
            }
        }
    };
    let (first, second) = (size()?, size()?);
    let first = private.start + at..private.start + at + first;
    let third = first.end + second;
    (third <= private.end).then_some([first, third..private.end])
}

impl Film {
    /// Finds what a file holds, or says why it is none the engine plays. Nothing of it is
    /// decoded.
    pub fn open(bytes: Vec<u8>) -> Result<Film, String> {
        if bytes.get(4..8) == Some(b"ftyp") || bytes.get(4..8) == Some(b"moov") {
            return Err(format!(
                "it is an MP4 or MOV file, whose codecs the engine has no decoder of. \
                 {HOW_TO_MAKE}"
            ));
        }
        let file = webm::read(&bytes)?;
        let video = file.video.ok_or("it holds no video")?;
        if video.codec != "V_VP8" {
            let codec = video.codec.trim_start_matches("V_");
            return Err(format!(
                "its pictures are {codec}, and the engine decodes VP8 alone. {HOW_TO_MAKE}"
            ));
        }
        if video.encoded || file.sound.as_ref().is_some_and(|sound| sound.encoded) {
            return Err("it is locked, or packed once more".to_owned());
        }
        let info = |packet: &Packet| frame_info(&bytes[packet.bytes.clone()]).ok();
        let mut size = None;
        let mut frames = Vec::with_capacity(video.packets.len());
        for packet in &video.packets {
            let Some(info) = info(packet) else {
                continue;
            };
            if let Some(dimensions) = info.dimensions {
                size.get_or_insert([u32::from(dimensions.width), u32::from(dimensions.height)]);
            }
            // What is before the first whole picture cannot be decoded.
            if size.is_some() {
                frames.push(Frame {
                    at: packet.at,
                    bytes: packet.bytes.clone(),
                    key: info.keyframe,
                    shows: info.show_frame,
                });
            }
        }
        let size = size.ok_or("it has no picture")?;
        if u64::from(size[0]) * u64::from(size[1]) > MOST_PIXELS || size.contains(&0) {
            return Err(format!(
                "its pictures are {} by {}, larger than 4096 by 2304",
                size[0], size[1]
            ));
        }
        let sound = match file.sound {
            None => None,
            Some(sound) if sound.codec == "A_VORBIS" => {
                let heads = heads(&bytes, sound.private).ok_or("its sound has no head")?;
                let packets = sound.packets;
                Some(Sound { heads, packets })
            }
            Some(sound) => {
                let codec = sound.codec.trim_start_matches("A_");
                return Err(format!(
                    "its sound is {codec}, and the engine reads Vorbis alone. {HOW_TO_MAKE}"
                ));
            }
        };
        // Without a length of its own it lasts as long after its last picture as that
        // came after the one before.
        let ends = || {
            let last = frames.last().map_or(0.0, |frame| frame.at);
            last + last / (frames.len().max(2) - 1) as f64
        };
        let length = file.length.unwrap_or_else(ends);
        Ok(Film {
            size,
            length,
            frames,
            sound,
            bytes,
        })
    }

    /// The width and height of its pictures.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// How long it lasts, in seconds.
    pub fn length(&self) -> f64 {
        self.length
    }

    /// What reads its sound, if it has any.
    pub fn soundtrack(self: &Arc<Film>) -> Result<Option<Soundtrack>, String> {
        let Some(sound) = &self.sound else {
            return Ok(None);
        };
        let heads = sound.heads.clone().map(|head| &self.bytes[head]);
        let mut vorbis = Vorbis::new(heads)?;
        // What is due a little after the start only fills the decoder.
        let first = sound.packets.first().map_or(0.0, |packet| packet.at);
        if first > 0.05 {
            vorbis.wait_until(first);
        }
        Ok(Some(Soundtrack {
            film: Arc::clone(self),
            vorbis: Some(vorbis),
            next: 0,
        }))
    }

    /// The picture that is seen at a moment: the last that is due by then, or the first.
    fn seen_at(&self, at: f64) -> Option<usize> {
        let after = self.frames.partition_point(|frame| frame.at <= at);
        let before = self.frames[..after].iter().rposition(|frame| frame.shows);
        before.or_else(|| self.frames.iter().position(|frame| frame.shows))
    }
}

/// The sound of a video being read, a stretch at each [`step`](Soundtrack::step).
#[derive(Debug)]
pub struct Soundtrack {
    film: Arc<Film>,
    vorbis: Option<Vorbis>,
    next: usize,
}

impl Soundtrack {
    /// Reads on, and gives the whole once there is no more.
    pub fn step(&mut self) -> Result<Option<Clip>, String> {
        let packets = self.film.sound.iter().flat_map(|sound| &sound.packets);
        let mut left = packets.skip(self.next);
        let vorbis = self.vorbis.as_mut().ok_or("it was read to its end")?;
        for _ in 0..PACKETS {
            let Some(packet) = left.next() else {
                return Ok(self.vorbis.take().map(Vorbis::finish));
            };
            self.next += 1;
            vorbis.read(&self.film.bytes[packet.bytes.clone()]);
        }
        Ok(None)
    }
}

/// Decodes the pictures of one showing of a video.
pub struct Projector {
    film: Arc<Film>,
    decoder: Decoder,
    /// The next picture the decoder can take.
    next: usize,
    /// The one last given.
    shown: Option<usize>,
}

impl std::fmt::Debug for Projector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Projector")
            .field("next", &self.next)
            .field("shown", &self.shown)
            .finish_non_exhaustive()
    }
}

impl Projector {
    pub fn new(film: Arc<Film>) -> Projector {
        let mut decoder = Decoder::new();
        decoder.set_max_pixels(MOST_PIXELS);
        Projector {
            film,
            decoder,
            next: 0,
            shown: None,
        }
    }

    /// Whether another picture than the last given is seen at `at` seconds.
    pub fn is_due(&self, at: f64) -> bool {
        self.film.seen_at(at) != self.shown
    }

    /// The picture that is seen at `at` seconds, if it is another than the last given.
    ///
    /// Each picture is made from those before it, so on the way to one further on the
    /// others are decoded too, from the last that needs none before it. At most `most`
    /// are decoded at once: where that is not enough the last of them is given, and the
    /// next call goes on from there.
    pub fn turn_to(&mut self, at: f64, most: usize) -> Option<Picture> {
        let wanted = self.film.seen_at(at)?;
        if self.shown == Some(wanted) {
            return None;
        }
        let whole = self.film.frames[..=wanted]
            .iter()
            .rposition(|frame| frame.key)?;
        // Back, or on past one that needs none before it.
        if wanted < self.next || whole > self.next {
            self.next = whole;
        }
        let last = wanted.min(self.next + most.max(1) - 1);
        let mut picture = None;
        while self.next <= last {
            let index = self.next;
            self.next += 1;
            let bytes = &self.film.bytes[self.film.frames[index].bytes.clone()];
            // After a damaged one the decoder waits for one that needs none before it.
            let decoded = self.decoder.decode(bytes).ok().flatten();
            if index < last {
                continue;
            }
            if let Some(decoded) = decoded {
                picture = Some(Picture {
                    size: [decoded.width, decoded.height],
                    rgba: to_rgba(&Planes {
                        size: [decoded.width as usize, decoded.height as usize],
                        y: decoded.y,
                        u: decoded.u,
                        v: decoded.v,
                        y_stride: decoded.y_stride,
                        uv_stride: decoded.uv_stride,
                    }),
                });
            }
            // A damaged one is not tried again.
            self.shown = Some(index);
        }
        picture
    }
}
