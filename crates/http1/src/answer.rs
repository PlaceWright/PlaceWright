//! Reading an answer.

use std::fmt;
use std::io::{ErrorKind, Read};

/// The most bytes of the line that gives a chunk's size.
const MOST_CHUNK_LINE: usize = 4 * 1024;

const TOO_LONG: &str = "the answer is too long";
const MID_CHUNK: &str = "the answer ended in the middle of a chunk";

/// Why an answer could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The connection ended with fewer bytes of the body than its `Content-Length`.
    CutShort { expected: u64, got: u64 },
    /// Anything else, in words.
    Failed(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::CutShort { .. } => f.write_str("the answer ended before its length"),
            ReadError::Failed(why) => f.write_str(why),
        }
    }
}

fn failed(why: impl Into<String>) -> ReadError {
    ReadError::Failed(why.into())
}

/// An answer whose head has been read and whose body has not.
pub struct Answer<S> {
    /// The status, as 200.
    pub status: u16,
    from: Incoming<S>,
    length: Option<u64>,
    chunked: bool,
}

impl<S: Read> Answer<S> {
    /// Reads an answer's head from a stream: its status line and its headers, at most
    /// about `most` bytes of them.
    pub fn read_head(stream: S, most: usize) -> Result<Answer<S>, ReadError> {
        let mut from = Incoming {
            stream,
            bytes: Vec::new(),
            taken: 0,
        };
        let head_end = loop {
            if let Some(at) = find(from.waiting(), b"\r\n\r\n") {
                break at;
            }
            if from.waiting().len() > most {
                return Err(failed("the answer's head is too long"));
            }
            if !from.more()? {
                return Err(failed("the connection closed before an answer"));
            }
        };
        let head = String::from_utf8_lossy(&from.waiting()[..head_end]).into_owned();
        from.taken += head_end + 4;

        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or_default();
        let status = status_line
            .strip_prefix("HTTP/1.")
            .and_then(|rest| rest.get(2..5))
            .and_then(|code| code.parse::<u16>().ok())
            .ok_or_else(|| failed(format!("not an HTTP answer: `{status_line}`")))?;
        let mut length = None;
        let mut chunked = false;
        for (name, value) in lines.filter_map(|line| line.split_once(':')) {
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                let bad = |_| failed(format!("a bad Content-Length: `{value}`"));
                length = Some(value.parse::<u64>().map_err(bad)?);
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                chunked = value.eq_ignore_ascii_case("chunked");
            }
        }
        Ok(Answer {
            status,
            from,
            length,
            chunked,
        })
    }

    /// Reads the body, at most `most` bytes of it: a longer one is an error, found
    /// before more than that is kept.
    pub fn body(mut self, most: u64) -> Result<Vec<u8>, ReadError> {
        if self.chunked {
            return self.from.chunks(most);
        }
        if let Some(length) = self.length {
            let size = usize::try_from(length)
                .ok()
                .filter(|_| length <= most)
                .ok_or_else(|| failed(TOO_LONG))?;
            while self.from.waiting().len() < size {
                if !self.from.more()? {
                    return Err(ReadError::CutShort {
                        expected: length,
                        got: self.from.waiting().len() as u64,
                    });
                }
            }
            let mut body = self.from.rest();
            body.truncate(size);
            return Ok(body);
        }
        loop {
            if self.from.waiting().len() as u64 > most {
                return Err(failed(TOO_LONG));
            }
            if !self.from.more()? {
                return Ok(self.from.rest());
            }
        }
    }
}

/// What has come of a stream, with the bytes already used at its front.
struct Incoming<S> {
    stream: S,
    bytes: Vec<u8>,
    taken: usize,
}

impl<S: Read> Incoming<S> {
    /// The bytes that have come and are not used yet.
    fn waiting(&self) -> &[u8] {
        &self.bytes[self.taken..]
    }

    /// All of [`Incoming::waiting`], to keep.
    fn rest(mut self) -> Vec<u8> {
        self.bytes.drain(..self.taken);
        self.bytes
    }

    /// Reads what comes next: `false` at the stream's end. A TLS connection that ends
    /// without saying so ends the same as one that does: the length of the body is what
    /// is checked.
    fn more(&mut self) -> Result<bool, ReadError> {
        self.bytes.drain(..self.taken);
        self.taken = 0;
        let mut buffer = [0; 16 * 1024];
        loop {
            match self.stream.read(&mut buffer) {
                Ok(read) => {
                    self.bytes.extend_from_slice(&buffer[..read]);
                    return Ok(read > 0);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(false),
                Err(error) => return Err(failed(format!("cannot read the answer: {error}"))),
            }
        }
    }

    /// A body sent in chunks, put back together.
    fn chunks(mut self, most: u64) -> Result<Vec<u8>, ReadError> {
        let mut body = Vec::new();
        loop {
            let line_end = loop {
                if let Some(at) = find(self.waiting(), b"\r\n") {
                    break at;
                }
                if self.waiting().len() > MOST_CHUNK_LINE {
                    return Err(failed("a chunk's size is too long"));
                }
                if !self.more()? {
                    return Err(failed(MID_CHUNK));
                }
            };
            let line = String::from_utf8_lossy(&self.waiting()[..line_end]);
            let size_text = line.split(';').next().unwrap_or_default().trim();
            let size = u64::from_str_radix(size_text, 16)
                .map_err(|_| failed(format!("a bad chunk size: `{size_text}`")))?;
            if size == 0 {
                return Ok(body);
            }
            let start = line_end + 2;
            // The chunk's bytes and the line break after them.
            let end = usize::try_from(size)
                .ok()
                .filter(|_| size <= most - body.len() as u64)
                .and_then(|size| size.checked_add(start + 2))
                .ok_or_else(|| failed(TOO_LONG))?;
            while self.waiting().len() < end {
                if !self.more()? {
                    return Err(failed(MID_CHUNK));
                }
            }
            body.extend_from_slice(&self.waiting()[start..end - 2]);
            self.taken += end;
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
