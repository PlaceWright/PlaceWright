//! Reads the part of the Draco bitstream that mesh files use: triangles in their own
//! order ("sequential" encoding), with attributes stored plain, as whole numbers or
//! quantized.
//!
//! Written from the public Draco bitstream specification,
//! <https://google.github.io/draco/spec/>. Triangles walked by EdgeBreaker and normals
//! stored as octahedral coordinates are refused by name: no mesh file seen uses them.

use crate::bytes::Reader;
use crate::{MeshError, MOST_TRIANGLES, MOST_VERTICES};

/// One attribute of every point, as floats: `width` for each point.
pub(crate) struct Attribute {
    pub id: u64,
    pub width: usize,
    pub values: Vec<f32>,
}

pub(crate) struct Decoded {
    pub points: usize,
    pub triangles: Vec<[u32; 3]>,
    pub attributes: Vec<Attribute>,
}

/// The most attributes a mesh may have. A coded one can hold many points in few bytes,
/// so the bytes left do not bound how much they all hold.
const MOST_ATTRIBUTES: usize = 8;

/// How an attribute is stored.
const PLAIN: u8 = 0;
const WHOLE: u8 = 1;
const QUANTIZED: u8 = 2;

/// An attribute's data types, by the specification's numbers.
const UINT8: u8 = 2;
const FLOAT32: u8 = 9;

struct Header {
    data_type: u8,
    width: usize,
    id: u64,
    stored: u8,
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Decoded, MeshError> {
    let r = &mut Reader::new(bytes);
    if r.take(5)? != b"DRACO" {
        return Err(MeshError::Damaged("its Draco part has no Draco header"));
    }
    let version = (r.u8()?, r.u8()?);
    if version != (2, 2) {
        return Err(MeshError::Unknown(format!(
            "Draco version {}.{}",
            version.0, version.1
        )));
    }
    let (kind, method, flags) = (r.u8()?, r.u8()?, r.u16()?);
    if kind != 1 {
        return Err(MeshError::Unknown("a Draco part of points alone".into()));
    }
    if method != 0 {
        return Err(MeshError::Unknown("Draco's EdgeBreaker encoding".into()));
    }
    if flags & 0x8000 != 0 {
        return Err(MeshError::Unknown("Draco metadata".into()));
    }
    let (faces, points) = (r.varint()?, r.varint()?);
    if faces > MOST_TRIANGLES as u64 || points > MOST_VERTICES as u64 {
        return Err(MeshError::TooLarge);
    }
    let (faces, points) = (faces as usize, points as usize);
    let triangles = triangles(r, faces, points)?;

    let mut attributes = Vec::new();
    for _ in 0..r.u8()? {
        let count = r.varint()?;
        if count > (MOST_ATTRIBUTES - attributes.len()) as u64 {
            return Err(MeshError::Unknown("more attributes than a mesh has".into()));
        }
        let mut headers = Vec::new();
        for _ in 0..count {
            let (_role, data_type, width, _normalized) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
            headers.push(Header {
                data_type,
                width: usize::from(width),
                id: r.varint()?,
                stored: 0,
            });
        }
        for header in &mut headers {
            header.stored = r.u8()?;
            if header.width == 0 || header.width > 4 {
                return Err(MeshError::Damaged("an attribute has no sensible width"));
            }
        }
        // Every attribute's numbers come first, then what turns them into floats.
        let mut values = Vec::new();
        for header in &headers {
            values.push(match header.stored {
                PLAIN => plain(r, header, points)?,
                WHOLE | QUANTIZED => whole(r, header, points)?
                    .into_iter()
                    .map(|value| value as f32)
                    .collect(),
                other => {
                    return Err(MeshError::Unknown(format!(
                        "Draco attribute coding {other}"
                    )))
                }
            });
        }
        for (header, mut values) in headers.into_iter().zip(values) {
            if header.stored == QUANTIZED {
                dequantize(r, header.width, &mut values)?;
            }
            attributes.push(Attribute {
                id: header.id,
                width: header.width,
                values,
            });
        }
    }
    Ok(Decoded {
        points,
        triangles,
        attributes,
    })
}

fn triangles(r: &mut Reader, faces: usize, points: usize) -> Result<Vec<[u32; 3]>, MeshError> {
    let compressed = match r.u8()? {
        0 => true,
        1 => false,
        other => return Err(MeshError::Unknown(format!("Draco triangle coding {other}"))),
    };
    let corners: Vec<u32> = if compressed {
        let mut last = 0i64;
        symbols(r, faces * 3, 1)?
            .into_iter()
            .map(|symbol| {
                let step = i64::from(symbol >> 1);
                last += if symbol & 1 == 1 { -step } else { step };
                // One out of range is found by the caller.
                u32::try_from(last).unwrap_or(u32::MAX)
            })
            .collect()
    } else if points < 1 << 8 {
        r.take(faces * 3)?.iter().map(|b| u32::from(*b)).collect()
    } else if points < 1 << 16 {
        r.items(faces * 3, 2)?
            .map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])))
            .collect()
    } else if points < 1 << 21 {
        (0..faces * 3)
            .map(|_| Ok(u32::try_from(r.varint()?).unwrap_or(u32::MAX)))
            .collect::<Result<_, MeshError>>()?
    } else {
        r.items(faces * 3, 4)?
            .map(|b| crate::bytes::whole(b, 0))
            .collect()
    };
    Ok(corners
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect())
}

fn plain(r: &mut Reader, header: &Header, points: usize) -> Result<Vec<f32>, MeshError> {
    let count = points * header.width;
    match header.data_type {
        FLOAT32 => Ok(r
            .items(count, 4)?
            .map(|b| crate::bytes::float(b, 0))
            .collect()),
        UINT8 => Ok(r.take(count)?.iter().map(|b| f32::from(*b)).collect()),
        other => Err(MeshError::Unknown(format!("Draco data type {other}"))),
    }
}

/// An attribute stored as whole numbers, each point's as its difference from the
/// point's before.
fn whole(r: &mut Reader, header: &Header, points: usize) -> Result<Vec<i32>, MeshError> {
    const NO_PREDICTION: u8 = -2i8 as u8;
    const DIFFERENCE: u8 = 0;
    const WRAP: u8 = 1;
    let prediction = r.u8()?;
    if prediction == DIFFERENCE {
        let transform = r.u8()?;
        if transform != WRAP {
            return Err(MeshError::Unknown(format!("Draco transform {transform}")));
        }
    } else if prediction != NO_PREDICTION {
        return Err(MeshError::Unknown(format!("Draco prediction {prediction}")));
    }
    let count = points * header.width;
    let symbols = if r.u8()? > 0 {
        symbols(r, count, header.width)?
    } else {
        // Not compressed: how many bytes each number is, then the numbers.
        let size = usize::from(r.u8()?);
        if !(1..=4).contains(&size) {
            return Err(MeshError::Damaged("a whole number has no sensible size"));
        }
        r.items(count, size)?
            .map(|b| b.iter().rev().fold(0, |n, byte| n << 8 | u32::from(*byte)))
            .collect()
    };
    // The lowest bit is the sign.
    let mut values: Vec<i32> = symbols
        .into_iter()
        .map(|symbol| {
            let size = (symbol >> 1) as i32;
            if symbol & 1 == 1 {
                -size - 1
            } else {
                size
            }
        })
        .collect();
    if prediction == DIFFERENCE {
        let (least, most) = (i64::from(r.i32()?), i64::from(r.i32()?));
        if least > most {
            return Err(MeshError::Damaged("an attribute's range is back to front"));
        }
        let span = 1 + most - least;
        for at in 0..values.len() {
            let before = match at.checked_sub(header.width) {
                Some(before) => i64::from(values[before]),
                None => 0,
            };
            let mut value = before.clamp(least, most) + i64::from(values[at]);
            if value > most {
                value -= span;
            } else if value < least {
                value += span;
            }
            values[at] = value.clamp(least, most) as i32;
        }
    }
    Ok(values)
}

fn dequantize(r: &mut Reader, width: usize, values: &mut [f32]) -> Result<(), MeshError> {
    let least = (0..width).map(|_| r.f32()).collect::<Result<Vec<_>, _>>()?;
    let range = r.f32()?;
    let bits = r.u8()?;
    if !(1..=30).contains(&bits) {
        return Err(MeshError::Damaged("an attribute is quantized to no bits"));
    }
    let step = range / ((1u32 << bits) - 1) as f32;
    for point in values.chunks_mut(width) {
        for (value, least) in point.iter_mut().zip(&least) {
            *value = *value * step + least;
        }
    }
    Ok(())
}

/// `count` numbers coded by how often each comes up, `width` of them for each point.
fn symbols(r: &mut Reader, count: usize, width: usize) -> Result<Vec<u32>, MeshError> {
    match r.u8()? {
        // Each point's numbers have a coded length in bits and are stored plain after.
        0 => {
            let mut lengths = Coder::read(r, 12, 1 << 14)?;
            let bits = &mut Bits {
                r,
                held: 0,
                left: 0,
            };
            let mut out = Vec::new();
            while out.len() < count {
                let length = lengths.next()?;
                for _ in 0..width {
                    out.push(bits.take(length)?);
                }
            }
            Ok(out)
        }
        1 => {
            let longest = u32::from(r.u8()?);
            let precision = (3 * longest / 2).clamp(12, 20);
            let mut coder = Coder::read(r, precision, 4 << precision)?;
            (0..count).map(|_| coder.next()).collect()
        }
        other => Err(MeshError::Unknown(format!("Draco symbol coding {other}"))),
    }
}

struct Bits<'r, 'b> {
    r: &'r mut Reader<'b>,
    held: u64,
    left: u32,
}

impl Bits<'_, '_> {
    /// The next `count` bits as a number, lowest first.
    fn take(&mut self, count: u32) -> Result<u32, MeshError> {
        if count > 32 {
            return Err(MeshError::Damaged("a number is longer than 32 bits"));
        }
        while self.left < count {
            self.held |= u64::from(self.r.u8()?) << self.left;
            self.left += 8;
        }
        let value = self.held & ((1u64 << count) - 1);
        self.held >>= count;
        self.left -= count;
        Ok(value as u32)
    }
}

/// The range coder (rANS) the specification describes, read from its last byte to its
/// first.
struct Coder<'b> {
    /// Each symbol's share of the whole, and the shares before it.
    shares: Vec<(u32, u32)>,
    /// The symbol each part of the whole belongs to.
    symbol_at: Vec<u32>,
    bytes: &'b [u8],
    state: u64,
    base: u64,
    precision: u32,
}

impl<'b> Coder<'b> {
    fn read(r: &mut Reader<'b>, precision: u32, base: u64) -> Result<Coder<'b>, MeshError> {
        const WRONG: MeshError = MeshError::Damaged("its symbols' shares do not add up");
        let count = r.varint()?;
        let whole = 1usize << precision;
        let mut shares = Vec::new();
        let mut symbol_at = Vec::with_capacity(whole);
        while (shares.len() as u64) < count {
            let first = u32::from(r.u8()?);
            let more = first & 3;
            if more == 3 {
                // A run of symbols that never come up: at most 64 for each byte read.
                shares.resize(shares.len() + (first >> 2) as usize + 1, (0, 0));
                continue;
            }
            let mut share = first >> 2;
            for byte in 0..more {
                share |= u32::from(r.u8()?) << (8 * (byte + 1) - 2);
            }
            if symbol_at.len() + share as usize > whole {
                return Err(WRONG);
            }
            shares.push((share, symbol_at.len() as u32));
            symbol_at.resize(symbol_at.len() + share as usize, shares.len() as u32 - 1);
        }
        if symbol_at.len() != whole && count > 0 {
            return Err(WRONG);
        }
        let size = usize::try_from(r.varint()?).map_err(|_| MeshError::Short)?;
        let bytes = r.take(size)?;
        // The state it starts from is at the end, its own length in the last two bits.
        let last = *bytes.last().ok_or(MeshError::Short)?;
        let length = usize::from(last >> 6) + 1;
        let (bytes, start) = bytes
            .split_at_checked(bytes.len().wrapping_sub(length))
            .ok_or(MeshError::Short)?;
        let start = start.iter().rev().fold(0u64, |n, b| n << 8 | u64::from(*b));
        Ok(Coder {
            shares,
            symbol_at,
            bytes,
            state: (start & ((1 << (8 * length - 2)) - 1)) + base,
            base,
            precision,
        })
    }

    fn next(&mut self) -> Result<u32, MeshError> {
        while self.state < self.base {
            let Some((last, rest)) = self.bytes.split_last() else {
                break;
            };
            self.state = self.state << 8 | u64::from(*last);
            self.bytes = rest;
        }
        let within = self.state & ((1 << self.precision) - 1);
        let symbol = *self
            .symbol_at
            .get(within as usize)
            .ok_or(MeshError::Damaged("it names a symbol it does not have"))?;
        let (share, before) = self.shares[symbol as usize];
        self.state = (self.state >> self.precision) * u64::from(share) + within - u64::from(before);
        Ok(symbol)
    }
}
