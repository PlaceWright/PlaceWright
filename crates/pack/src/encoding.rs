//! Compressing a piece, and getting it back.

use crate::image::Effort;
use crate::index::Encoding;

/// The deflate level of each effort.
fn level(effort: Effort) -> u8 {
    match effort {
        Effort::Small => 9,
        Effort::Quick | Effort::Bare => 1,
    }
}

/// A piece is compressed only if that saves at least an eighth of it.
const WORTH: usize = 8;

/// The bytes to store for a piece, and how they are stored.
pub(crate) fn encode(
    bytes: &[u8],
    already_compressed: bool,
    effort: Effort,
) -> (Vec<u8>, Encoding) {
    if !already_compressed {
        let packed = miniz_oxide::deflate::compress_to_vec(bytes, level(effort));
        if packed.len() + bytes.len() / WORTH < bytes.len() {
            return (packed, Encoding::Deflate);
        }
    }
    (bytes.to_vec(), Encoding::None)
}

/// A piece's bytes from what was stored, which must come to exactly `size` bytes.
pub(crate) fn decode(stored: Vec<u8>, encoding: Encoding, size: u64) -> Result<Vec<u8>, String> {
    let size = usize::try_from(size).map_err(|_| "the piece is too large".to_owned())?;
    let bytes = match encoding {
        Encoding::None => stored,
        Encoding::Deflate => miniz_oxide::inflate::decompress_to_vec_with_limit(&stored, size)
            .map_err(|_| "it does not decompress".to_owned())?,
    };
    if bytes.len() != size {
        return Err(format!(
            "it holds {} bytes once decoded, not {size}",
            bytes.len()
        ));
    }
    Ok(bytes)
}
