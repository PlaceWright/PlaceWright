//! Fetching a pack's files over plain HTTP, each fetch on a thread of its own.
//!
//! It speaks the least of HTTP/1.1 a static file host needs: one `GET` a connection,
//! with `Range` for a span, a body sized by `Content-Length`, cut into chunks, or
//! ended by the connection closing.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use placewright_pack::{Answer, Fetch, FetchError, Reply, Span};

/// How long connecting may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a read may wait for the next bytes. The loader has its own, longer limit
/// on the whole fetch.
pub const READ_TIMEOUT: Duration = Duration::from_secs(20);

/// The most a response's head may be.
const MAX_HEAD: usize = 64 * 1024;

/// A [`Fetch`] over HTTP: a location is an `http://` URL.
#[derive(Clone, Debug, Default)]
pub struct HttpFetch;

impl HttpFetch {
    pub fn new() -> HttpFetch {
        HttpFetch
    }
}

impl Fetch for HttpFetch {
    fn fetch(&mut self, location: &str, span: Option<Span>, reply: Reply) {
        let location = location.to_owned();
        let started = std::thread::Builder::new()
            .name("pack fetch".to_owned())
            .spawn({
                let reply = reply.clone();
                move || reply.send(get(&location, span))
            });
        if let Err(error) = started {
            reply.send(Err(FetchError::Failed(format!(
                "cannot start a fetch: {error}"
            ))));
        }
    }
}

/// The host, port and path of an `http://` URL.
fn parse_url(url: &str) -> Result<(String, u16, String), FetchError> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        FetchError::Failed(format!(
            "`{url}` is not an http:// URL; the native client reads packs over plain HTTP only"
        ))
    })?;
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse()
                .map_err(|_| FetchError::Failed(format!("`{url}` has a bad port")))?,
        ),
        None => (authority, 80),
    };
    Ok((host.to_owned(), port, path.to_owned()))
}

/// Fetches a URL, or a span of it.
pub fn get(url: &str, span: Option<Span>) -> Answer {
    let failed = |error: std::io::Error| FetchError::Failed(error.to_string());
    let (host, port, path) = parse_url(url)?;
    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(failed)?
        .next()
        .ok_or_else(|| FetchError::Failed(format!("cannot find `{host}`")))?;
    let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(failed)?;
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(failed)?;
    let range = match span {
        None => String::new(),
        Some(Span::At { start, len }) => {
            format!("Range: bytes={start}-{}\r\n", start + len.max(1) - 1)
        }
        Some(Span::Last { len }) => format!("Range: bytes=-{len}\r\n"),
    };
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\n{range}Connection: close\r\n\
         User-Agent: placewright\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).map_err(failed)?;

    let mut bytes = Vec::new();
    let mut buffer = [0; 16 * 1024];
    let head_end = loop {
        if let Some(at) = find(&bytes, b"\r\n\r\n") {
            break at;
        }
        if bytes.len() > MAX_HEAD {
            return Err(FetchError::Failed(
                "the response's head is too long".to_owned(),
            ));
        }
        match stream.read(&mut buffer).map_err(failed)? {
            0 => {
                return Err(FetchError::Failed(
                    "the host closed the connection".to_owned(),
                ))
            }
            n => bytes.extend_from_slice(&buffer[..n]),
        }
    };
    let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
    let mut body = bytes.split_off(head_end + 4);
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| FetchError::Failed("the response has no status".to_owned()))?;
    let header = |name: &str| {
        head.split("\r\n").skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    };
    let length: Option<u64> = header("content-length").and_then(|value| value.parse().ok());
    let chunked = header("transfer-encoding").is_some_and(|value| value.contains("chunked"));

    // Read to the end: the request asked for the connection to close after it.
    loop {
        if length.is_some_and(|length| body.len() as u64 >= length) {
            break;
        }
        match stream.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&buffer[..n]),
            Err(error) if length.is_some() || chunked => {
                return Err(FetchError::Failed(error.to_string()))
            }
            Err(_) => break,
        }
    }
    match status {
        200 | 206 => {}
        404 | 410 => return Err(FetchError::NotFound),
        other => return Err(FetchError::Status(other)),
    }
    if chunked {
        return unchunk(&body);
    }
    if let Some(length) = length {
        if (body.len() as u64) < length {
            return Err(FetchError::Truncated {
                expected: length,
                got: body.len() as u64,
            });
        }
        body.truncate(length as usize);
    }
    Ok(body)
}

fn find(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes
        .windows(needle.len())
        .position(|window| window == needle)
}

/// A body sent in chunks, put back together.
fn unchunk(mut body: &[u8]) -> Answer {
    let cut = || FetchError::Failed("the response's chunks are cut short".to_owned());
    let mut out = Vec::new();
    loop {
        let line_end = find(body, b"\r\n").ok_or_else(cut)?;
        let size_text = String::from_utf8_lossy(&body[..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| FetchError::Failed("a chunk's size is not a number".to_owned()))?;
        body = &body[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if body.len() < size + 2 {
            return Err(cut());
        }
        out.extend_from_slice(&body[..size]);
        body = &body[size + 2..];
    }
}
