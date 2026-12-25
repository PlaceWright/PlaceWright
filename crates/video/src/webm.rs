//! Reading a WebM file: which bytes of it are each picture's and each stretch of sound's.
//!
//! It is written from RFC 8794 (EBML) and RFC 9559 (Matroska), and reads what a file of
//! one video and one sound needs. Nothing a file says of its sizes is believed beyond the
//! bytes there are.

use std::ops::Range;

/// One picture or one stretch of sound, still packed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Packet {
    /// When it is due, in seconds from the start.
    pub at: f64,
    pub bytes: Range<usize>,
}

/// One track of a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Track {
    number: u64,
    kind: u64,
    pub codec: String,
    /// What its decoder is to know before the first packet.
    pub private: Range<usize>,
    /// Whether its packets are packed once more, or locked.
    pub encoded: bool,
    pub packets: Vec<Packet>,
}

/// What a file holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Webm {
    /// How long it says it is, in seconds.
    pub length: Option<f64>,
    pub video: Option<Track>,
    pub sound: Option<Track>,
}

const EBML: u32 = 0x1a45_dfa3;
const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_a966;
const TIMESTAMP_SCALE: u32 = 0x2a_d7b1;
const DURATION: u32 = 0x4489;
const TRACKS: u32 = 0x1654_ae6b;
const TRACK_ENTRY: u32 = 0xae;
const TRACK_NUMBER: u32 = 0xd7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63a2;
const CONTENT_ENCODINGS: u32 = 0x6d80;
const CLUSTER: u32 = 0x1f43_b675;
const TIMESTAMP: u32 = 0xe7;
const SIMPLE_BLOCK: u32 = 0xa3;
const BLOCK_GROUP: u32 = 0xa0;
const BLOCK: u32 = 0xa1;

/// The `TrackType` of each of the two.
const VIDEO: u64 = 1;
const SOUND: u64 = 2;

/// Bytes read from the front of a part of the file.
struct Bytes<'a> {
    all: &'a [u8],
    at: usize,
    end: usize,
}

impl<'a> Bytes<'a> {
    fn byte(&mut self) -> Option<u8> {
        let byte = *self.all[..self.end].get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    /// A number that says itself how many bytes it is, with or without the bit that says
    /// so; none for one all of whose bits are set, which stands for "not known".
    fn number(&mut self, most: u32, marked: bool) -> Option<Option<u64>> {
        let first = self.byte()?;
        let more = first.leading_zeros();
        if more >= most {
            return None;
        }
        let mut value = u64::from(first);
        if !marked {
            value &= (0x7f_u64 >> more) & 0xff;
        }
        for _ in 0..more {
            value = (value << 8) | u64::from(self.byte()?);
        }
        let all_set = (1_u64 << (7 * (more + 1))) - 1;
        Some((marked || value != all_set).then_some(value))
    }

    /// The next element's id and where its content is. One of unknown length, as a file
    /// written as it was sent has, goes on to the end of what it is in.
    fn element(&mut self) -> Option<(u32, Range<usize>)> {
        let id = self.number(4, true)??;
        let size = self.number(8, false)?;
        let left = self.end - self.at;
        let size = size.map_or(left, |size| usize::try_from(size).unwrap_or(left).min(left));
        Some((id as u32, self.at..self.at + size))
    }
}

/// A whole number of an element, big end first.
fn whole(bytes: &[u8]) -> u64 {
    let last = &bytes[bytes.len().saturating_sub(8)..];
    last.iter()
        .fold(0, |sum, byte| (sum << 8) | u64::from(*byte))
}

fn float(bytes: &[u8]) -> Option<f64> {
    let value = match *bytes {
        [a, b, c, d] => f32::from_be_bytes([a, b, c, d]).into(),
        [a, b, c, d, e, f, g, h] => f64::from_be_bytes([a, b, c, d, e, f, g, h]),
        _ => return None,
    };
    Some(value).filter(|value| value.is_finite() && *value > 0.0)
}

fn track(all: &[u8], part: Range<usize>) -> Track {
    let mut track = Track::default();
    let mut bytes = Bytes {
        all,
        at: part.start,
        end: part.end,
    };
    while let Some((id, content)) = bytes.element() {
        let value = &all[content.clone()];
        match id {
            TRACK_NUMBER => track.number = whole(value),
            TRACK_TYPE => track.kind = whole(value),
            CODEC_ID => {
                let text = String::from_utf8_lossy(value);
                track.codec = text.trim_end_matches('\0').to_owned();
            }
            CODEC_PRIVATE => track.private = content.clone(),
            CONTENT_ENCODINGS => track.encoded = true,
            _ => {}
        }
        bytes.at = content.end;
    }
    track
}

/// Adds the packets of a block to the track they are of. One that is cut short adds none.
fn block(all: &[u8], part: Range<usize>, tracks: &mut [Track], cluster: u64, tick: f64) {
    let mut bytes = Bytes {
        all,
        at: part.start,
        end: part.end,
    };
    let Some(Some(number)) = bytes.number(8, false) else {
        return;
    };
    let (Some(high), Some(low), Some(flags)) = (bytes.byte(), bytes.byte(), bytes.byte()) else {
        return;
    };
    let Some(track) = tracks.iter_mut().find(|track| track.number == number) else {
        return;
    };
    let after = i64::from(i16::from_be_bytes([high, low]));
    let at = (cluster as f64 + after as f64).max(0.0) * tick;
    let Some(sizes) = laces(&mut bytes, (flags >> 1) & 3) else {
        return;
    };
    let mut from = bytes.at;
    for size in sizes {
        let Some(end) = from.checked_add(size).filter(|end| *end <= part.end) else {
            return;
        };
        track.packets.push(Packet {
            at,
            bytes: from..end,
        });
        from = end;
    }
}

/// How large each of the packets that share a block is: `lacing` says how they do.
fn laces(bytes: &mut Bytes<'_>, lacing: u8) -> Option<Vec<usize>> {
    if lacing == 0 {
        return Some(vec![bytes.end - bytes.at]);
    }
    let count = usize::from(bytes.byte()?) + 1;
    let mut sizes = Vec::with_capacity(count);
    match lacing {
        // Each size is a run of bytes, all but the last of them 255.
        1 => {
            for _ in 1..count {
                let mut size = 0;
                loop {
                    let byte = bytes.byte()?;
                    size += usize::from(byte);
                    if byte < 255 {
                        break;
                    }
                }
                sizes.push(size);
            }
        }
        // All are as large.
        2 => {
            let each = (bytes.end - bytes.at) / count;
            return Some(vec![each; count]);
        }
        // The first size, then how much more each next one is.
        _ => {
            let mut size = i64::try_from(bytes.number(8, false)??).ok()?;
            sizes.push(usize::try_from(size).ok()?);
            for _ in 2..count {
                let start = bytes.at;
                let more = bytes.number(8, false)?;
                let long = 7 * (bytes.at - start) as u32;
                let all_set = (1_i64 << long) - 1;
                let more = more.map_or(all_set, |more| more as i64);
                size = size.checked_add(more - (all_set >> 1))?;
                sizes.push(usize::try_from(size).ok()?);
            }
            sizes.truncate(count - 1);
        }
    }
    let taken = sizes
        .iter()
        .try_fold(0_usize, |sum, size| sum.checked_add(*size))?;
    sizes.push((bytes.end - bytes.at).checked_sub(taken)?);
    Some(sizes)
}

/// Finds what a file holds: its first video and its first sound.
pub(crate) fn read(all: &[u8]) -> Result<Webm, String> {
    let mut bytes = Bytes {
        all,
        at: 0,
        end: all.len(),
    };
    match bytes.element() {
        Some((EBML, content)) => bytes.at = content.end,
        _ => return Err("it is not a WebM file".to_owned()),
    }
    let mut tracks: Vec<Track> = Vec::new();
    // Until a file says otherwise its times are in milliseconds.
    let mut tick = 1e-3;
    let mut length = None;
    let mut cluster = 0;
    while let Some((id, content)) = bytes.element() {
        let value = &all[content.clone()];
        match id {
            // What is in these is read as if it stood here: one of unknown length then
            // ends where the next begins.
            SEGMENT | INFO | TRACKS | CLUSTER | BLOCK_GROUP => {
                bytes.at = content.start;
                continue;
            }
            TIMESTAMP_SCALE => tick = whole(value).max(1) as f64 / 1e9,
            DURATION => length = float(value),
            TRACK_ENTRY => tracks.push(track(all, content.clone())),
            TIMESTAMP => cluster = whole(value),
            SIMPLE_BLOCK | BLOCK => block(all, content.clone(), &mut tracks, cluster, tick),
            _ => {}
        }
        bytes.at = content.end;
    }
    let mut first = |kind: u64| {
        let at = tracks.iter().position(|track| track.kind == kind)?;
        Some(tracks.swap_remove(at))
    };
    Ok(Webm {
        length: length.map(|length| length * tick),
        video: first(VIDEO),
        sound: first(SOUND),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: &[u8], content: &[u8]) -> Vec<u8> {
        let size = (content.len() as u32 | 0x1000_0000).to_be_bytes();
        [id, &size, content].concat()
    }

    /// A file of one sound, whose one cluster holds `block`.
    fn file(block: &[u8], cluster_size: Option<&[u8]>) -> Vec<u8> {
        let entry = [
            element(&[0xd7], &[1]),
            element(&[0x83], &[2]),
            element(&[0x86], b"A_VORBIS"),
        ];
        let tracks = element(
            &[0x16, 0x54, 0xae, 0x6b],
            &element(&[0xae], &entry.concat()),
        );
        let inside = [element(&[0xe7], &[1, 0]), element(&[0xa3], block)].concat();
        let cluster = match cluster_size {
            Some(size) => [&[0x1f, 0x43, 0xb6, 0x75][..], size, &inside].concat(),
            None => element(&[0x1f, 0x43, 0xb6, 0x75], &inside),
        };
        let segment = [tracks, cluster].concat();
        [
            element(&[0x1a, 0x45, 0xdf, 0xa3], &[]),
            element(&[0x18, 0x53, 0x80, 0x67], &segment),
        ]
        .concat()
    }

    fn packets(file: &[u8]) -> Vec<(f64, &[u8])> {
        let read = read(file).unwrap();
        let packets = read.sound.unwrap().packets.into_iter();
        packets
            .map(|packet| (packet.at, &file[packet.bytes]))
            .collect()
    }

    #[test]
    fn packets_that_share_a_block_are_told_apart() {
        let one = file(&[0x81, 0, 5, 0, 7, 8, 9], None);
        assert_eq!(packets(&one), [(0.261, &[7, 8, 9][..])]);
        let expected = [&[7][..], &[8, 8], &[9, 9, 9]];
        for block in [
            // Runs, then the first size and what each next is more by.
            &[0x81, 0, 0, 0x02, 2, 1, 2, 7, 8, 8, 9, 9, 9][..],
            &[0x81, 0, 0, 0x06, 2, 0x81, 0xc0, 7, 8, 8, 9, 9, 9],
        ] {
            let file = file(block, None);
            let found: Vec<&[u8]> = packets(&file).into_iter().map(|(_, bytes)| bytes).collect();
            assert_eq!(found, expected, "{block:?}");
        }
        let even = file(&[0x81, 0, 0, 0x04, 1, 7, 8], None);
        assert_eq!(packets(&even).len(), 2);
    }

    #[test]
    fn a_cluster_of_unknown_length_is_read() {
        let file = file(&[0x81, 0, 0, 0, 7], Some(&[0xff]));
        assert_eq!(packets(&file), [(0.256, &[7][..])]);
    }

    #[test]
    fn a_file_cut_short_or_changed_ends() {
        let whole = file(&[0x81, 0, 0, 0x06, 2, 0x81, 0xc0, 7, 8, 8, 9, 9, 9], None);
        for end in 0..whole.len() {
            let _ = read(&whole[..end]);
            for value in [0, 0xff, 0x80, 1] {
                let mut other = whole.clone();
                other[end] = value;
                let _ = read(&other);
            }
        }
        assert!(read(b"\0\0\0\x18ftypmp42").is_err());
    }
}
