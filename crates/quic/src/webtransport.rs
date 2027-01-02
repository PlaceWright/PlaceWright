//! WebTransport on the listener's endpoint, through `wtransport`: a browser's session
//! accepted as a connection like a native one, and [`WebTransportClient`], which opens
//! one from native code as a browser does.
//!
//! A session carries the reliable channel on one two-way stream the client opens,
//! laid out as over native QUIC, its preamble included, and the unreliable channel on
//! the session's datagrams. A closing end says its code and reason in a close record
//! on the stream, since `wtransport` cannot send WebTransport's own close to a
//! browser.

use std::sync::mpsc::Sender;
use std::sync::Arc;

use placewright_transport::close::{HANDSHAKE_FAILED, UNREACHABLE};
use placewright_transport::stream::PREAMBLE;
use placewright_transport::{CloseInfo, ConnectError, Connection, Connector, QuicAddress, Side};
use wtransport::endpoint::IncomingSessionFuture;
use wtransport::error::{ConnectingError, ConnectionError};

use crate::client::{self, resolve, Endpoint, Established};
use crate::connection::{info, Link, RecvHalf, SendHalf};
use crate::listener::{deliver, Accepted};
use crate::{QuicConfig, QuicConnection};

/// Completes a browser's connection: its HTTP/3 setup, its session's request, which
/// is accepted whatever its path and origin, since the ticket is what admits a player,
/// and its stream with the preamble. One that does not get that far within the connect
/// timeout is dropped, and its connection ends at the idle timeout.
pub(crate) async fn accept(
    connecting: quinn::Connecting,
    arrive: Sender<Accepted>,
    config: QuicConfig,
    shaking: Arc<()>,
) {
    let session = async {
        let request = IncomingSessionFuture::with_quic_connecting(connecting)
            .await
            .ok()?;
        let session = request.accept().await.ok()?;
        let stream = async {
            let (send, mut recv) = session.accept_bi().await.ok()?;
            let mut preamble = [0; PREAMBLE.len()];
            recv.read_exact(&mut preamble).await.ok()?;
            (preamble == PREAMBLE).then_some((send, recv))
        };
        Some((stream.await, session))
    };
    let Ok(Some((stream, session))) = tokio::time::timeout(config.connect_timeout, session).await
    else {
        return;
    };
    let Some((send, recv)) = stream else {
        let why = b"the reliable stream did not open";
        let code = placewright_transport::close::PROTOCOL;
        return session.close(code.into(), why);
    };
    drop(shaking);
    let remote = session.remote_address().to_string();
    deliver(
        Link::WebTransport(session),
        SendHalf::WebTransport(send),
        RecvHalf::WebTransport(recv),
        remote,
        arrive,
        config,
    )
    .await;
}

/// A client that reaches a game server as a browser does: a WebTransport session to
/// the address's [`webtransport_url`](QuicAddress::webtransport_url), trusting the
/// certificate by its hash with a browser's rules (ECDSA P-256, valid now, for at
/// most 14 days). A native game client speaks QUIC with [`QuicConnector`]; this is
/// for tests and tools. Each connection has an endpoint and a thread of its own.
///
/// [`QuicConnector`]: crate::QuicConnector
#[derive(Clone, Debug, Default)]
pub struct WebTransportClient {
    config: QuicConfig,
}

impl WebTransportClient {
    pub fn new() -> WebTransportClient {
        WebTransportClient::default()
    }

    pub fn with_config(config: QuicConfig) -> WebTransportClient {
        WebTransportClient { config }
    }

    /// Starts a session to a [`QuicAddress`], as [`crate::QuicConnector::connect_quic`]
    /// starts a connection.
    pub fn connect_web(&mut self, address: &str) -> Result<QuicConnection, ConnectError> {
        client::connect(
            address,
            self.config,
            QuicAddress::webtransport_url,
            establish,
        )
    }
}

impl Connector for WebTransportClient {
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        self.connect_web(address)
            .map(|c| Box::new(c) as Box<dyn Connection>)
    }
}

async fn establish(
    address: &QuicAddress,
    url: &str,
    config: &QuicConfig,
) -> Result<Established, CloseInfo> {
    let unreachable = |why: String| info(Side::Local, UNREACHABLE, why);
    let (_, local) = resolve(address).await?;
    let hash = wtransport::tls::Sha256Digest::new(address.certificate.0);
    let client_config = wtransport::ClientConfig::builder()
        .with_bind_address(local)
        .with_server_certificate_hashes([hash])
        .max_idle_timeout(Some(config.idle_timeout))
        .map_err(|_| unreachable("the idle timeout is out of range".to_owned()))?
        .keep_alive_interval(Some(config.keep_alive_interval))
        .build();
    let endpoint = wtransport::Endpoint::client(client_config)
        .map_err(|e| unreachable(format!("cannot open a socket: {e}")))?;
    let session = endpoint
        .connect(url)
        .await
        .map_err(|e| connecting_info(url, e))?;
    let opened = async {
        let (mut send, recv) = session.open_bi().await.ok()?.await.ok()?;
        send.write_all(&PREAMBLE).await.ok()?;
        Some((send, recv))
    };
    let (send, recv) = opened
        .await
        .ok_or_else(|| unreachable(format!("{url}: the stream did not open")))?;
    Ok(Established {
        endpoint: Endpoint::WebTransport(endpoint),
        link: Link::WebTransport(session),
        send: SendHalf::WebTransport(send),
        recv: RecvHalf::WebTransport(recv),
    })
}

/// Why a session could not be opened.
fn connecting_info(url: &str, error: ConnectingError) -> CloseInfo {
    match error {
        ConnectingError::ConnectionError(ConnectionError::TimedOut) => info(
            Side::Local,
            UNREACHABLE,
            format!("nothing answered at {url}"),
        ),
        ConnectingError::DnsLookup(_) | ConnectingError::DnsNotFound => {
            info(Side::Local, UNREACHABLE, format!("cannot find {url}"))
        }
        other => info(
            Side::Local,
            HANDSHAKE_FAILED,
            format!("the handshake with {url} failed: {other}"),
        ),
    }
}
