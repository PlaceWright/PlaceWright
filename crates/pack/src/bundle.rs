//! A pack as one file: every piece, then the index, then a trailer.
//!
//! ```text
//! [piece][piece]...[index][trailer: 32 bytes]
//! trailer = "PWPACK" | version u16 | index offset u64 | index length u64 | pack length u64
//! ```
//!
//! Numbers are little-endian and offsets count from the bundle's first byte. The
//! trailer is last so that a reader finds it from the end, as the last
//! [`TRAILER_LEN`] bytes, and so that a bundle still works appended to an
//! executable: the pack starts `pack length` bytes before the end of the file.
//!
//! An executable that is signed after the pack is attached has the signature after
//! the pack, so the pack no longer ends the file. [`attached_end`] reads where it
//! does end from the executable's own headers, and [`find_trailer`] finds the trailer
//! there, past the padding signing adds.

use crate::index::VERSION;

/// How many bytes an executable's headers are read from its start to find an
/// attached pack: enough for a Windows program's headers.
pub const HEAD_LEN: u64 = 4096;

/// The most padding signing puts between the end of an attached pack and the
/// signature: a Windows signature starts on an 8-byte boundary.
pub const MOST_PADDING: u64 = 7;

/// Where what is attached to an executable ends, given the first [`HEAD_LEN`] bytes
/// of the file (fewer if it is shorter) and the file's length.
///
/// A Windows program (PE) that is signed holds its certificate table at the end of
/// the file, where its security directory says: what is attached ends where the
/// table starts. Any other file, a Linux program (ELF) among them, has nothing after
/// what is attached, so it ends with the file.
pub fn attached_end(head: &[u8], file_len: u64) -> u64 {
    certificate_table(head)
        .filter(|&(start, len)| len > 0 && start <= file_len)
        .map_or(file_len, |(start, _)| start)
}

/// The certificate table of a PE file: its offset in the file and its length, from
/// the fifth entry of the optional header's data directories.
fn certificate_table(head: &[u8]) -> Option<(u64, u64)> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(head.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?));
    if head.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3c)? as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let optional = pe + 24;
    let (count_at, directories) = match u16_at(optional)? {
        0x10b => (optional + 92, optional + 96),   // PE32
        0x20b => (optional + 108, optional + 112), // PE32+
        _ => return None,
    };
    const SECURITY: usize = 4;
    if (u32_at(count_at)? as usize) <= SECURITY {
        return None;
    }
    let entry = directories + SECURITY * 8;
    Some((u64::from(u32_at(entry)?), u64::from(u32_at(entry + 4)?)))
}

/// Finds a trailer at the end of `tail`, the bytes just before where something
/// attached ends, allowing up to [`MOST_PADDING`] zero bytes after it. Returns the
/// trailer and how many bytes of padding follow it.
pub fn find_trailer(tail: &[u8]) -> Option<(Trailer, u64)> {
    let len = tail.len();
    (0..=MOST_PADDING as usize).find_map(|padding| {
        let end = len.checked_sub(padding)?;
        let start = end.checked_sub(TRAILER_LEN as usize)?;
        if tail[end..].iter().any(|&byte| byte != 0) {
            return None;
        }
        Trailer::read(&tail[start..end]).map(|trailer| (trailer, padding as u64))
    })
}

/// How long the trailer is.
pub const TRAILER_LEN: u64 = 32;

const MAGIC: &[u8; 6] = b"PWPACK";

/// What a bundle's trailer says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trailer {
    pub version: u16,
    /// Where the index starts, from the bundle's first byte.
    pub index_offset: u64,
    pub index_len: u64,
    /// How long the whole bundle is, trailer included.
    pub pack_len: u64,
}

impl Trailer {
    /// The trailer's bytes.
    pub fn to_bytes(self) -> [u8; TRAILER_LEN as usize] {
        let mut out = [0; TRAILER_LEN as usize];
        out[..6].copy_from_slice(MAGIC);
        out[6..8].copy_from_slice(&self.version.to_le_bytes());
        out[8..16].copy_from_slice(&self.index_offset.to_le_bytes());
        out[16..24].copy_from_slice(&self.index_len.to_le_bytes());
        out[24..32].copy_from_slice(&self.pack_len.to_le_bytes());
        out
    }

    /// Reads a trailer. `None` if the bytes are not one; a trailer of a newer
    /// version is read, for the reader to refuse by its version.
    pub fn read(bytes: &[u8]) -> Option<Trailer> {
        let bytes: &[u8; TRAILER_LEN as usize] = bytes.try_into().ok()?;
        if &bytes[..6] != MAGIC {
            return None;
        }
        let u64_at = |at: usize| {
            let mut word = [0; 8];
            word.copy_from_slice(&bytes[at..at + 8]);
            u64::from_le_bytes(word)
        };
        let trailer = Trailer {
            version: u16::from_le_bytes([bytes[6], bytes[7]]),
            index_offset: u64_at(8),
            index_len: u64_at(16),
            pack_len: u64_at(24),
        };
        let fits = trailer
            .index_offset
            .checked_add(trailer.index_len)
            .and_then(|end| end.checked_add(TRAILER_LEN))
            == Some(trailer.pack_len);
        (fits || u32::from(trailer.version) > VERSION).then_some(trailer)
    }
}
