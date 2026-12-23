//! Reading answers, from bytes that come a few at a time as from a network.

use std::io::Read;

use placewright_http1::{Answer, ReadError};

/// Gives at most `step` bytes a read.
struct Slowly<'b> {
    bytes: &'b [u8],
    step: usize,
}

impl Read for Slowly<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let most = self.step.min(buffer.len());
        self.bytes.read(&mut buffer[..most])
    }
}

/// Reads an answer, checking that it reads the same however its bytes come.
fn read(bytes: &[u8], most: u64) -> Result<(u16, Vec<u8>), ReadError> {
    let by = |step| {
        let answer = Answer::read_head(Slowly { bytes, step }, 1024)?;
        Ok((answer.status, answer.body(most)?))
    };
    let whole = by(usize::MAX);
    assert_eq!(by(1), whole);
    assert_eq!(by(7), whole);
    whole
}

fn is_too_long(answer: Result<(u16, Vec<u8>), ReadError>) -> bool {
    matches!(answer, Err(ReadError::Failed(why)) if why.contains("too long"))
}

#[test]
fn answers_are_read_by_length_by_chunks_and_to_the_close() {
    let by_length = b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello and more";
    assert_eq!(read(by_length, 5), Ok((200, b"hello".to_vec())));
    let part = b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 1-2/9\r\nContent-Length: 2\r\n\r\nab";
    assert_eq!(read(part, 5), Ok((206, b"ab".to_vec())));
    let chunked =
        b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x\r\nde\r\n0\r\n\r\n";
    assert_eq!(read(chunked, 5), Ok((404, b"abcde".to_vec())));
    let to_close = b"HTTP/1.0 503 Busy\r\n\r\nlater";
    assert_eq!(read(to_close, 5), Ok((503, b"later".to_vec())));
}

#[test]
fn a_body_longer_than_the_most_is_refused_however_it_is_sized() {
    for bytes in [
        &b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello"[..],
        b"HTTP/1.1 200 OK\r\ncontent-length: 18446744073709551615\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n",
        b"HTTP/1.1 200 OK\r\n\r\nhello",
    ] {
        assert!(is_too_long(read(bytes, 4)));
    }
    let endless_head = [&b"HTTP/1.1 200 OK\r\nx: "[..], &[b'x'; 20_000]].concat();
    assert!(is_too_long(read(&endless_head, 4)));
    let head = &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"[..];
    assert!(is_too_long(read(&[head, &[b'1'; 40_000]].concat(), 4)));
}

#[test]
fn an_answer_that_is_cut_short_or_is_none_is_an_error() {
    let short = b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhi";
    let cut = ReadError::CutShort {
        expected: 9,
        got: 2,
    };
    assert_eq!(read(short, 99), Err(cut));
    for bytes in [
        &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nab"[..],
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nno\r\n",
        b"HTTP/1.1 200 OK\r\ncontent-length: some\r\n\r\nhi",
        b"HTTP/1.1 200 OK\r\n",
        b"SSH-2.0\r\n\r\n",
        b"",
    ] {
        assert!(read(bytes, 99).is_err());
    }
}
