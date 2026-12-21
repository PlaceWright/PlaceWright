//! Reading the grid a place file stores in `Terrain.SmoothGrid`.
//!
//! The layout was worked out from the bytes of a place saved by Studio, held against
//! what Studio's `ReadVoxelChannels` gives for the same place:
//!
//! - Byte 0 is the version, 1. Byte 1 is the chunk's side as a power of two, 5.
//! - Then one chunk after another. A chunk starts with 12 bytes: its place among
//!   chunks as three big-endian 32-bit integers, X, Y and Z, with their bytes
//!   interleaved (the high bytes of all three first), each as the difference from the
//!   chunk before.
//! - Then the chunk's 32768 voxels as runs, bottom to top, then along Z, then along X.
//!   A run starts with a byte: its low 6 bits are the material, bit 6 says an
//!   occupancy byte follows, bit 7 that a count byte follows. A voxel with no
//!   occupancy byte is full. An occupancy byte `b` is `b + 1` parts in 256. A count
//!   byte `c` above 0 repeats the voxel `c + 1` times; a count of 0 is one voxel that
//!   also holds water, with one more byte for the water's occupancy.
//! - A voxel of the material 1 is water with no solid: its occupancy is the water's.

use std::fmt;

use crate::grid::{Chunk, Grid, Voxel, CHUNK_VOXELS};
use crate::Material;

/// Why a grid could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The version byte is not one this reads.
    Version(u8),
    /// The chunk size is not 32.
    ChunkSize(u8),
    /// The bytes end in the middle of a chunk.
    Truncated,
    /// A chunk's runs hold more voxels than a chunk has.
    Overrun,
    /// A chunk's place is outside what a 32-bit integer holds.
    OutOfRange,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Version(v) => write!(f, "terrain data of version {v} is not supported"),
            DecodeError::ChunkSize(s) => {
                write!(f, "terrain chunks of size 2^{s} are not supported")
            }
            DecodeError::Truncated => write!(f, "the terrain data ends in the middle of a chunk"),
            DecodeError::Overrun => write!(f, "a terrain chunk holds too many voxels"),
            DecodeError::OutOfRange => write!(f, "a terrain chunk is out of range"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Occupancy in 255ths from a file's byte, which is one less than the parts in 256.
fn occupancy(byte: u8) -> u8 {
    byte.saturating_add(1)
}

impl Grid {
    /// Reads the grid a place file stores in `Terrain.SmoothGrid`. No bytes at all is
    /// a terrain with nothing in it.
    pub fn decode(bytes: &[u8]) -> Result<Grid, DecodeError> {
        let mut grid = Grid::new();
        if bytes.is_empty() {
            return Ok(grid);
        }
        let [version, size, rest @ ..] = bytes else {
            return Err(DecodeError::Truncated);
        };
        if *version != 1 {
            return Err(DecodeError::Version(*version));
        }
        if *size != 5 {
            return Err(DecodeError::ChunkSize(*size));
        }
        let mut bytes = rest.iter().copied();
        let mut next = move || bytes.next();
        let mut at = [0i32; 3];
        loop {
            let mut header = [0u8; 12];
            match next() {
                None => return Ok(grid),
                Some(first) => header[0] = first,
            }
            for slot in &mut header[1..] {
                *slot = next().ok_or(DecodeError::Truncated)?;
            }
            for axis in 0..3 {
                let delta = i32::from_be_bytes([
                    header[axis],
                    header[3 + axis],
                    header[6 + axis],
                    header[9 + axis],
                ]);
                at[axis] = at[axis].checked_add(delta).ok_or(DecodeError::OutOfRange)?;
            }
            let mut runs: Vec<(Voxel, u32)> = Vec::new();
            let mut count = 0usize;
            while count < CHUNK_VOXELS {
                let flags = next().ok_or(DecodeError::Truncated)?;
                let material = Material(flags & 0x3f);
                let mut amount = 255;
                if flags & 0x40 != 0 {
                    amount = occupancy(next().ok_or(DecodeError::Truncated)?);
                }
                let mut length = 1u32;
                let mut liquid = 0;
                if flags & 0x80 != 0 {
                    match next().ok_or(DecodeError::Truncated)? {
                        0 => liquid = occupancy(next().ok_or(DecodeError::Truncated)?),
                        more => length = u32::from(more) + 1,
                    }
                }
                let voxel = if material == Material::AIR {
                    Voxel {
                        material,
                        solid: 0,
                        liquid,
                    }
                } else if material == Material::WATER {
                    Voxel {
                        material: Material::AIR,
                        solid: 0,
                        liquid: amount.max(liquid),
                    }
                } else {
                    Voxel {
                        material,
                        solid: amount,
                        liquid,
                    }
                };
                count += length as usize;
                runs.push((voxel, length));
            }
            let chunk = Chunk::from_runs(runs).ok_or(DecodeError::Overrun)?;
            grid.insert(at, chunk);
        }
    }
}
