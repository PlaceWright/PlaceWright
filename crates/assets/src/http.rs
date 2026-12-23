//! Fetching a pack's files over plain HTTP, each fetch on a thread of its own.
//!
//! It speaks the least of HTTP/1.1 a static file host needs, through
//! `placewright_http1`: one `GET` a connection, with `Range` for a span.

use std::io::Write;
use std::time::Duration;

use placewright_http1::ReadError;
use placewright_pack::{Answer, Fetch, FetchError, Reply, Span};

/// How long connecting may take.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a read or a write may wait for the next bytes. The loader has its own,
/// longer limit on the whole fetch.
pub const READ_TIMEOUT: Duration = Duration::from_secs(20);

/// The most a response's head may be.
const MOST_HEAD: usize = 64 * 1024;

/// The most a response's body may be: 4 GiB. A host may answer a span with the whole of
/// a pack laid out as one file, so it is as large as such a pack can be when attached to
/// a Windows program, and far more than comes in the time the loader waits.
const MOST_BODY: u64 = 4 << 30;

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
fn parse_url(url: &str) -> Result<(&str, u16, &str), String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        format!("`{url}` is not an http:// URL; the native client reads packs over plain HTTP only")
    })?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let wrong = |why: &str| format!("`{url}` is not a pack's address: {why}");
    let (host, port) = placewright_http1::split_authority(authority).map_err(wrong)?;
    let port = match port {
        Some(port) => placewright_http1::read_port(port).map_err(wrong)?,
        None => 80,
    };
    Ok((host, port, if path.is_empty() { "/" } else { path }))
}

/// Fetches a URL, or a span of it.
pub fn get(url: &str, span: Option<Span>) -> Answer {
    let (host, port, path) = parse_url(url).map_err(FetchError::Failed)?;
    let authority = placewright_http1::authority(host, port);
    let mut stream = placewright_http1::connect(
        host,
        port,
        &format_args!("http://{authority}"),
        CONNECT_TIMEOUT,
        READ_TIMEOUT,
    )
    .map_err(FetchError::Failed)?;
    let mut headers = vec![("User-Agent", "placewright".to_owned())];
    match span {
        None => {}
        Some(Span::At { start, len }) => {
            let last = start.saturating_add(len.max(1) - 1);
            headers.push(("Range", format!("bytes={start}-{last}")));
        }
        Some(Span::Last { len }) => headers.push(("Range", format!("bytes=-{len}"))),
    }
    let request = placewright_http1::request_head("GET", &authority, path, &headers);
    stream
        .write_all(request.as_bytes())
        .map_err(|error| FetchError::Failed(format!("cannot send the request: {error}")))?;

    let answer = placewright_http1::Answer::read_head(stream, MOST_HEAD).map_err(unread)?;
    match answer.status {
        200 | 206 => answer.body(MOST_BODY).map_err(unread),
        404 | 410 => Err(FetchError::NotFound),
        other => Err(FetchError::Status(other)),
    }
}

fn unread(error: ReadError) -> FetchError {
    match error {
        ReadError::CutShort { expected, got } => FetchError::Truncated { expected, got },
        ReadError::Failed(why) => FetchError::Failed(why),
    }
}
