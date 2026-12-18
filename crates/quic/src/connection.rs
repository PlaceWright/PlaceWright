//! One connection, native QUIC or WebTransport: the handle a game holds, the tasks on
//! the endpoint's thread that move its bytes, and the native client's connector.

use std::collections::VecDeque;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use placewright_transport::close::{HANDSHAKE_FAILED, PROTOCOL, TIMED_OUT, UNREACHABLE};
use placewright_transport::stream::{
    close_record, message_header, Piece, StreamDecoder, MAX_MESSAGE, PREAMBLE,
};
use placewright_transport::{
    Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, QuicAddress,
    SendError, Side,
};
use quinn::{ConnectionError, RecvStream, SendStream, TransportErrorCode, VarInt};
use tokio::sync::{mpsc, oneshot};

use crate::certificate::{provider, CertificateHash, PinnedCertificate};
use crate::driver::{lock, Driver};
use crate::{QuicConfig, ALPN, QUIC_MAX_DATAGRAM};

/// The code HTTP/3 closes with when nothing went wrong, `H3_NO_ERROR`.
const H3_NO_ERROR: u64 = 0x100;

/// The highest of the codes HTTP/3 and its parts give errors (QPACK's end at 0x3ff).
const H3_LAST_CODE: u64 = 0x3ff;

/// What a connection's handle and its tasks share.
pub(crate) struct Shared {
    state: ConnectionState,
    reliable: VecDeque<Vec<u8>>,
    unreliable: VecDeque<Vec<u8>>,
    /// The largest datagram the path took when the connection opened.
    path_max_datagram: Option<usize>,
    /// Over WebTransport, why the other end said it was closing, from its close record
    /// or its session's close.
    peer_close: Option<CloseInfo>,
}

pub(crate) type SharedRef = Arc<Mutex<Shared>>;

impl Shared {
    pub fn new(state: ConnectionState) -> SharedRef {
        Arc::new(Mutex::new(Shared {
            state,
            reliable: VecDeque::new(),
            unreliable: VecDeque::new(),
            path_max_datagram: None,
            peer_close: None,
        }))
    }
}

/// Closes the connection's state, unless it is closed already.
pub(crate) fn set_closed(shared: &SharedRef, info: CloseInfo) {
    let mut shared = lock(shared);
    if !matches!(shared.state, ConnectionState::Closed(_)) {
        shared.state = ConnectionState::Closed(info);
    }
}

/// Keeps the first word the other end gave of why it is closing.
fn set_peer_close(shared: &SharedRef, info: CloseInfo) {
    let mut shared = lock(shared);
    if shared.peer_close.is_none() {
        shared.peer_close = Some(info);
    }
}

pub(crate) fn info(by: Side, code: u32, reason: impl Into<String>) -> CloseInfo {
    CloseInfo {
        by,
        code,
        reason: reason.into(),
    }
}

/// The connection under a handle: native QUIC, or a WebTransport session over QUIC.
#[derive(Clone)]
pub(crate) enum Link {
    Quic(quinn::Connection),
    WebTransport(wtransport::Connection),
}

impl Link {
    fn quic(&self) -> &quinn::Connection {
        match self {
            Link::Quic(connection) => connection,
            Link::WebTransport(session) => session.quic_connection(),
        }
    }

    /// Whether the ends say their close in a record on the stream, as WebTransport's
    /// do.
    fn close_records(&self) -> bool {
        matches!(self, Link::WebTransport(_))
    }

    /// Sends a datagram; one that cannot go is lost, as a datagram may be.
    fn send_datagram(&self, bytes: Bytes) {
        match self {
            Link::Quic(connection) => {
                let _ = connection.send_datagram(bytes);
            }
            Link::WebTransport(session) => {
                let _ = session.send_datagram(&bytes);
            }
        }
    }

    /// The next datagram. `Err` once there are no more, with why the other end closed
    /// if it closed the WebTransport session itself.
    async fn read_datagram(&self) -> Result<Vec<u8>, Option<CloseInfo>> {
        match self {
            Link::Quic(connection) => connection
                .read_datagram()
                .await
                .map(|bytes| bytes.to_vec())
                .map_err(|_| None),
            Link::WebTransport(session) => match session.receive_datagram().await {
                Ok(datagram) => Ok(datagram.payload().to_vec()),
                // The same error tells of the session's close and of the connection's;
                // the session's is the one where the connection is still open.
                Err(wtransport::error::ConnectionError::ApplicationClosed(close))
                    if session.quic_connection().close_reason().is_none() =>
                {
                    let code = u32::try_from(close.code().into_inner()).unwrap_or(PROTOCOL);
                    let reason = String::from_utf8_lossy(close.reason()).into_owned();
                    Err(Some(info(Side::Remote, code, reason)))
                }
                Err(_) => Err(None),
            },
        }
    }
}

/// The sending half of the reliable stream.
pub(crate) enum SendHalf {
    Quic(SendStream),
    WebTransport(wtransport::SendStream),
}

impl SendHalf {
    fn quic(&mut self) -> &mut SendStream {
        match self {
            SendHalf::Quic(stream) => stream,
            SendHalf::WebTransport(stream) => stream.quic_stream_mut(),
        }
    }
}

/// The receiving half of the reliable stream.
pub(crate) enum RecvHalf {
    Quic(RecvStream),
    WebTransport(wtransport::RecvStream),
}

impl RecvHalf {
    pub(crate) fn quic(&mut self) -> &mut RecvStream {
        match self {
            RecvHalf::Quic(stream) => stream,
            RecvHalf::WebTransport(stream) => stream.quic_stream_mut(),
        }
    }
}

/// What a handle asks of its connection's tasks.
pub(crate) enum Command {
    Reliable(Vec<u8>),
    Unreliable(Bytes),
    Close { code: u32, reason: String },
}

/// One end of a connection, native QUIC or WebTransport. Every call returns at once.
/// It is `Send`, so a game server on another thread can hold it. Dropping it closes
/// it with code 0; dropping the last handle of an endpoint waits for its closes to be
/// sent, at most a few [`CLOSE_LINGER`](crate::CLOSE_LINGER)s.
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
pub(crate) fn transport(config: &QuicConfig, bidi: u32, uni: u32) -> Arc<quinn::TransportConfig> {
    let mut transport = quinn::TransportConfig::default();
    transport.max_idle_timeout(quinn::IdleTimeout::try_from(config.idle_timeout).ok());
    transport.keep_alive_interval(Some(config.keep_alive_interval));
    transport.max_concurrent_bidi_streams(VarInt::from_u32(bidi));
    transport.max_concurrent_uni_streams(VarInt::from_u32(uni));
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

/// Why a WebTransport connection ended that said nothing in a close record: HTTP/3's
/// codes are its own, not ours.
fn web_close_info(error: &ConnectionError) -> CloseInfo {
    match error {
        ConnectionError::ApplicationClosed(close) => {
            let code = close.error_code.into_inner();
            if code == H3_NO_ERROR {
                info(Side::Remote, 0, "")
            } else if code > u64::from(u32::MAX) || (H3_NO_ERROR..=H3_LAST_CODE).contains(&code) {
                let why = format!("the other end's HTTP/3 closed the connection ({code:#x})");
                info(Side::Remote, PROTOCOL, why)
            } else {
                close_info(error)
            }
        }
        other => close_info(other),
    }
}

/// Why a client's handshake failed.
pub(crate) fn handshake_info(address: &str, error: &ConnectionError) -> CloseInfo {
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
    /// The close record, then the end of the stream (WebTransport).
    Close(u32, String),
    Finish,
}

/// Runs one open connection until it closes: hands its handle's sends to the stream
/// and the datagrams, and queues what arrives.
///
/// A close is a short exchange, so that nothing sent before it is lost: the closing
/// end finishes its stream, over WebTransport after a close record; the other end,
/// having read everything, finishes its own; and the closing end, having read that,
/// closes the connection with the code. It waits at most `linger` for the other end.
pub(crate) async fn run(
    link: Link,
    send: SendHalf,
    recv: RecvHalf,
    shared: SharedRef,
    mut commands: mpsc::UnboundedReceiver<Command>,
    linger: Duration,
) {
    let connection = link.quic().clone();
    lock(&shared).path_max_datagram = connection.max_datagram_size();
    let (finished, mut peer_finished) = oneshot::channel();
    let reader = tokio::spawn(read_stream(
        recv,
        link.close_records(),
        shared.clone(),
        connection.clone(),
        finished,
    ));
    let (session_closed, mut session_ended) = oneshot::channel();
    let datagrams = tokio::spawn(read_datagrams(link.clone(), shared.clone(), session_closed));
    let (writes, to_write) = mpsc::unbounded_channel();
    let writer = tokio::spawn(write_stream(send, to_write));

    let mut peer_has_finished = false;
    let mut session_open = true;
    let close = loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Reliable(bytes)) => {
                    let _ = writes.send(Write::Message(bytes));
                }
                Some(Command::Unreliable(bytes)) => link.send_datagram(bytes),
                Some(Command::Close { code, reason }) => break Some((code, reason)),
                None => break Some((0, String::new())),
            },
            _ = &mut peer_finished, if !peer_has_finished => {
                // The other end is closing: answer once what is queued has gone.
                peer_has_finished = true;
                let _ = writes.send(Write::Finish);
            }
            ended = &mut session_ended, if session_open => {
                session_open = false;
                // The browser closed its session, which leaves the connection open.
                if ended.is_ok() {
                    connection.close(VarInt::from_u32(0), b"");
                    break None;
                }
            }
            _ = connection.closed() => break None,
        }
    };

    if let Some((code, reason)) = close {
        let last = if link.close_records() {
            Write::Close(code, reason.clone())
        } else {
            Write::Finish
        };
        let _ = writes.send(last);
        if !peer_has_finished {
            let _ = tokio::time::timeout(linger, &mut peer_finished).await;
        }
        connection.close(VarInt::from_u32(code), reason.as_bytes());
    }

    // Everything that arrived is queued before the state says closed.
    let error = connection.closed().await;
    let _ = reader.await;
    let peer_close = lock(&shared).peer_close.take();
    let why = match (&link, peer_close) {
        (_, Some(said)) => said,
        (Link::Quic(_), None) => close_info(&error),
        (Link::WebTransport(_), None) => web_close_info(&error),
    };
    set_closed(&shared, why);
    datagrams.abort();
    writer.abort();
}

/// Reads the reliable stream with a [`StreamDecoder`]. Says so on `finished` when the
/// other end finishes the stream between two messages.
async fn read_stream(
    mut recv: RecvHalf,
    close_records: bool,
    shared: SharedRef,
    connection: quinn::Connection,
    finished: oneshot::Sender<()>,
) {
    let broken = |why: &str| {
        set_closed(&shared, info(Side::Local, PROTOCOL, why));
        connection.close(VarInt::from_u32(PROTOCOL), why.as_bytes());
    };
    let mut decoder = StreamDecoder::new(close_records);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match recv.quic().read(&mut buffer).await {
            Ok(Some(read)) => match decoder.push(&buffer[..read]) {
                Ok(pieces) => {
                    for piece in pieces {
                        match piece {
                            Piece::Message(bytes) => lock(&shared).reliable.push_back(bytes),
                            Piece::Close { code, reason } => {
                                set_peer_close(&shared, info(Side::Remote, code, reason));
                            }
                        }
                    }
                }
                Err(why) => return broken(why),
            },
            Ok(None) => {
                return match decoder.finish() {
                    Ok(()) => {
                        let _ = finished.send(());
                    }
                    Err(why) => broken(why),
                };
            }
            Err(_) => return,
        }
    }
}

/// Queues each datagram. Over WebTransport, says on `session_closed` if the other end
/// closed its session.
async fn read_datagrams(link: Link, shared: SharedRef, session_closed: oneshot::Sender<()>) {
    loop {
        match link.read_datagram().await {
            Ok(bytes) => lock(&shared).unreliable.push_back(bytes),
            Err(Some(said)) => {
                set_peer_close(&shared, said);
                let _ = session_closed.send(());
                return;
            }
            Err(None) => return,
        }
    }
}

async fn write_stream(mut send: SendHalf, mut writes: mpsc::UnboundedReceiver<Write>) {
    while let Some(write) = writes.recv().await {
        let stream = send.quic();
        match write {
            Write::Message(bytes) => {
                let length = message_header(bytes.len());
                if stream.write_all(&length).await.is_err()
                    || stream.write_all(&bytes).await.is_err()
                {
                    return;
                }
            }
            Write::Close(code, reason) => {
                let _ = stream.write_all(&close_record(code, &reason)).await;
                let _ = stream.finish();
                return;
            }
            Write::Finish => {
                let _ = stream.finish();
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
    set_open(&shared);
    run(
        Link::Quic(connection),
        SendHalf::Quic(send),
        RecvHalf::Quic(recv),
        shared,
        commands,
        config.close_linger,
    )
    .await;
    let _ = tokio::time::timeout(config.close_linger, endpoint.wait_idle()).await;
}

/// A connecting client's state turns open, unless it was closed meanwhile.
pub(crate) fn set_open(shared: &SharedRef) {
    let mut shared = lock(shared);
    if shared.state == ConnectionState::Connecting {
        shared.state = ConnectionState::Open;
    }
}

/// The address a client's socket binds to: any, of the target's family.
pub(crate) async fn resolve(address: &QuicAddress) -> Result<(SocketAddr, SocketAddr), CloseInfo> {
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
    Ok((target, local))
}

type Established = (quinn::Endpoint, quinn::Connection, SendStream, RecvStream);

async fn establish(
    address: &QuicAddress,
    text: &str,
    config: &QuicConfig,
) -> Result<Established, CloseInfo> {
    let unreachable = |why: String| info(Side::Local, UNREACHABLE, why);
    let (target, local) = resolve(address).await?;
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
    client.transport_config(transport(config, 0, 0));
    Ok(client)
}
