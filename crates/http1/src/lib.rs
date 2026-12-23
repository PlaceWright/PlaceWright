//! The client's end of HTTP/1.1, as little of it as our own fetches need, with the
//! standard library alone: one request to a connection, closed after the answer.
//!
//! - [`split_authority`] and [`authority`] read and write a URL's host and port.
//! - [`connect`] tries every address of a host.
//! - [`request_head`] writes a request.
//! - [`Answer`] reads an answer from any stream: its head first, then its body, sized
//!   by `Content-Length`, sent in chunks, or ended by the close. Whoever reads says the
//!   most it takes of each.
//!
//! This crate is native only and not client-safe: it uses sockets. It knows nothing of
//! TLS: a caller that wants it hands over a stream that has it.

mod answer;

use std::fmt::{Display, Write as _};
use std::net::{Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

pub use answer::{Answer, ReadError};

/// The host and the port's text, if it has one, of a URL's authority:
/// `<host>[:<port>]`, an IPv6 address in brackets, which the host is given without. Why
/// not, if it is not one.
pub fn split_authority(authority: &str) -> Result<(&str, Option<&str>), &'static str> {
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']').ok_or("no `]`")?;
        host.parse::<Ipv6Addr>()
            .map_err(|_| "not an IPv6 address in the brackets")?;
        match after.strip_prefix(':') {
            Some(port) => (host, Some(port)),
            None if after.is_empty() => (host, None),
            None => return Err("only a port may follow the `]`"),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if host.is_empty() {
        return Err("it has no host");
    }
    Ok((host, port))
}

/// A port as a URL writes it. Why not, if it is not one.
pub fn read_port(text: &str) -> Result<u16, &'static str> {
    text.parse()
        .ok()
        .filter(|&port| port != 0)
        .ok_or("the port is not a number from 1 to 65535")
}

/// A host and a port as a URL and a `Host` header write them, an IPv6 address in
/// brackets.
pub fn authority(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Connects to the first of a host's addresses that takes it, waiting at most
/// `connect` for each. Every read and write of the stream then waits at most `wait`.
/// An error is in words, which call the host's service `shown`.
pub fn connect(
    host: &str,
    port: u16,
    shown: &dyn Display,
    connect: Duration,
    wait: Duration,
) -> Result<TcpStream, String> {
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|error| format!("cannot find `{host}`: {error}"))?;
    connect_first(addresses, shown, connect, wait)?
        .ok_or_else(|| format!("`{host}` has no address"))
}

/// Connects to the first address that takes it: `None` if there are none, and the last
/// one's error if none does.
fn connect_first(
    addresses: impl Iterator<Item = SocketAddr>,
    shown: &dyn Display,
    connect: Duration,
    wait: Duration,
) -> Result<Option<TcpStream>, String> {
    let mut last = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, connect) {
            Ok(stream) => {
                stream
                    .set_read_timeout(Some(wait))
                    .and_then(|()| stream.set_write_timeout(Some(wait)))
                    .and_then(|()| stream.set_nodelay(true))
                    .map_err(|error| error.to_string())?;
                return Ok(Some(stream));
            }
            Err(error) => last = Some(format!("cannot connect to {shown}: {error}")),
        }
    }
    last.map_or(Ok(None), Err)
}

/// A request's head, the blank line after it included. It asks for the connection to be
/// closed after the answer, which [`Answer`] needs.
pub fn request_head(
    method: &str,
    authority: &str,
    path: &str,
    headers: &[(&str, String)],
) -> String {
    let mut head =
        format!("{method} {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n");
    for (name, value) in headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_and_port_are_split_and_joined() {
        for (text, host, port) in [
            ("example.org", "example.org", None),
            ("example.org:80", "example.org", Some("80")),
            ("[::1]", "::1", None),
            ("[::1]:9", "::1", Some("9")),
        ] {
            assert_eq!(split_authority(text), Ok((host, port)), "{text}");
        }
        for text in ["", ":80", "[::1", "[::1]9", "[example.org]:80"] {
            assert!(split_authority(text).is_err(), "{text}");
        }
        assert_eq!(read_port("65535"), Ok(65535));
        for text in ["", "0", "65536", "x"] {
            assert!(read_port(text).is_err(), "{text}");
        }
        assert_eq!(authority("::1", 9), "[::1]:9");
        assert_eq!(authority("example.org", 9), "example.org:9");
    }

    #[test]
    fn every_address_is_tried_until_one_answers() {
        let live = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let live = live.local_addr().unwrap();
        // An address whose port nothing listens on.
        let dead = {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            listener.local_addr().unwrap()
        };
        let second = Duration::from_secs(1);
        let try_all = |addresses: &[std::net::SocketAddr]| {
            connect_first(addresses.iter().copied(), &"x", second, second)
        };
        let stream = try_all(&[dead, live]).unwrap().unwrap();
        assert_eq!(stream.peer_addr().unwrap(), live);
        let why = try_all(&[dead]).unwrap_err();
        assert!(why.starts_with("cannot connect to x: "), "{why}");
        assert!(try_all(&[]).unwrap().is_none());
    }
}
