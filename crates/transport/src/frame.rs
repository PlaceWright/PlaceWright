//! The frame every message crosses in, and the [`Message`] trait payloads implement.
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | 0 | 1 | Protocol version, [`PROTOCOL_VERSION`] |
//! | 1 | 1 | Message kind, chosen by the [`Message`] type |
//! | 2 | 4 | Payload length `n`, unsigned, little-endian |
//! | 6 | `n` | Payload |
//! | 6 + `n` | 4 | CRC-32 (IEEE) of every byte before it, little-endian |
//!
//! The length comes first so a receiver can also cut frames out of a byte stream
//! ([`frame_len`]). The checksum is tested before anything else is believed.

use std::fmt;

/// The version byte every frame carries. A frame with another is rejected.
pub const PROTOCOL_VERSION: u8 = 1;

/// Bytes before the payload.
pub const HEADER_LEN: usize = 6;

/// Bytes a frame adds to its payload: the header and the checksum.
pub const FRAME_OVERHEAD: usize = HEADER_LEN + 4;

/// The largest payload a frame may carry. A frame claiming more is rejected before
/// anything is allocated for it.
pub const MAX_PAYLOAD: usize = 16 * 1024 * 1024;

/// Why a frame was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// Fewer bytes than the header and the length field call for.
    Truncated { expected: usize, actual: usize },
    /// More bytes than the length field calls for.
    TrailingBytes { expected: usize, actual: usize },
    /// The payload is larger than [`MAX_PAYLOAD`].
    TooLarge { size: usize, max: usize },
    /// The bytes do not match their checksum.
    Checksum { stored: u32, computed: u32 },
    /// A protocol version this build does not speak.
    Version(u8),
    /// A kind the message type does not know.
    UnknownKind(u8),
    /// The payload does not decode as its kind says.
    Payload(String),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Truncated { expected, actual } => {
                write!(f, "frame truncated: {actual} bytes of {expected}")
            }
            FrameError::TrailingBytes { expected, actual } => {
                write!(f, "frame has {actual} bytes where {expected} were expected")
            }
            FrameError::TooLarge { size, max } => {
                write!(f, "payload of {size} bytes is larger than {max}")
            }
            FrameError::Checksum { stored, computed } => {
                write!(
                    f,
                    "checksum mismatch: stored {stored:08x}, computed {computed:08x}"
                )
            }
            FrameError::Version(v) => write!(f, "unknown protocol version {v}"),
            FrameError::UnknownKind(k) => write!(f, "unknown message kind {k}"),
            FrameError::Payload(why) => write!(f, "bad payload: {why}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// A message that crosses the client-server boundary. One connection carries one
/// message type, usually an enum, whose variants each take a kind number.
pub trait Message: Sized {
    /// The kind byte for this message.
    fn kind(&self) -> u8;

    /// Writes the payload, without the frame.
    fn encode_payload(&self, out: &mut Writer);

    /// Reads a payload of the given kind. Fails with [`FrameError::UnknownKind`] or
    /// [`FrameError::Payload`].
    fn decode_payload(kind: u8, payload: &mut Reader<'_>) -> Result<Self, FrameError>;
}

/// Encodes a message as one frame. Fails only for a payload over [`MAX_PAYLOAD`].
pub fn encode<M: Message>(message: &M) -> Result<Vec<u8>, FrameError> {
    let mut out = Writer {
        bytes: vec![PROTOCOL_VERSION, message.kind(), 0, 0, 0, 0],
    };
    message.encode_payload(&mut out);
    let mut bytes = out.bytes;
    let size = bytes.len() - HEADER_LEN;
    if size > MAX_PAYLOAD {
        return Err(FrameError::TooLarge {
            size,
            max: MAX_PAYLOAD,
        });
    }
    bytes[2..HEADER_LEN].copy_from_slice(&(size as u32).to_le_bytes());
    let crc = crc32fast::hash(&bytes);
    bytes.extend_from_slice(&crc.to_le_bytes());
    Ok(bytes)
}

/// Checks one whole frame and decodes its message.
pub fn decode<M: Message>(frame: &[u8]) -> Result<M, FrameError> {
    let expected = match frame_len(frame)? {
        Some(len) => len,
        None => {
            return Err(FrameError::Truncated {
                expected: FRAME_OVERHEAD,
                actual: frame.len(),
            })
        }
    };
    if frame.len() < expected {
        return Err(FrameError::Truncated {
            expected,
            actual: frame.len(),
        });
    }
    if frame.len() > expected {
        return Err(FrameError::TrailingBytes {
            expected,
            actual: frame.len(),
        });
    }
    let (body, tail) = frame.split_at(expected - 4);
    let stored = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]);
    let computed = crc32fast::hash(body);
    if stored != computed {
        return Err(FrameError::Checksum { stored, computed });
    }
    if body[0] != PROTOCOL_VERSION {
        return Err(FrameError::Version(body[0]));
    }
    let mut reader = Reader {
        bytes: &body[HEADER_LEN..],
    };
    let message = M::decode_payload(body[1], &mut reader)?;
    if !reader.bytes.is_empty() {
        return Err(FrameError::Payload(format!(
            "{} bytes left after the message",
            reader.bytes.len()
        )));
    }
    Ok(message)
}

/// The whole length of the frame that starts these bytes, once its header has
/// arrived: `None` while fewer than [`HEADER_LEN`] bytes are there. For cutting frames
/// out of a byte stream. Fails for a length over [`MAX_PAYLOAD`].
pub fn frame_len(bytes: &[u8]) -> Result<Option<usize>, FrameError> {
    if bytes.len() < HEADER_LEN {
        return Ok(None);
    }
    let size = u32::from_le_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]) as usize;
    if size > MAX_PAYLOAD {
        return Err(FrameError::TooLarge {
            size,
            max: MAX_PAYLOAD,
        });
    }
    Ok(Some(size + FRAME_OVERHEAD))
}

/// Writes a payload. Numbers are little-endian; a string or byte run is its length as
/// a `u32`, then its bytes.
#[derive(Debug, Default)]
pub struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    /// An empty writer, for bytes that are not a frame's payload, such as a ticket.
    pub fn new() -> Writer {
        Writer { bytes: Vec::new() }
    }

    /// The bytes written.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn f32(&mut self, value: f32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn f64(&mut self, value: f64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn bytes(&mut self, value: &[u8]) {
        self.u32(value.len() as u32);
        self.bytes.extend_from_slice(value);
    }

    pub fn str(&mut self, value: &str) {
        self.bytes(value.as_bytes());
    }
}

/// Reads a payload written by [`Writer`]. Every read fails with
/// [`FrameError::Payload`] past the end.
#[derive(Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Reads bytes that are not a frame's payload, such as a ticket.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes }
    }

    /// How many bytes are left to read.
    pub fn remaining(&self) -> usize {
        self.bytes.len()
    }

    /// Takes the next `n` bytes as they are.
    pub fn fixed<const N: usize>(&mut self) -> Result<[u8; N], FrameError> {
        self.array()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], FrameError> {
        if self.bytes.len() < n {
            return Err(FrameError::Payload(format!(
                "wanted {n} bytes, {} left",
                self.bytes.len()
            )));
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], FrameError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    pub fn u8(&mut self) -> Result<u8, FrameError> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Result<u32, FrameError> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64, FrameError> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn f32(&mut self) -> Result<f32, FrameError> {
        self.array().map(f32::from_le_bytes)
    }

    pub fn f64(&mut self) -> Result<f64, FrameError> {
        self.array().map(f64::from_le_bytes)
    }

    pub fn bytes(&mut self) -> Result<&'a [u8], FrameError> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    pub fn str(&mut self) -> Result<&'a str, FrameError> {
        let bytes = self.bytes()?;
        std::str::from_utf8(bytes).map_err(|_| FrameError::Payload("string is not UTF-8".into()))
    }
}
