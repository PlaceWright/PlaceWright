//! Requests to web services, as a game server's scripts make them.

use std::fmt;

use crate::RequestId;

/// What a request asks of a web address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebMethod {
    Get,
    Head,
    Post,
    Put,
    Delete,
    Options,
    Trace,
    Patch,
}

impl WebMethod {
    pub const ALL: [WebMethod; 8] = [
        WebMethod::Get,
        WebMethod::Head,
        WebMethod::Post,
        WebMethod::Put,
        WebMethod::Delete,
        WebMethod::Options,
        WebMethod::Trace,
        WebMethod::Patch,
    ];

    /// The name it goes by on the wire.
    pub fn name(self) -> &'static str {
        match self {
            WebMethod::Get => "GET",
            WebMethod::Head => "HEAD",
            WebMethod::Post => "POST",
            WebMethod::Put => "PUT",
            WebMethod::Delete => "DELETE",
            WebMethod::Options => "OPTIONS",
            WebMethod::Trace => "TRACE",
            WebMethod::Patch => "PATCH",
        }
    }

    /// The method of a name in capitals.
    pub fn named(name: &str) -> Option<WebMethod> {
        WebMethod::ALL
            .into_iter()
            .find(|method| method.name() == name)
    }

    /// Whether a request with it carries no body.
    pub fn is_bare(self) -> bool {
        matches!(self, WebMethod::Get | WebMethod::Head)
    }
}

/// A header of a request.
#[derive(Clone, PartialEq, Eq)]
pub struct WebHeader {
    pub name: String,
    pub value: String,
    /// Holds a secret: it goes to the host the request names and to no other that host
    /// sends the request on to, and is never written out.
    pub secret: bool,
}

/// One request.
#[derive(Clone, PartialEq, Eq)]
pub struct WebRequest {
    pub method: WebMethod,
    /// An `http` or `https` address.
    pub url: String,
    pub headers: Vec<WebHeader>,
    pub body: Vec<u8>,
    /// Whether the body is sent packed with gzip.
    pub gzip: bool,
    /// How long the whole request may take, in milliseconds.
    pub timeout_ms: u64,
}

// The address and the headers may hold a secret, so neither is written out.
impl fmt::Debug for WebRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebRequest")
            .field("method", &self.method)
            .field("body", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// What a web service answered, whatever its status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebAnswer {
    pub status: u16,
    /// The words of the status, such as `Not Found`.
    pub message: String,
    /// The headers, their names in lower case. One sent more than once is one here, its
    /// values joined by commas.
    pub headers: Vec<(String, String)>,
    /// The body, unpacked.
    pub body: Vec<u8>,
}

/// Why a request got no answer. The words never hold the address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebError {
    /// The address is not one a request can be made to.
    InvalidUrl,
    /// The address leads to a private or reserved address, which is not allowed.
    PrivateAddress,
    /// The address names a port that may not be used.
    ForbiddenPort,
    /// The host's name leads nowhere.
    DnsResolve,
    ConnectFail,
    TimedOut,
    TooManyRedirects,
    InvalidRedirect,
    /// The connection could not be made safe, as with a certificate nobody vouches for.
    SslConnectFail,
    /// The answer is larger than is taken.
    TooLarge,
    /// The other side did not speak as it should.
    NetFail,
}

impl fmt::Display for WebError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WebError::InvalidUrl => "HttpError: InvalidUrl",
            WebError::PrivateAddress => "Request to private/reserved IP addresses is not allowed",
            WebError::ForbiddenPort => "Port is not allowed",
            WebError::DnsResolve => "HttpError: DnsResolve",
            WebError::ConnectFail => "HttpError: ConnectFail",
            WebError::TimedOut => "HttpError: Timedout",
            WebError::TooManyRedirects => "HttpError: TooManyRedirects",
            WebError::InvalidRedirect => "HttpError: InvalidRedirect",
            WebError::SslConnectFail => "HttpError: SslConnectFail",
            WebError::TooLarge => "HttpError: OutOfMemory",
            WebError::NetFail => "HttpError: NetFail",
        })
    }
}

impl std::error::Error for WebError {}

/// Makes requests to web services for one game server. Asked, then polled, as the
/// stores are: neither call waits.
pub trait Web {
    /// Begins a request. Every one is answered once, in any order.
    fn request(&mut self, request: WebRequest) -> RequestId;

    /// The answers that have come since the last call.
    fn poll(&mut self) -> Vec<(RequestId, Result<WebAnswer, WebError>)>;
}

/// A secret of the developer's, such as the key of a web service, which scripts may send
/// but not read.
#[derive(Clone, PartialEq, Eq)]
pub struct WebSecret {
    pub name: String,
    pub value: String,
    /// The host it may be sent to: a host, `*.` and a domain for each host under it, or
    /// `*` for every host.
    pub domain: String,
}

impl fmt::Debug for WebSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebSecret")
            .field("name", &self.name)
            .field("domain", &self.domain)
            .finish_non_exhaustive()
    }
}

/// Whether a secret of `domain` may be sent to `host`.
pub fn may_reach(domain: &str, host: &str) -> bool {
    if domain == "*" {
        return true;
    }
    match domain.strip_prefix("*.") {
        Some(parent) => {
            let split = host.len().checked_sub(parent.len());
            split
                .and_then(|at| host.split_at_checked(at))
                .is_some_and(|(under, end)| {
                    under.len() > 1 && under.ends_with('.') && end.eq_ignore_ascii_case(parent)
                })
        }
        None => domain.eq_ignore_ascii_case(host),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_reaches_the_hosts_of_its_domain_alone() {
        for (domain, host, reaches) in [
            ("*", "anything.example", true),
            ("my.example.com", "my.example.com", true),
            ("my.example.com", "MY.Example.com", true),
            ("my.example.com", "example.com", false),
            ("my.example.com", "a.my.example.com", false),
            ("*.example.com", "my.example.com", true),
            ("*.example.com", "a.b.Example.com", true),
            ("*.example.com", "example.com", false),
            ("*.example.com", ".example.com", false),
            ("*.example.com", "badexample.com", false),
            ("*.example.com", "my.example.com.evil.net", false),
        ] {
            assert_eq!(may_reach(domain, host), reaches, "{domain} {host}");
        }
    }

    #[test]
    fn neither_a_request_nor_a_secret_writes_out_what_it_hides() {
        let request = WebRequest {
            method: WebMethod::Get,
            url: "https://a.example/?key=hidden".to_owned(),
            headers: vec![WebHeader {
                name: "x-key".to_owned(),
                value: "hidden".to_owned(),
                secret: true,
            }],
            body: Vec::new(),
            gzip: false,
            timeout_ms: 1,
        };
        assert!(!format!("{request:?}").contains("hidden"));
        let secret = WebSecret {
            name: "key".to_owned(),
            value: "hidden".to_owned(),
            domain: "*".to_owned(),
        };
        assert!(!format!("{secret:?}").contains("hidden"));
    }
}
