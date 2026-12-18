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

use crate::index::VERSION;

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
