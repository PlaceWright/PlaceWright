//! The one thing a host supplies to read a pack: fetching bytes from a location.

use std::fmt;
use std::sync::{Arc, Mutex};

use crate::encoding;
use crate::hash::Hash;
use crate::index::Piece;

/// Which bytes of a file to fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    /// `len` bytes from `start`: HTTP's `Range: bytes=<start>-<start + len - 1>`.
    At { start: u64, len: u64 },
    /// The last `len` bytes: HTTP's `Range: bytes=-<len>`.
    Last { len: u64 },
}

/// Why a fetch failed, as the host saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// There is no such file: HTTP 404, or no file on disk.
    NotFound,
    /// The host answered with another status that is not success.
    Status(u16),
    /// Fewer bytes came than the host said it would send.
    Truncated { expected: u64, got: u64 },
    /// The connection or the read failed.
    Failed(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::NotFound => write!(f, "not found"),
            FetchError::Status(status) => write!(f, "the host answered {status}"),
            FetchError::Truncated { expected, got } => {
                write!(f, "it was cut short: {got} of {expected} bytes came")
            }
            FetchError::Failed(why) => write!(f, "{why}"),
        }
    }
}

/// Where a fetch puts its answer. A host keeps it until the answer comes and sends
/// it from wherever it is, another thread included; the loader looks at each poll.
/// An answer sent after the loader gave up waiting is dropped.
///
/// The answer for a piece of a pack is checked and decompressed as it is sent, so on the
/// host's thread and not on that of whoever polls the loader.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    slot: Arc<Mutex<Option<Came>>>,
    piece: Option<Piece>,
}

/// What came of a fetch.
#[derive(Debug)]
pub(crate) enum Came {
    Answer(Answer),
    /// A piece, or what is wrong with the bytes that came for it.
    Piece(Result<Vec<u8>, Unsound>),
}

/// Why bytes are not the piece they were fetched for.
#[derive(Debug)]
pub(crate) enum Unsound {
    Short { got: u64 },
    Damaged(String),
}

/// What a fetch gives: the bytes, or why not.
pub type Answer = Result<Vec<u8>, FetchError>;

impl Reply {
    /// An empty reply.
    pub fn new() -> Reply {
        Reply::default()
    }

    /// An empty reply for a piece.
    pub(crate) fn for_piece(piece: Piece) -> Reply {
        Reply {
            slot: Arc::default(),
            piece: Some(piece),
        }
    }

    /// Gives the answer. Only the first is kept.
    pub fn send(&self, answer: Answer) {
        let came = match (answer, &self.piece) {
            (Ok(bytes), Some(piece)) => Came::Piece(read_piece(bytes, piece)),
            (answer, _) => Came::Answer(answer),
        };
        let mut slot = self
            .slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_none() {
            *slot = Some(came);
        }
    }

    /// The answer, once, if it has come.
    pub(crate) fn take(&self) -> Option<Came> {
        self.slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

/// A piece from the bytes that came for it, or for the whole file it is in.
fn read_piece(bytes: Vec<u8>, piece: &Piece) -> Result<Vec<u8>, Unsound> {
    let span = piece.offset.map(|start| Span::At {
        start,
        len: piece.stored_size,
    });
    let bytes = cut(bytes, span);
    let got = bytes.len() as u64;
    if got < piece.stored_size {
        return Err(Unsound::Short { got });
    }
    if got > piece.stored_size || Hash::of(&bytes) != piece.hash {
        return Err(Unsound::Damaged(
            "its bytes are not the ones the index names".to_owned(),
        ));
    }
    encoding::decode(bytes, piece.encoding, piece.size).map_err(Unsound::Damaged)
}

/// The span asked for, out of what came: a host that cannot serve spans sends the
/// whole file.
pub(crate) fn cut(bytes: Vec<u8>, span: Option<Span>) -> Vec<u8> {
    let len = bytes.len() as u64;
    match span {
        Some(Span::At { start, len: want }) if len > want && len >= start + want => {
            bytes[start as usize..(start + want) as usize].to_vec()
        }
        Some(Span::Last { len: want }) if len > want => bytes[(len - want) as usize..].to_vec(),
        _ => bytes,
    }
}

/// Fetches bytes. The host's one function, for files on disk, HTTP on a thread or
/// the browser's `fetch`.
///
/// `fetch` starts fetching `location`, or only `span` of it, and returns at once,
/// without waiting for any of it. When the answer comes, the host passes it to
/// `reply.send`. A span the host cannot serve as a span may be answered with the
/// whole file: the loader cuts the span out of it.
///
/// `location` is the pack's location joined to a path inside it with `/`: a URL for
/// HTTP, a path for a file.
pub trait Fetch {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply);

    /// Fetches what an earlier fetch failed to bring or is still at, by another way than it
    /// took where the host has one.
    fn fetch_again(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        self.fetch(location, span, reply);
    }
}
