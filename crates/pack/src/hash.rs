//! The hash that names a piece.

use std::fmt;

use sha2::{Digest, Sha256};

/// The SHA-256 of a piece's bytes as stored. A piece is named by it, so a piece never
/// changes under its name and can be kept for ever.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hash(pub [u8; 32]);

impl Hash {
    /// The hash of some bytes.
    pub fn of(bytes: &[u8]) -> Hash {
        Hash(Sha256::digest(bytes).into())
    }

    /// Reads the 64 lower-case hex digits [`Display`](fmt::Display) writes.
    pub fn from_hex(text: &str) -> Option<Hash> {
        if text.len() != 64 {
            return None;
        }
        let mut out = [0; 32];
        for (i, byte) in out.iter_mut().enumerate() {
            let pair = text.get(i * 2..i * 2 + 2)?;
            if !pair.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
                return None;
            }
            *byte = u8::from_str_radix(pair, 16).ok()?;
        }
        Some(Hash(out))
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_read_as_it_is_written_and_no_sign_or_capital_is() {
        let hash = Hash::of(b"piece");
        assert_eq!(Hash::from_hex(&hash.to_string()), Some(hash));
        for pair in ["+f", "-0", "AB", " 1"] {
            assert_eq!(Hash::from_hex(&pair.repeat(32)), None, "{pair}");
        }
    }
}
