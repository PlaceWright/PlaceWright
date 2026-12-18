//! A client's end of the coordinator's API: a small HTTP/1.1 client over `rustls`
//! that trusts the game key, and the [`CoordinatorLink`] that asks through it on a
//! thread of its own.
//!
//! It speaks only what the coordinator answers with: one request to a connection,
//! closed after the answer; a body sized by `Content-Length`, sent in chunks, or
//! ended by the close. It is not a general HTTP client.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use placewright_login::GuestKey;
use placewright_roles::{CoordinatorLink, GameId, Joined, PlaceId, ServerId, UserId};
use rustls::pki_types::ServerName;

use crate::api;
use crate::{trust, GamePublicKey, KeyPin};

/// How long a connect to the coordinator waits.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a request waits for its answer. A join that starts a server waits for
/// the server to load its place.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
/// The most bytes of an answer's head, and of its body.
const MOST_HEAD: usize = 16 * 1024;
const MOST_BODY: usize = 1024 * 1024;

/// Where a coordinator is: `https://<host>[:<port>]`, or `http://` for one on this
/// machine. The host is a name, an IPv4 address or an IPv6 address in brackets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoordinatorUrl {
    /// Whether it is HTTPS.
    pub secure: bool,
    /// The host, without brackets.
    pub host: String,
    pub port: u16,
}

impl CoordinatorUrl {
    /// Reads an address, with or without a `/` at the end. Plain `http://` is taken
    /// only for this machine: `localhost`, `127.0.0.1` and the like, or `[::1]`.
    pub fn parse(text: &str) -> Result<CoordinatorUrl, String> {
        let wrong = |why: &str| format!("`{text}` is not a coordinator address: {why}");
        let (secure, rest) = if let Some(rest) = text.strip_prefix("https://") {
            (true, rest)
        } else if let Some(rest) = text.strip_prefix("http://") {
            (false, rest)
        } else {
            return Err(wrong("it must start with https://"));
        };
        let authority = rest.strip_suffix('/').unwrap_or(rest);
        if authority.contains('/') {
            return Err(wrong("it must have no path"));
        }
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (host, after) = bracketed.split_once(']').ok_or_else(|| wrong("no `]`"))?;
            host.parse::<std::net::Ipv6Addr>()
                .map_err(|_| wrong("not an IPv6 address in the brackets"))?;
            (host, after.strip_prefix(':'))
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            }
        };
        let valid = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == ':';
        if host.is_empty() || !host.chars().all(valid) {
            return Err(wrong("the host is not a name or an address"));
        }
        let port = match port {
            Some(port) => port
                .parse::<u16>()
                .ok()
                .filter(|&port| port != 0)
                .ok_or_else(|| wrong("the port is not a number from 1 to 65535"))?,
            None if secure => 443,
            None => 80,
        };
        let url = CoordinatorUrl {
            secure,
            host: host.to_owned(),
            port,
        };
        if !secure && !url.on_this_machine() {
            return Err(wrong(
                "plain http:// is only for a coordinator on this machine; use https://",
            ));
        }
        Ok(url)
    }

    /// Whether the host names this machine.
    fn on_this_machine(&self) -> bool {
        self.host.eq_ignore_ascii_case("localhost")
            || self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    /// The `Host` header's value.
    pub(crate) fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

impl std::fmt::Display for CoordinatorUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(f, "{scheme}://{}", self.authority())
    }
}

/// Makes requests of one coordinator, each on a connection of its own. A request
/// waits for its answer, so a game makes them on a thread of their own, as
/// [`HttpsCoordinator`] does.
#[derive(Clone)]
pub struct HttpsClient {
    url: CoordinatorUrl,
    /// `None` for plain HTTP.
    tls: Option<Arc<rustls::ClientConfig>>,
}

impl HttpsClient {
    /// A client of the coordinator at `url`, which trusts the coordinator only if it
    /// holds the game key `key`. A plain `http://` address needs no key.
    pub fn new(url: CoordinatorUrl, key: Option<GamePublicKey>) -> Result<HttpsClient, String> {
        HttpsClient::pinned(url, key.map(KeyPin::Key))
    }

    /// A client of the coordinator at `url`, which trusts the coordinator only if it
    /// holds the key pinned: the game key, or the key a join code's fingerprint names.
    pub fn pinned(url: CoordinatorUrl, pin: Option<KeyPin>) -> Result<HttpsClient, String> {
        let tls = match (url.secure, pin) {
            (true, Some(pin)) => Some(trust::pinned_client_config(pin)?),
            (true, None) => return Err("an https:// coordinator needs the game key".to_owned()),
            (false, _) => None,
        };
        Ok(HttpsClient { url, tls })
    }

    pub fn url(&self) -> &CoordinatorUrl {
        &self.url
    }

    /// Makes one request and waits for the answer: its status and its body.
    pub fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<(u16, Vec<u8>), String> {
        let stream = self.connect()?;
        let head = request_head(method, &self.url.authority(), path, body);
        match &self.tls {
            None => exchange(stream, &head, body),
            Some(config) => {
                let name = ServerName::try_from(self.url.host.clone())
                    .map_err(|_| format!("`{}` is not a host name", self.url.host))?;
                let connection = rustls::ClientConnection::new(Arc::clone(config), name)
                    .map_err(|error| error.to_string())?;
                exchange(rustls::StreamOwned::new(connection, stream), &head, body)
            }
        }
        .map_err(|error| format!("{}: {error}", self.url))
    }

    fn connect(&self) -> Result<TcpStream, String> {
        let addresses = (self.url.host.as_str(), self.url.port)
            .to_socket_addrs()
            .map_err(|error| format!("cannot find `{}`: {error}", self.url.host))?;
        let mut last = format!("`{}` has no address", self.url.host);
        for address in addresses {
            match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                Ok(stream) => {
                    let set = stream
                        .set_read_timeout(Some(ANSWER_TIMEOUT))
                        .and_then(|()| stream.set_write_timeout(Some(ANSWER_TIMEOUT)))
                        .and_then(|()| stream.set_nodelay(true));
                    set.map_err(|error| error.to_string())?;
                    return Ok(stream);
                }
                Err(error) => last = format!("cannot connect to {}: {error}", self.url),
            }
        }
        Err(last)
    }

    /// Sends a frame of `placewright_login::wire` to the coordinator, and returns
    /// the frame it answers with.
    pub fn exchange(&self, request: &[u8]) -> Result<Vec<u8>, String> {
        match self.request("POST", api::JOIN, Some(request))? {
            (200, answer) => Ok(answer),
            (status, _) => Err(format!(
                "the coordinator at {} answered with status {status}",
                self.url
            )),
        }
    }

    /// Logs in as the guest `key` is and asks to join `place` of `game`: asks for a
    /// challenge, then joins with the proof. Waits for both answers. An error is
    /// words for the player.
    pub fn join(&self, key: &GuestKey, game: GameId, place: PlaceId) -> Joined {
        let unreachable = |why: String| format!("Cannot reach the game's server: {why}");
        let answer = self
            .exchange(&placewright_login::challenge_request(game))
            .map_err(unreachable)?;
        let challenge = placewright_login::read_challenge(&answer)?;
        let request = placewright_login::join_request(key, game, place, &challenge);
        let answer = self.exchange(&request).map_err(unreachable)?;
        placewright_login::read_joined(&answer)
    }
}

fn request_head(method: &str, authority: &str, path: &str, body: Option<&[u8]>) -> String {
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n");
    if let Some(body) = body {
        head.push_str(&format!(
            "Content-Type: application/octet-stream\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    head.push_str("\r\n");
    head
}

/// Sends a request on a stream and reads the answer.
fn exchange(
    mut stream: impl Read + Write,
    head: &str,
    body: Option<&[u8]>,
) -> Result<(u16, Vec<u8>), String> {
    let mut request = head.as_bytes().to_vec();
    request.extend_from_slice(body.unwrap_or_default());
    stream
        .write_all(&request)
        .and_then(|()| stream.flush())
        .map_err(|error| send_failed(&error))?;
    read_answer(&mut stream)
}

/// Words for a request that could not be sent. The TLS handshake runs on the first
/// write, so a server refused by its certificate is found here.
fn send_failed(error: &std::io::Error) -> String {
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
    {
        // Our own reason reads as words, not as rustls's debug form.
        Some(rustls::Error::InvalidCertificate(rustls::CertificateError::Other(why))) => {
            format!("the server is refused: {}", why.0)
        }
        Some(tls) => format!("the secure connection failed: {tls}"),
        None => format!("cannot send the request: {error}"),
    }
}

/// Reads an answer: the status line, the headers and the body.
fn read_answer(stream: &mut impl Read) -> Result<(u16, Vec<u8>), String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut ended = false;
    let head_end = loop {
        if let Some(at) = find(&buffer, b"\r\n\r\n") {
            break at;
        }
        if buffer.len() > MOST_HEAD {
            return Err("the answer's head is too long".to_owned());
        }
        let read = read_some(stream, &mut chunk)?;
        if read == 0 {
            return Err("the connection closed before an answer".to_owned());
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = std::str::from_utf8(&buffer[..head_end])
        .map_err(|_| "the answer's head is not text".to_owned())?
        .to_owned();
    let mut rest = buffer[head_end + 4..].to_vec();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or_default();
    let status = status_line
        .strip_prefix("HTTP/1.")
        .and_then(|rest| rest.get(2..5))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| format!("not an HTTP answer: `{status_line}`"))?;
    let mut length = None;
    let mut chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            length = Some(
                value
                    .parse::<usize>()
                    .map_err(|_| format!("a bad Content-Length: `{value}`"))?,
            );
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = value.eq_ignore_ascii_case("chunked");
        }
    }
    let mut more = |rest: &mut Vec<u8>, ended: &mut bool| -> Result<(), String> {
        if rest.len() > MOST_BODY + MOST_HEAD {
            return Err("the answer is too long".to_owned());
        }
        let read = read_some(stream, &mut chunk)?;
        if read == 0 {
            *ended = true;
        }
        rest.extend_from_slice(&chunk[..read]);
        Ok(())
    };
    let body = if chunked {
        let mut body = Vec::new();
        loop {
            let Some(line_end) = find(&rest, b"\r\n") else {
                if ended {
                    return Err("the answer ended in the middle of a chunk".to_owned());
                }
                more(&mut rest, &mut ended)?;
                continue;
            };
            let size_text = std::str::from_utf8(&rest[..line_end]).unwrap_or_default();
            let size_text = size_text.split(';').next().unwrap_or_default().trim();
            let size = usize::from_str_radix(size_text, 16)
                .map_err(|_| format!("a bad chunk size: `{size_text}`"))?;
            if size == 0 {
                break body;
            }
            if body.len() + size > MOST_BODY {
                return Err("the answer is too long".to_owned());
            }
            while rest.len() < line_end + 2 + size + 2 {
                if ended {
                    return Err("the answer ended in the middle of a chunk".to_owned());
                }
                more(&mut rest, &mut ended)?;
            }
            body.extend_from_slice(&rest[line_end + 2..line_end + 2 + size]);
            rest.drain(..line_end + 2 + size + 2);
        }
    } else if let Some(length) = length {
        if length > MOST_BODY {
            return Err("the answer is too long".to_owned());
        }
        while rest.len() < length {
            if ended {
                return Err("the answer ended before its length".to_owned());
            }
            more(&mut rest, &mut ended)?;
        }
        rest.truncate(length);
        rest
    } else {
        while !ended {
            more(&mut rest, &mut ended)?;
        }
        rest
    };
    Ok((status, body))
}

/// Reads what has arrived. A TLS connection that ends without saying so ends the
/// same as one that does: the length of the body is what is checked.
fn read_some(stream: &mut impl Read, chunk: &mut [u8]) -> Result<usize, String> {
    match stream.read(chunk) {
        Ok(read) => Ok(read),
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(0),
        Err(error) => Err(format!("cannot read the answer: {error}")),
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// The coordinator's API, asked on a thread of its own: an ask returns at once and
/// its answer is polled for, so no frame waits on the network. It logs in as the
/// guest its key is.
pub struct HttpsCoordinator {
    asks: mpsc::Sender<(GameId, PlaceId)>,
    answers: mpsc::Receiver<Joined>,
}

impl HttpsCoordinator {
    /// Starts the thread that asks `client`'s coordinator, as the guest `key` is.
    pub fn new(client: HttpsClient, key: GuestKey) -> Result<HttpsCoordinator, String> {
        let (asks, asked) = mpsc::channel::<(GameId, PlaceId)>();
        let (answer, answers) = mpsc::channel();
        std::thread::Builder::new()
            .name("placewright-coordinator".to_owned())
            .spawn(move || {
                // Ends when the link is dropped, after the ask it is on.
                for (game, place) in asked {
                    if answer.send(client.join(&key, game, place)).is_err() {
                        return;
                    }
                }
            })
            .map_err(|error| format!("cannot start a thread for the coordinator: {error}"))?;
        Ok(HttpsCoordinator { asks, answers })
    }
}

impl CoordinatorLink for HttpsCoordinator {
    fn ask_join(&mut self, game: GameId, place: PlaceId) {
        // The thread ends only when this is dropped.
        let _ = self.asks.send((game, place));
    }

    fn poll_join(&mut self) -> Option<Joined> {
        self.answers.try_recv().ok()
    }

    /// The game server tells the coordinator of the leave itself: a client has
    /// nothing to wait for.
    fn poll_left(&mut self, _: GameId, _: ServerId, _: UserId) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinator_addresses_are_read() {
        let url = CoordinatorUrl::parse("https://example.org:8443/").unwrap();
        assert_eq!(
            url,
            CoordinatorUrl {
                secure: true,
                host: "example.org".to_owned(),
                port: 8443
            }
        );
        assert_eq!(
            CoordinatorUrl::parse("https://example.org").unwrap().port,
            443
        );
        let v6 = CoordinatorUrl::parse("https://[::1]:9").unwrap();
        assert_eq!((v6.host.as_str(), v6.port), ("::1", 9));
        assert_eq!(v6.to_string(), "https://[::1]:9");
        assert!(CoordinatorUrl::parse("http://127.0.0.1:80").is_ok());
        assert!(CoordinatorUrl::parse("http://localhost:80").is_ok());
        assert!(CoordinatorUrl::parse("http://example.org").is_err());
        assert!(CoordinatorUrl::parse("http://10.0.0.1:80").is_err());
        assert!(CoordinatorUrl::parse("ftp://example.org").is_err());
        assert!(CoordinatorUrl::parse("https://example.org:0").is_err());
        assert!(CoordinatorUrl::parse("https://example.org/v1").is_err());
        assert!(CoordinatorUrl::parse("https://").is_err());
    }

    #[test]
    fn answers_are_read_by_length_by_chunks_and_to_the_close() {
        let by_length = b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\n\r\nhello and more";
        assert_eq!(
            read_answer(&mut &by_length[..]),
            Ok((200, b"hello".to_vec()))
        );
        let chunked =
            b"HTTP/1.1 404 Not Found\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2;x\r\nde\r\n0\r\n\r\n";
        assert_eq!(read_answer(&mut &chunked[..]), Ok((404, b"abcde".to_vec())));
        let to_close = b"HTTP/1.0 503 Busy\r\n\r\nlater";
        assert_eq!(
            read_answer(&mut &to_close[..]),
            Ok((503, b"later".to_vec()))
        );
        let short = b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhi";
        assert!(read_answer(&mut &short[..]).is_err());
        assert!(read_answer(&mut &b"SSH-2.0\r\n\r\n"[..]).is_err());
        assert!(read_answer(&mut &b""[..]).is_err());
    }
}
