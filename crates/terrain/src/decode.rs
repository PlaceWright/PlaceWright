//! Reading and writing the grid a place file stores in `Terrain.SmoothGrid`.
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
        read_chunks(bytes, |at, chunk| grid.insert(at, chunk))?;
        Ok(grid)
    }

    /// Replaces the chunks some bytes hold, which are laid out as a whole grid is, and
    /// leaves every other chunk as it is. A chunk they hold as empty is taken out.
    /// Nothing changes if the bytes cannot be read.
    pub fn apply(&mut self, bytes: &[u8]) -> Result<(), DecodeError> {
        let mut chunks = Vec::new();
        read_chunks(bytes, |at, chunk| chunks.push((at, chunk)))?;
        for (at, chunk) in chunks {
            self.insert(at, chunk);
        }
        Ok(())
    }

    /// The whole grid as a place file stores it.
    pub fn encode(&self) -> Vec<u8> {
        self.encode_chunks(self.chunks().map(|(at, _)| at))
    }

    /// Some of the grid's chunks, laid out as a whole grid is. A chunk that holds
    /// nothing is written as empty, so [`Grid::apply`] takes it out.
    pub fn encode_chunks(&self, chunks: impl IntoIterator<Item = [i32; 3]>) -> Vec<u8> {
        let mut out = vec![1, 5];
        let mut last = [0i32; 3];
        let empty = Chunk::filled(Voxel::EMPTY);
        for at in chunks {
            let mut header = [0u8; 12];
            for axis in 0..3 {
                let delta = at[axis].wrapping_sub(last[axis]).to_be_bytes();
                for (byte, value) in delta.iter().enumerate() {
                    header[byte * 3 + axis] = *value;
                }
            }
            last = at;
            out.extend_from_slice(&header);
            write_runs(&self.chunk(at).unwrap_or(&empty).run_ends(), &mut out);
        }
        out
    }
}

/// The byte that stands for an occupancy, or none for a full voxel.
fn occupancy_byte(amount: u8) -> Option<u8> {
    (amount < 255).then(|| amount.saturating_sub(1))
}

fn write_runs(runs: &[(u16, Voxel)], out: &mut Vec<u8>) {
    let mut start = 0u32;
    for &(end, voxel) in runs {
        let mut left = u32::from(end) + 1 - start;
        start = u32::from(end) + 1;
        let (material, amount) = if voxel.is_solid() {
            (voxel.material.0, voxel.solid)
        } else if voxel.is_liquid() {
            (Material::WATER.0, voxel.liquid)
        } else {
            (Material::AIR.0, 255)
        };
        let amount = occupancy_byte(amount);
        let flags = material | if amount.is_some() { 0x40 } else { 0 };
        if voxel.is_solid() && voxel.is_liquid() {
            // Solid with water in it is written one voxel at a time.
            for _ in 0..left {
                out.push(flags | 0x80);
                out.extend(amount);
                out.push(0);
                out.push(voxel.liquid.saturating_sub(1));
            }
            continue;
        }
        while left > 0 {
            let count = left.min(256);
            left -= count;
            out.push(flags | if count > 1 { 0x80 } else { 0 });
            out.extend(amount);
            if count > 1 {
                out.push((count - 1) as u8);
            }
        }
    }
}

/// Reads the chunks some bytes hold, and gives each to `each` with its place.
fn read_chunks(bytes: &[u8], mut each: impl FnMut([i32; 3], Chunk)) -> Result<(), DecodeError> {
    {
        if bytes.is_empty() {
            return Ok(());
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
                None => return Ok(()),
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
            each(at, chunk);
        }
    }
}
