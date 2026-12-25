//! The requests of a game's scripts, made with `ureq`.

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use flate2::write::GzEncoder;
use flate2::Compression;
use placewright_roles::{RequestId, Web, WebAnswer, WebError, WebHeader, WebMethod, WebRequest};
use rustls::crypto::CryptoProvider;
use ureq::http::{HeaderMap, Response};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::transport::DefaultConnector;
use ureq::{Agent, Body};
use url::{Host, Url};

use crate::address::{Lookup, Refused};
use crate::pool::Pool;

/// The most an answer may hold once unpacked.
const LARGEST_ANSWER: u64 = 64 * 1024 * 1024;

/// How many times an answer may send a request on to another address.
const MOST_REDIRECTS: usize = 10;

/// Where a game server's requests may go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    /// The public internet alone, on the ports scripts may use.
    #[default]
    Public,
    /// The server's own machine and network too, and every port. The developer says so,
    /// for a service of theirs that is not on the internet.
    Everywhere,
}

/// Makes a game server's requests to the web, on threads of its own.
pub struct WebClient(Pool<WebRequest, Result<WebAnswer, WebError>>);

impl WebClient {
    pub fn new(reach: Reach) -> WebClient {
        let agent = agent(reach);
        WebClient(Pool::new(move |request| carry_out(&agent, reach, request)))
    }
}

impl Web for WebClient {
    fn request(&mut self, request: WebRequest) -> RequestId {
        self.0.request(request)
    }

    fn poll(&mut self) -> Vec<(RequestId, Result<WebAnswer, WebError>)> {
        self.0.poll()
    }
}

/// What makes the requests: one answer each, whatever its status and with no redirect
/// followed, with no proxy, which would connect in our place to addresses not checked.
pub(crate) fn agent(reach: Reach) -> Agent {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(provider())
        .build();
    let config = Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .user_agent(concat!("PlaceWright/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Some(Duration::from_secs(20)))
        .tls_config(tls)
        .build();
    let connector = DefaultConnector::default();
    let private = reach == Reach::Everywhere;
    Agent::with_parts(config, connector, Lookup { private })
}

/// The crypto the connection uses: `ring`, as the engine's own connections do.
#[expect(
    deprecated,
    reason = "ring is the provider the workspace links; post-quantum key exchange is a later choice"
)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// Makes a request, going on to where its answers send it.
fn carry_out(agent: &Agent, reach: Reach, request: WebRequest) -> Result<WebAnswer, WebError> {
    let until = Instant::now() + Duration::from_millis(request.timeout_ms);
    let WebRequest {
        mut method,
        url,
        mut headers,
        mut body,
        gzip,
        ..
    } = request;
    if gzip && !body.is_empty() {
        body = packed(&body).map_err(|_| WebError::NetFail)?;
        headers.push(WebHeader {
            name: "content-encoding".to_owned(),
            value: "gzip".to_owned(),
            secret: false,
        });
    }
    let mut url = Url::parse(&url).map_err(|_| WebError::InvalidUrl)?;
    for _ in 0..=MOST_REDIRECTS {
        check(&url, reach)?;
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(WebError::TimedOut);
        }
        let mut answer =
            send(agent, method, &url, &headers, &body, left).map_err(|error| failure(&error))?;
        let Some(next) = sent_on(&answer, &url)? else {
            return read(&mut answer);
        };
        let status = answer.status().as_u16();
        // As browsers do: 303 asks for the new address, and so do 301 and 302 after a
        // POST; 307 and 308 send the same request again.
        if (status == 303 && !method.is_bare())
            || (matches!(status, 301 | 302) && method == WebMethod::Post)
        {
            method = WebMethod::Get;
            body.clear();
            headers.retain(|header| !header.name.to_ascii_lowercase().starts_with("content-"));
        }
        if next.origin() != url.origin() {
            headers.retain(|header| {
                !header.secret
                    && !header.name.eq_ignore_ascii_case("authorization")
                    && !header.name.eq_ignore_ascii_case("cookie")
                    && !header.name.eq_ignore_ascii_case("host")
            });
        }
        url = next;
    }
    Err(WebError::TooManyRedirects)
}

/// Whether a request may be made to the address, before its host is looked up.
fn check(url: &Url, reach: Reach) -> Result<(), WebError> {
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err(WebError::InvalidUrl);
    }
    if reach == Reach::Everywhere {
        return Ok(());
    }
    // The ports the documentation says are blocked.
    match url.port_or_known_default() {
        Some(80 | 443) => {}
        Some(1194) | Some(0..1024) | None => return Err(WebError::ForbiddenPort),
        Some(_) => {}
    }
    match url.host() {
        Some(Host::Domain(name)) if name.eq_ignore_ascii_case("localhost") => {
            Err(WebError::PrivateAddress)
        }
        _ => Ok(()),
    }
}

/// Where an answer sends the request on to, if it does.
fn sent_on(answer: &Response<Body>, from: &Url) -> Result<Option<Url>, WebError> {
    if !matches!(answer.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let Some(to) = answer.headers().get("location") else {
        return Ok(None);
    };
    let to = to.to_str().map_err(|_| WebError::InvalidRedirect)?;
    let next = from.join(to).map_err(|_| WebError::InvalidRedirect)?;
    match next.scheme() {
        "http" | "https" => Ok(Some(next)),
        _ => Err(WebError::InvalidRedirect),
    }
}

fn send(
    agent: &Agent,
    method: WebMethod,
    url: &Url,
    headers: &[WebHeader],
    body: &[u8],
    left: Duration,
) -> Result<Response<Body>, ureq::Error> {
    // A type of builder for each: with a body and without.
    macro_rules! dressed {
        ($builder:expr) => {{
            let mut builder = $builder.config().timeout_global(Some(left)).build();
            for header in headers {
                builder = builder.header(&header.name, &header.value);
            }
            builder
        }};
    }
    let url = url.as_str();
    match method {
        WebMethod::Get => dressed!(agent.get(url)).call(),
        WebMethod::Head => dressed!(agent.head(url)).call(),
        WebMethod::Post => dressed!(agent.post(url)).send(body),
        WebMethod::Put => dressed!(agent.put(url)).send(body),
        WebMethod::Patch => dressed!(agent.patch(url)).send(body),
        _ => {
            let builder = match method {
                WebMethod::Delete => agent.delete(url),
                WebMethod::Options => agent.options(url),
                _ => agent.trace(url),
            };
            if body.is_empty() {
                dressed!(builder).call()
            } else {
                dressed!(builder).force_send_body().send(body)
            }
        }
    }
}

fn read(answer: &mut Response<Body>) -> Result<WebAnswer, WebError> {
    let headers = headers(answer.headers());
    let mut body = Vec::new();
    answer
        .body_mut()
        .with_config()
        .limit(LARGEST_ANSWER)
        .reader()
        .read_to_end(&mut body)
        .map_err(|error| failure(&ureq::Error::from(error)))?;
    let status = answer.status();
    Ok(WebAnswer {
        status: status.as_u16(),
        message: status.canonical_reason().unwrap_or_default().to_owned(),
        headers,
        body,
    })
}

fn headers(sent: &HeaderMap) -> Vec<(String, String)> {
    sent.keys()
        .map(|name| {
            let values: Vec<_> = sent
                .get_all(name)
                .iter()
                .map(|value| String::from_utf8_lossy(value.as_bytes()))
                .collect();
            (name.as_str().to_owned(), values.join(", "))
        })
        .collect()
}

fn packed(body: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut packer = GzEncoder::new(Vec::new(), Compression::default());
    packer.write_all(body)?;
    packer.finish()
}

fn failure(error: &ureq::Error) -> WebError {
    use ureq::Error;
    match error {
        Error::BadUri(_) | Error::Http(_) | Error::InvalidProxyUrl => WebError::InvalidUrl,
        Error::HostNotFound => WebError::DnsResolve,
        Error::ConnectionFailed => WebError::ConnectFail,
        Error::Timeout(_) => WebError::TimedOut,
        Error::BodyExceedsLimit(_) | Error::LargeResponseHeader(..) => WebError::TooLarge,
        Error::Tls(_) | Error::Pem(_) | Error::Rustls(_) | Error::TlsRequired => {
            WebError::SslConnectFail
        }
        Error::Other(why) if why.is::<Refused>() => WebError::PrivateAddress,
        Error::Io(why) => from_io(why),
        _ => WebError::NetFail,
    }
}

fn from_io(error: &std::io::Error) -> WebError {
    use std::io::ErrorKind;
    if let Some(inner) = error.get_ref() {
        if let Some(inner) = inner.downcast_ref::<ureq::Error>() {
            return failure(inner);
        }
        if inner.is::<rustls::Error>() {
            return WebError::SslConnectFail;
        }
    }
    match error.kind() {
        ErrorKind::ConnectionRefused
        | ErrorKind::HostUnreachable
        | ErrorKind::NetworkUnreachable
        | ErrorKind::AddrNotAvailable => WebError::ConnectFail,
        ErrorKind::TimedOut => WebError::TimedOut,
        _ => WebError::NetFail,
    }
}
