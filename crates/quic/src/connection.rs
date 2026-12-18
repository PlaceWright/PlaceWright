//! One QUIC connection: the handle a game holds, the tasks on the endpoint's thread
//! that move its bytes, and the client's connector.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use placewright_transport::close::{HANDSHAKE_FAILED, PROTOCOL, TIMED_OUT, UNREACHABLE};
use placewright_transport::{
    Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, SendError, Side,
    FRAME_OVERHEAD, MAX_PAYLOAD,
};
use quinn::{ConnectionError, ReadExactError, RecvStream, SendStream, TransportErrorCode, VarInt};
use tokio::sync::{mpsc, oneshot};

use crate::address::QuicAddress;
use crate::certificate::{provider, CertificateHash, PinnedCertificate};
use crate::driver::{lock, Driver};
use crate::{QuicConfig, ALPN, QUIC_MAX_DATAGRAM};

/// The largest reliable message: a whole frame of the largest payload.
const MAX_MESSAGE: usize = MAX_PAYLOAD + FRAME_OVERHEAD;

/// What a client writes first on the reliable stream, so the server sees the stream
/// before the client has anything to say.
pub(crate) const PREAMBLE: [u8; 4] = *b"PWR1";

/// What a connection's handle and its tasks share.
pub(crate) struct Shared {
    state: ConnectionState,
    reliable: VecDeque<Vec<u8>>,
    unreliable: VecDeque<Vec<u8>>,
    /// The largest datagram the path took when the connection opened.
    path_max_datagram: Option<usize>,
}

pub(crate) type SharedRef = Arc<Mutex<Shared>>;

impl Shared {
    pub fn new(state: ConnectionState) -> SharedRef {
        Arc::new(Mutex::new(Shared {
            state,
            reliable: VecDeque::new(),
            unreliable: VecDeque::new(),
            path_max_datagram: None,
        }))
    }
}

/// Closes the connection's state, unless it is closed already.
fn set_closed(shared: &SharedRef, info: CloseInfo) {
    let mut shared = lock(shared);
    if !matches!(shared.state, ConnectionState::Closed(_)) {
        shared.state = ConnectionState::Closed(info);
    }
}

fn info(by: Side, code: u32, reason: impl Into<String>) -> CloseInfo {
    CloseInfo {
        by,
        code,
        reason: reason.into(),
    }
}

/// What a handle asks of its connection's tasks.
pub(crate) enum Command {
    Reliable(Vec<u8>),
    Unreliable(Bytes),
    Close { code: u32, reason: String },
}

/// One end of a QUIC connection. Every call returns at once. It is `Send`, so a game
/// server on another thread can hold it. Dropping it closes it with code 0; dropping
/// the last handle of an endpoint waits for its closes to be sent, at most a few
/// [`CLOSE_LINGER`](crate::CLOSE_LINGER)s.
pub struct QuicConnection {
    shared: SharedRef,
    commands: mpsc::UnboundedSender<Command>,
    remote: String,
    /// Keeps the endpoint's thread running; dropped last.
    _driver: Arc<Driver>,
}

impl QuicConnection {
    pub(crate) fn new(
        shared: SharedRef,
        commands: mpsc::UnboundedSender<Command>,
        remote: String,
        driver: Arc<Driver>,
    ) -> QuicConnection {
        QuicConnection {
            shared,
            commands,
            remote,
            _driver: driver,
        }
    }

    /// The largest datagram the network path took when the connection opened, as
    /// `quinn` measured it. `None` before then. [`Connection::max_datagram_size`] is
    /// the fixed [`QUIC_MAX_DATAGRAM`], which is never more than this.
    pub fn path_max_datagram(&self) -> Option<usize> {
        lock(&self.shared).path_max_datagram
    }
}

impl Connection for QuicConnection {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        let max = match channel {
            Channel::Reliable => MAX_MESSAGE,
            Channel::Unreliable => QUIC_MAX_DATAGRAM,
        };
        if bytes.len() > max {
            return Err(SendError::TooLarge {
                size: bytes.len(),
                max,
            });
        }
        if self.is_closed() {
            return Err(SendError::Closed);
        }
        let command = match channel {
            Channel::Reliable => Command::Reliable(bytes.to_vec()),
            Channel::Unreliable => Command::Unreliable(Bytes::copy_from_slice(bytes)),
        };
        self.commands.send(command).map_err(|_| SendError::Closed)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        let mut shared = lock(&self.shared);
        match channel {
            Channel::Reliable => shared.reliable.pop_front(),
            Channel::Unreliable => shared.unreliable.pop_front(),
        }
    }

    fn state(&self) -> ConnectionState {
        lock(&self.shared).state.clone()
    }

    fn close(&mut self, code: u32, reason: &str) {
        if self.is_closed() {
            return;
        }
        set_closed(&self.shared, info(Side::Local, code, reason));
        let _ = self.commands.send(Command::Close {
            code,
            reason: reason.to_owned(),
        });
    }

    fn max_datagram_size(&self) -> usize {
        QUIC_MAX_DATAGRAM
    }

    fn remote_address(&self) -> &str {
        &self.remote
    }
}

impl Drop for QuicConnection {
    fn drop(&mut self) {
        self.close(0, "");
    }
}

/// The `quinn` settings both ends share: the idle timeout, the keep-alive, and how
/// many streams the other end may open.
pub(crate) fn transport(
    config: &QuicConfig,
    streams_from_peer: u32,
) -> Arc<quinn::TransportConfig> {
    let mut transport = quinn::TransportConfig::default();
    transport.max_idle_timeout(quinn::IdleTimeout::try_from(config.idle_timeout).ok());
    transport.keep_alive_interval(Some(config.keep_alive_interval));
    transport.max_concurrent_bidi_streams(VarInt::from_u32(streams_from_peer));
    transport.max_concurrent_uni_streams(VarInt::from_u32(0));
    Arc::new(transport)
}

/// Why an open connection ended, from the error `quinn` gives.
fn close_info(error: &ConnectionError) -> CloseInfo {
    match error {
        ConnectionError::ApplicationClosed(close) => info(
            Side::Remote,
            u32::try_from(close.error_code.into_inner()).unwrap_or(PROTOCOL),
            String::from_utf8_lossy(&close.reason),
        ),
        ConnectionError::TimedOut => {
            info(Side::Local, TIMED_OUT, "the other end stopped answering")
        }
        ConnectionError::Reset => {
            info(Side::Remote, TIMED_OUT, "the other end lost the connection")
        }
        ConnectionError::LocallyClosed => info(Side::Local, 0, ""),
        ConnectionError::ConnectionClosed(close) => info(Side::Remote, PROTOCOL, close.to_string()),
        other => info(Side::Local, PROTOCOL, other.to_string()),
    }
}

/// Why a client's handshake failed.
fn handshake_info(address: &str, error: &ConnectionError) -> CloseInfo {
    match error {
        ConnectionError::TimedOut => info(
            Side::Local,
            UNREACHABLE,
            format!("nothing answered at {address}"),
        ),
        ConnectionError::ConnectionClosed(close)
            if close.error_code == TransportErrorCode::CONNECTION_REFUSED =>
        {
            info(
                Side::Remote,
                UNREACHABLE,
                format!("{address} refused the connection"),
            )
        }
        ConnectionError::ApplicationClosed(_) => close_info(error),
        other => info(
            Side::Local,
            HANDSHAKE_FAILED,
            format!("the handshake with {address} failed: {other}"),
        ),
    }
}

enum Write {
    Message(Vec<u8>),
    Finish,
}

/// Runs one open connection until it closes: hands its handle's sends to the stream
/// and the datagrams, and queues what arrives.
///
/// A close is a short exchange, so that nothing sent before it is lost: the closing
/// end finishes its stream; the other end, having read everything, finishes its own;
/// and the closing end, having read that, closes the connection with the code. It
/// waits at most `linger` for the other end.
pub(crate) async fn run(
    connection: quinn::Connection,
    send: SendStream,
    recv: RecvStream,
    shared: SharedRef,
    mut commands: mpsc::UnboundedReceiver<Command>,
    linger: Duration,
) {
    lock(&shared).path_max_datagram = connection.max_datagram_size();
    let (finished, mut peer_finished) = oneshot::channel();
    let reader = tokio::spawn(read_stream(
        recv,
        shared.clone(),
        connection.clone(),
        finished,
    ));
    let datagrams = tokio::spawn(read_datagrams(connection.clone(), shared.clone()));
    let (writes, to_write) = mpsc::unbounded_channel();
    let writer = tokio::spawn(write_stream(send, to_write));

    let mut peer_has_finished = false;
    let close = loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Reliable(bytes)) => {
                    let _ = writes.send(Write::Message(bytes));
                }
                Some(Command::Unreliable(bytes)) => {
                    // A datagram that cannot go is lost, as a datagram may be.
                    let _ = connection.send_datagram(bytes);
                }
                Some(Command::Close { code, reason }) => break Some((code, reason)),
                None => break Some((0, String::new())),
            },
            _ = &mut peer_finished, if !peer_has_finished => {
                // The other end is closing: answer once what is queued has gone.
                peer_has_finished = true;
                let _ = writes.send(Write::Finish);
            }
            _ = connection.closed() => break None,
        }
    };

    if let Some((code, reason)) = close {
        let _ = writes.send(Write::Finish);
        if !peer_has_finished {
            let _ = tokio::time::timeout(linger, &mut peer_finished).await;
        }
        connection.close(VarInt::from_u32(code), reason.as_bytes());
    }

    // Everything that arrived is queued before the state says closed.
    let error = connection.closed().await;
    let _ = reader.await;
    set_closed(&shared, close_info(&error));
    datagrams.abort();
    writer.abort();
}

/// Reads the reliable stream: each message a `u32` length, then its bytes. Says so on
/// `finished` when the other end finishes the stream between two messages.
async fn read_stream(
    mut recv: RecvStream,
    shared: SharedRef,
    connection: quinn::Connection,
    finished: oneshot::Sender<()>,
) {
    let broken = |why: &str| {
        set_closed(&shared, info(Side::Local, PROTOCOL, why));
        connection.close(VarInt::from_u32(PROTOCOL), why.as_bytes());
    };
    loop {
        let mut length = [0; 4];
        match recv.read_exact(&mut length).await {
            Ok(()) => {}
            Err(ReadExactError::FinishedEarly(0)) => {
                let _ = finished.send(());
                return;
            }
            Err(ReadExactError::FinishedEarly(_)) => {
                return broken("the stream ended inside a message")
            }
            Err(ReadExactError::ReadError(_)) => return,
        }
        let length = u32::from_le_bytes(length) as usize;
        if length > MAX_MESSAGE {
            return broken("a message over the size limit");
        }
        let mut bytes = vec![0; length];
        match recv.read_exact(&mut bytes).await {
            Ok(()) => lock(&shared).reliable.push_back(bytes),
            Err(ReadExactError::FinishedEarly(_)) => {
                return broken("the stream ended inside a message")
            }
            Err(ReadExactError::ReadError(_)) => return,
        }
    }
}

async fn read_datagrams(connection: quinn::Connection, shared: SharedRef) {
    while let Ok(bytes) = connection.read_datagram().await {
        lock(&shared).unreliable.push_back(bytes.to_vec());
    }
}

async fn write_stream(mut send: SendStream, mut writes: mpsc::UnboundedReceiver<Write>) {
    while let Some(write) = writes.recv().await {
        match write {
            Write::Message(bytes) => {
                let length = (bytes.len() as u32).to_le_bytes();
                if send.write_all(&length).await.is_err() || send.write_all(&bytes).await.is_err() {
                    return;
                }
            }
            Write::Finish => {
                let _ = send.finish();
                return;
            }
        }
    }
}

/// A client's end of QUIC. Each connection has an endpoint and a thread of its own.
#[derive(Clone, Debug, Default)]
pub struct QuicConnector {
    config: QuicConfig,
}

impl QuicConnector {
    pub fn new() -> QuicConnector {
        QuicConnector::default()
    }

    pub fn with_config(config: QuicConfig) -> QuicConnector {
        QuicConnector { config }
    }

    /// Starts a connection to a [`QuicAddress`], returning the concrete type. It
    /// begins in [`ConnectionState::Connecting`]; a server that does not answer within
    /// the connect timeout closes it with [`UNREACHABLE`], and a certificate that does
    /// not match the address with [`HANDSHAKE_FAILED`].
    pub fn connect_quic(&mut self, address: &str) -> Result<QuicConnection, ConnectError> {
        let parsed = QuicAddress::parse(address)
            .ok_or_else(|| ConnectError::InvalidAddress(address.to_owned()))?;
        let shared = Shared::new(ConnectionState::Connecting);
        let (commands, to_run) = mpsc::unbounded_channel();
        let config = self.config;
        let text = address.to_owned();
        let task_shared = shared.clone();
        let fail_shared = shared.clone();
        let driver = Driver::start(
            move |gone| client(parsed, text, config, task_shared, to_run, gone),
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

impl Connector for QuicConnector {
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        self.connect_quic(address)
            .map(|c| Box::new(c) as Box<dyn Connection>)
    }
}

/// The client's thread: connects, then runs the connection, then lets the endpoint
/// send its last packets.
async fn client(
    address: QuicAddress,
    text: String,
    config: QuicConfig,
    shared: SharedRef,
    commands: mpsc::UnboundedReceiver<Command>,
    gone: oneshot::Receiver<()>,
) {
    let connect = tokio::time::timeout(config.connect_timeout, establish(&address, &text, &config));
    let established = tokio::select! {
        result = connect => result,
        // The handle was dropped while connecting.
        _ = gone => return,
    };
    let (endpoint, connection, send, recv) = match established {
        Ok(Ok(parts)) => parts,
        Ok(Err(why)) => return set_closed(&shared, why),
        Err(_) => {
            let seconds = config.connect_timeout.as_secs_f32();
            let why = format!("nothing answered at {text} within {seconds} s");
            return set_closed(&shared, info(Side::Local, UNREACHABLE, why));
        }
    };
    {
        let mut shared = lock(&shared);
        if shared.state == ConnectionState::Connecting {
            shared.state = ConnectionState::Open;
        }
    }
    run(
        connection,
        send,
        recv,
        shared,
        commands,
        config.close_linger,
    )
    .await;
    let _ = tokio::time::timeout(config.close_linger, endpoint.wait_idle()).await;
}

type Established = (quinn::Endpoint, quinn::Connection, SendStream, RecvStream);

async fn establish(
    address: &QuicAddress,
    text: &str,
    config: &QuicConfig,
) -> Result<Established, CloseInfo> {
    let unreachable = |why: String| info(Side::Local, UNREACHABLE, why);
    let found: Vec<SocketAddr> = tokio::net::lookup_host((address.host.as_str(), address.port))
        .await
        .map_err(|e| unreachable(format!("cannot find {}: {e}", address.host)))?
        .collect();
    let target = found
        .iter()
        .find(|a| a.is_ipv4())
        .or(found.first())
        .copied()
        .ok_or_else(|| unreachable(format!("cannot find {}", address.host)))?;
    let local: SocketAddr = if target.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let endpoint = quinn::Endpoint::client(local)
        .map_err(|e| unreachable(format!("cannot open a socket: {e}")))?;
    let client_config = client_config(address.certificate, config)
        .map_err(|why| info(Side::Local, HANDSHAKE_FAILED, why))?;
    let connection = endpoint
        .connect_with(client_config, target, &address.host)
        .map_err(|e| unreachable(format!("cannot connect to {text}: {e}")))?
        .await
        .map_err(|e| handshake_info(text, &e))?;
    let (mut send, recv) = connection
        .open_bi()
        .await
        .map_err(|e| handshake_info(text, &e))?;
    send.write_all(&PREAMBLE)
        .await
        .map_err(|e| info(Side::Local, UNREACHABLE, format!("{text}: {e}")))?;
    Ok((endpoint, connection, send, recv))
}

fn client_config(
    certificate: CertificateHash,
    config: &QuicConfig,
) -> Result<quinn::ClientConfig, String> {
    let provider = provider();
    let verifier = PinnedCertificate {
        hash: certificate,
        provider: provider.clone(),
    };
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let crypto =
        quinn::crypto::rustls::QuicClientConfig::try_from(tls).map_err(|e| e.to_string())?;
    let mut client = quinn::ClientConfig::new(Arc::new(crypto));
    client.transport_config(transport(config, 0));
    Ok(client)
}
