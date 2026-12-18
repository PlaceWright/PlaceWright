//! The address a client connects to: `quic://<host>:<port>/sha256:<hash>`.
//!
//! The host is a name, an IPv4 address or an IPv6 address in brackets. The hash is the
//! SHA-256 of the server's certificate as 64 hexadecimal digits, and the client trusts
//! that certificate and no other.

use std::fmt;

use crate::certificate::CertificateHash;

/// What every QUIC address starts with.
pub const SCHEME: &str = "quic://";

const HASH_PREFIX: &str = "sha256:";

/// A parsed QUIC address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuicAddress {
    /// A name or an IP address, without brackets.
    pub host: String,
    pub port: u16,
    /// The hash of the one certificate the client accepts.
    pub certificate: CertificateHash,
}

impl QuicAddress {
    /// Reads an address. `None` if it is not one.
    pub fn parse(text: &str) -> Option<QuicAddress> {
        let rest = text.strip_prefix(SCHEME)?;
        let (authority, path) = rest.split_once('/')?;
        let certificate = CertificateHash::from_hex(path.strip_prefix(HASH_PREFIX)?)?;
        let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
            let (host, port) = bracketed.split_once("]:")?;
            host.parse::<std::net::Ipv6Addr>().ok()?;
            (host, port)
        } else {
            let (host, port) = authority.rsplit_once(':')?;
            if host.contains(':') {
                return None;
            }
            (host, port)
        };
        let valid_name = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
        if host.is_empty() || !host.chars().all(|c| valid_name(c) || c == ':') {
            return None;
        }
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let port = port.parse::<u16>().ok().filter(|&port| port != 0)?;
        Some(QuicAddress {
            host: host.to_owned(),
            port,
            certificate,
        })
    }
}

impl fmt::Display for QuicAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(
                f,
                "{SCHEME}[{}]:{}/{HASH_PREFIX}{}",
                self.host, self.port, self.certificate
            )
        } else {
            write!(
                f,
                "{SCHEME}{}:{}/{HASH_PREFIX}{}",
                self.host, self.port, self.certificate
            )
        }
    }
}
