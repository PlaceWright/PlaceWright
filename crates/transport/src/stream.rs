//! The reliable channel as one byte stream, the same over QUIC and WebTransport.
//!
//! - The client opens the stream and first writes [`PREAMBLE`], so the server sees the
//!   stream before the client has anything to say.
//! - Each message is its length as a `u32`, little-endian, then its bytes. The stream
//!   carries messages, not frames, so any bytes sent arrive as sent.
//! - Over WebTransport, a closing end writes a close record last, before it finishes
//!   the stream: [`CLOSE_MARK`] in place of a length, the code as a `u32`, the reason's
//!   length as a `u32` and the reason in UTF-8, at most [`MAX_REASON`] bytes. A server
//!   cannot hand a browser a code and a reason any other way (see
//!   `.claude/docs/design/quic-and-webtransport.md`, "WebTransport").
//! - A relay between two ends writes a hop record now and then: [`HOP_MARK`] in place of
//!   a length, then an `f32`, the seconds a message takes over the path on its far side
//!   and back. The end that reads it adds that to its own path's.
//!
//! [`StreamDecoder`] cuts messages out of whatever pieces the stream arrives in, so a
//! native end and a browser read it with the same code.

use crate::{FRAME_OVERHEAD, MAX_PAYLOAD};

/// What a client writes first on the reliable stream.
pub const PREAMBLE: [u8; 4] = *b"PWR1";

/// The largest reliable message: a whole frame of the largest payload.
pub const MAX_MESSAGE: usize = MAX_PAYLOAD + FRAME_OVERHEAD;

/// Stands in place of a length to start a close record.
pub const CLOSE_MARK: u32 = u32::MAX;

/// Stands in place of a length to start a hop record.
pub const HOP_MARK: u32 = u32::MAX - 1;

/// The longest reason a close record carries, in bytes: what WebTransport's own close
/// carries.
pub const MAX_REASON: usize = 1024;

// A real length never meets the mark.
const _: () = assert!(MAX_MESSAGE < HOP_MARK as usize);

/// The hop record for a path that takes `seconds` there and back.
pub fn hop_record(seconds: f64) -> [u8; 8] {
    let mut record = [0; 8];
    record[..4].copy_from_slice(&HOP_MARK.to_le_bytes());
    record[4..].copy_from_slice(&(seconds as f32).to_le_bytes());
    record
}

/// The longest a hop record says, in seconds: a relay closes a path before that.
const MOST_HOP: f32 = 60.0;

/// The four bytes that go before a message of `len` bytes.
pub fn message_header(len: usize) -> [u8; 4] {
    (len as u32).to_le_bytes()
}

/// A reason cut to at most `most` bytes, on a character's boundary.
pub fn cut_reason(reason: &str, most: usize) -> &str {
    if reason.len() <= most {
        return reason;
    }
    let mut end = most;
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    &reason[..end]
}

/// The close record for a code and a reason, the reason cut to [`MAX_REASON`].
pub fn close_record(code: u32, reason: &str) -> Vec<u8> {
    let reason = cut_reason(reason, MAX_REASON);
    let mut record = Vec::with_capacity(12 + reason.len());
    record.extend_from_slice(&CLOSE_MARK.to_le_bytes());
    record.extend_from_slice(&code.to_le_bytes());
    record.extend_from_slice(&(reason.len() as u32).to_le_bytes());
    record.extend_from_slice(reason.as_bytes());
    record
}

/// What a [`StreamDecoder`] cut out.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Message(Vec<u8>),
    /// A relay's hop record: how long its far side takes there and back, in seconds.
    Hop(f64),
    /// The other end's close record: it is closing with this code and reason.
    Close {
        code: u32,
        reason: String,
    },
}

/// Cuts messages, and a close record if it is allowed, out of a stream's bytes.
#[derive(Debug)]
pub struct StreamDecoder {
    buffer: Vec<u8>,
    /// The largest message taken.
    largest: usize,
    close_records: bool,
    closed: bool,
}

impl StreamDecoder {
    /// A decoder at the start of a stream (after the preamble). `close_records` says
    /// whether the other end may end with a close record, as it does over
    /// WebTransport.
    pub fn new(close_records: bool) -> StreamDecoder {
        StreamDecoder {
            buffer: Vec::new(),
            largest: MAX_MESSAGE,
            close_records,
            closed: false,
        }
    }

    /// Has it take no message larger than `largest` bytes, where the other end is known to
    /// send none: what has come of a message is held until it is whole.
    pub fn taking_at_most(self, largest: usize) -> StreamDecoder {
        StreamDecoder {
            largest: largest.min(MAX_MESSAGE),
            ..self
        }
    }

    /// Takes the next bytes of the stream and returns what they complete. An error is
    /// why the stream breaks the rules; the connection is then closed with
    /// [`PROTOCOL`](crate::close::PROTOCOL).
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Piece>, &'static str> {
        if self.closed && !bytes.is_empty() {
            return Err("bytes after the close");
        }
        self.buffer.extend_from_slice(bytes);
        let mut pieces = Vec::new();
        let mut at = 0;
        loop {
            let rest = &self.buffer[at..];
            let Some(head) = rest.get(..4) else { break };
            let length = u32::from_le_bytes(head.try_into().expect("four bytes"));
            if length == CLOSE_MARK && self.close_records {
                let Some(fixed) = rest.get(4..12) else { break };
                let code = u32::from_le_bytes(fixed[..4].try_into().expect("four bytes"));
                let size = u32::from_le_bytes(fixed[4..].try_into().expect("four bytes")) as usize;
                if size > MAX_REASON {
                    return Err("a close reason over the size limit");
                }
                let Some(reason) = rest.get(12..12 + size) else {
                    break;
                };
                let reason = String::from_utf8_lossy(reason).into_owned();
                if rest.len() > 12 + size {
                    return Err("bytes after the close");
                }
                pieces.push(Piece::Close { code, reason });
                self.closed = true;
                at = self.buffer.len();
                break;
            }
            if length == HOP_MARK {
                let Some(seconds) = rest.get(4..8) else { break };
                let seconds = f32::from_le_bytes(seconds.try_into().expect("four bytes"));
                if !(0.0..=MOST_HOP).contains(&seconds) {
                    return Err("a hop that takes no such time");
                }
                pieces.push(Piece::Hop(f64::from(seconds)));
                at += 8;
                continue;
            }
            let length = length as usize;
            if length > self.largest {
                return Err("a message over the size limit");
            }
            let Some(message) = rest.get(4..4 + length) else {
                break;
            };
            pieces.push(Piece::Message(message.to_vec()));
            at += 4 + length;
        }
        self.buffer.drain(..at);
        Ok(pieces)
    }

    /// Says the other end finished the stream. An error if it did so inside a message.
    pub fn finish(&self) -> Result<(), &'static str> {
        if self.buffer.is_empty() {
            Ok(())
        } else {
            Err("the stream ended inside a message")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(messages: &[&[u8]], close: Option<(u32, &str)>) -> Vec<u8> {
        let mut bytes = Vec::new();
        for message in messages {
            bytes.extend_from_slice(&message_header(message.len()));
            bytes.extend_from_slice(message);
        }
        if let Some((code, reason)) = close {
            bytes.extend(close_record(code, reason));
        }
        bytes
    }

    #[test]
    fn messages_and_a_close_come_out_whatever_the_pieces() {
        let bytes = stream(&[b"one", b"", b"three"], Some((7, "bye")));
        for size in [1, 2, 3, 5, 64] {
            let mut decoder = StreamDecoder::new(true);
            let mut pieces = Vec::new();
            for chunk in bytes.chunks(size) {
                pieces.extend(decoder.push(chunk).unwrap());
            }
            decoder.finish().unwrap();
            assert_eq!(
                pieces,
                [
                    Piece::Message(b"one".to_vec()),
                    Piece::Message(Vec::new()),
                    Piece::Message(b"three".to_vec()),
                    Piece::Close {
                        code: 7,
                        reason: "bye".to_owned()
                    },
                ]
            );
        }
    }

    #[test]
    fn what_breaks_the_rules_is_an_error() {
        let mut decoder = StreamDecoder::new(true);
        decoder.push(&message_header(3)[..2]).unwrap();
        assert!(decoder.finish().is_err(), "an end inside a message");

        let mut decoder = StreamDecoder::new(true);
        let mut after = stream(&[], Some((0, "")));
        after.push(1);
        assert!(decoder.push(&after).is_err(), "bytes after the close");

        let mut decoder = StreamDecoder::new(false);
        assert!(
            decoder.push(&stream(&[], Some((0, "")))).is_err(),
            "a close record where none is allowed reads as a length over the limit"
        );

        let mut decoder = StreamDecoder::new(true).taking_at_most(5);
        decoder.push(&stream(&[b"fives"], None)).unwrap();
        // The length alone is enough to refuse it.
        assert!(decoder.push(&message_header(6)).is_err(), "over its own");

        let mut decoder = StreamDecoder::new(true);
        let mut long = CLOSE_MARK.to_le_bytes().to_vec();
        long.extend(0u32.to_le_bytes());
        long.extend(((MAX_REASON + 1) as u32).to_le_bytes());
        assert!(decoder.push(&long).is_err(), "a reason over the limit");
    }

    #[test]
    fn a_hop_is_read_between_messages() {
        let mut bytes = stream(&[b"one"], None);
        bytes.extend(hop_record(0.25));
        bytes.extend(stream(&[b"two"], None));
        for size in [1, 64] {
            let mut decoder = StreamDecoder::new(false);
            let chunks = bytes.chunks(size);
            let pieces: Vec<Piece> = chunks.flat_map(|c| decoder.push(c).unwrap()).collect();
            let one = Piece::Message(b"one".to_vec());
            let two = Piece::Message(b"two".to_vec());
            assert_eq!(pieces, [one, Piece::Hop(0.25), two]);
        }
        for wrong in [-1.0, 1e9, f64::NAN] {
            let mut decoder = StreamDecoder::new(false);
            assert!(decoder.push(&hop_record(wrong)).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_long_reason_is_cut_on_a_character() {
        let reason = "é".repeat(MAX_REASON);
        let record = close_record(1, &reason);
        let mut decoder = StreamDecoder::new(true);
        let [Piece::Close { reason: cut, .. }] = &decoder.push(&record).unwrap()[..] else {
            panic!("one close");
        };
        assert_eq!(cut.len(), MAX_REASON);
        assert!(reason.starts_with(cut.as_str()));
        assert_eq!(cut_reason("abc", 2), "ab");
    }
}
