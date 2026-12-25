//! The address a client connects to a game server at:
//! `quic://<host>:<port>/sha256:<hash>`.
//!
//! The host is a name, an IPv4 address or an IPv6 address in brackets. The hash is the
//! SHA-256 of the server's certificate as 64 hexadecimal digits, and the client trusts
//! that certificate and no other.
//!
//! One address serves both kinds of client: a native client speaks QUIC to the host
//! and port, and a browser opens a WebTransport session to
//! [`QuicAddress::webtransport_url`] with the hash as its `serverCertificateHashes`.
//! The game server tells the two apart on its one port by the protocol each offers.

use std::fmt;

/// What every QUIC address starts with.
pub const SCHEME: &str = "quic://";

const HASH_PREFIX: &str = "sha256:";

/// The SHA-256 hash of a certificate, as DER.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CertificateHash(pub [u8; 32]);

impl CertificateHash {
    /// Reads 64 hexadecimal digits, in either case.
    pub fn from_hex(text: &str) -> Option<CertificateHash> {
        if text.len() != 64 {
            return None;
        }
        let mut hash = [0; 32];
        // Digit by digit: the standard library's own reading of a number takes a sign.
        let digit = |byte: u8| char::from(byte).to_digit(16);
        for (byte, pair) in hash.iter_mut().zip(text.as_bytes().chunks(2)) {
            *byte = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
        }
        Some(CertificateHash(hash))
    }
}

impl fmt::Display for CertificateHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for CertificateHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CertificateHash({self})")
    }
}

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

    /// The host and port as a URL writes them: an IPv6 address in brackets.
    fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// The URL a browser opens a WebTransport session to, on the same host and port:
    /// `https://<host>:<port>/`. The certificate's hash goes beside it, as the
    /// session's `serverCertificateHashes`.
    pub fn webtransport_url(&self) -> String {
        format!("https://{}/", self.authority())
    }
}

impl fmt::Display for QuicAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{SCHEME}{}/{HASH_PREFIX}{}",
            self.authority(),
            self.certificate
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hash_is_hexadecimal_digits_and_nothing_else() {
        let rest = "0".repeat(62);
        let read = |pair: &str| CertificateHash::from_hex(&format!("{pair}{rest}"));
        for pair in ["ff", "FF", "fF"] {
            assert_eq!(read(pair).unwrap().0[..2], [0xff, 0], "{pair}");
        }
        for pair in ["+f", "-1", " f", "f ", "0x", "fg", "é", "f", "fff"] {
            assert_eq!(read(pair), None, "{pair:?}");
        }
    }

    #[test]
    fn a_browser_reaches_the_same_host_and_port() {
        let hash = "ab".repeat(32);
        let v4 = QuicAddress::parse(&format!("quic://127.0.0.1:4433/sha256:{hash}")).unwrap();
        assert_eq!(v4.webtransport_url(), "https://127.0.0.1:4433/");
        let v6 = QuicAddress::parse(&format!("quic://[::1]:4433/sha256:{hash}")).unwrap();
        assert_eq!(v6.webtransport_url(), "https://[::1]:4433/");
        let name = QuicAddress::parse(&format!("quic://game.example:9/sha256:{hash}")).unwrap();
        assert_eq!(name.webtransport_url(), "https://game.example:9/");
        assert_eq!(name.certificate.0, [0xab; 32]);
    }
}
