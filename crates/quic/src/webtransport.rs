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
use placewright_transport::{
    CloseInfo, ConnectError, Connection, ConnectionState, Connector, QuicAddress, Side,
};
use tokio::sync::{mpsc, oneshot};
use wtransport::endpoint::IncomingSessionFuture;
use wtransport::error::{ConnectingError, ConnectionError};

use crate::connection::{
    info, resolve, run, set_closed, set_open, Command, Link, RecvHalf, SendHalf, Shared, SharedRef,
};
use crate::driver::Driver;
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
        let parsed = QuicAddress::parse(address)
            .ok_or_else(|| ConnectError::InvalidAddress(address.to_owned()))?;
        let shared = Shared::new(ConnectionState::Connecting);
        let (commands, to_run) = mpsc::unbounded_channel();
        let config = self.config;
        let task_shared = shared.clone();
        let fail_shared = shared.clone();
        let driver = Driver::start(
            move |gone| client(parsed, config, task_shared, to_run, gone),
            move |why| set_closed(&fail_shared, info(Side::Local, UNREACHABLE, why)),
        );
        Ok(QuicConnection::new(
            shared,
            commands,
            address.to_owned(),
            Arc::new(driver),
        ))
    }
}

impl Connector for WebTransportClient {
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        self.connect_web(address)
            .map(|c| Box::new(c) as Box<dyn Connection>)
    }
}

type Established = (
    wtransport::Endpoint<wtransport::endpoint::endpoint_side::Client>,
    wtransport::Connection,
    wtransport::SendStream,
    wtransport::RecvStream,
);

async fn client(
    address: QuicAddress,
    config: QuicConfig,
    shared: SharedRef,
    commands: mpsc::UnboundedReceiver<Command>,
    gone: oneshot::Receiver<()>,
) {
    let text = address.webtransport_url();
    let connect = tokio::time::timeout(config.connect_timeout, establish(&address, &config));
    let established = tokio::select! {
        result = connect => result,
        _ = gone => return,
    };
    let (endpoint, session, send, recv) = match established {
        Ok(Ok(parts)) => parts,
        Ok(Err(why)) => return set_closed(&shared, why),
        Err(_) => {
            let seconds = config.connect_timeout.as_secs_f32();
            let why = format!("nothing answered at {text} within {seconds} s");
            return set_closed(&shared, info(Side::Local, UNREACHABLE, why));
        }
    };
    set_open(&shared);
    run(
        Link::WebTransport(session),
        SendHalf::WebTransport(send),
        RecvHalf::WebTransport(recv),
        shared,
        commands,
        config.close_linger,
    )
    .await;
    let _ = tokio::time::timeout(config.close_linger, endpoint.wait_idle()).await;
}

async fn establish(address: &QuicAddress, config: &QuicConfig) -> Result<Established, CloseInfo> {
    let url = address.webtransport_url();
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
        .connect(&url)
        .await
        .map_err(|e| connecting_info(&url, e))?;
    let opened = async {
        let (mut send, recv) = session.open_bi().await.ok()?.await.ok()?;
        send.write_all(&PREAMBLE).await.ok()?;
        Some((send, recv))
    };
    let (send, recv) = opened
        .await
        .ok_or_else(|| unreachable(format!("{url}: the stream did not open")))?;
    Ok((endpoint, session, send, recv))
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
