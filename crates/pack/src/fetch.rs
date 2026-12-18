//! The one thing a host supplies to read a pack: fetching bytes from a location.

use std::fmt;
use std::sync::{Arc, Mutex};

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
#[derive(Clone, Debug, Default)]
pub struct Reply(Arc<Mutex<Option<Answer>>>);

/// What a fetch gives: the bytes, or why not.
pub type Answer = Result<Vec<u8>, FetchError>;

impl Reply {
    /// An empty reply.
    pub fn new() -> Reply {
        Reply::default()
    }

    /// Gives the answer. Only the first is kept.
    pub fn send(&self, answer: Answer) {
        let mut slot = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_none() {
            *slot = Some(answer);
        }
    }

    /// The answer, once, if it has come.
    pub(crate) fn take(&self) -> Option<Answer> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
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
}
