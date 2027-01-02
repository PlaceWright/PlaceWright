//! One connection, native QUIC or WebTransport: the handle a game holds, the tasks on
//! the endpoint's thread that move its bytes, and the native client's connector.

use std::future::poll_fn;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bytes::Bytes;
use placewright_transport::close::{HANDSHAKE_FAILED, PROTOCOL, TIMED_OUT, UNREACHABLE};
use placewright_transport::stream::{
    close_record, hop_record, message_header, Piece, StreamDecoder, MAX_MESSAGE, PREAMBLE,
};
use placewright_transport::{
    lock, Carried, Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, Inbox,
    QuicAddress, Room, SendError, Side,
};
use quinn::{ConnectionError, RecvStream, SendStream, TransportErrorCode, VarInt};
use tokio::sync::{mpsc, oneshot, Notify};

use crate::certificate::{provider, CertificateHash, PinnedCertificate};
use crate::client::{self, resolve, Endpoint, Established};
use crate::driver::Driver;
use crate::seat::Settler;
use crate::{QuicConfig, ALPN, QUIC_MAX_DATAGRAM};

/// The code HTTP/3 closes with when nothing went wrong, `H3_NO_ERROR`.
const H3_NO_ERROR: u64 = 0x100;

/// The highest of the codes HTTP/3 and its parts give errors (QPACK's end at 0x3ff).
const H3_LAST_CODE: u64 = 0x3ff;

/// The most bytes of the reliable stream the other end may have under way or unread by us:
/// `quinn`'s own, which fills 100 Mbit/s over a tenth of a second. It holds for all the
/// streams of a connection together, so that those nobody reads take no memory of their
/// own.
const RECEIVE_WINDOW: u32 = 1_250_000;

/// The most bytes of datagrams `quinn` keeps until our task has taken them, which it does
/// at once.
const DATAGRAMS_UNREAD: usize = 256 * 1024;

/// What a connection's handle and its tasks share.
pub(crate) struct Shared {
    state: ConnectionState,
    inbox: Inbox,
    /// The largest datagram the path took when the connection opened.
    path_max_datagram: Option<usize>,
    /// Over WebTransport, why the other end said it was closing, from its close record
    /// or its session's close.
    peer_close: Option<CloseInfo>,
    /// The connection once it is open, for its round trip.
    open: Option<quinn::Connection>,
    /// The bytes of reliable messages that are not yet handed to `quinn`.
    unsent: usize,
    /// When the message was queued that is being handed to `quinn`.
    sending_since: Option<Instant>,
    /// How long the far side of a relay at the other end takes, in seconds, if there is
    /// one.
    beyond: Option<f64>,
    /// Told of everything that arrives, of room to send and of the close.
    changed: Arc<Notify>,
}

pub(crate) type SharedRef = Arc<Mutex<Shared>>;

impl Shared {
    /// A connection's, with so much room for what arrives.
    pub fn new(state: ConnectionState, room: Room) -> SharedRef {
        Arc::new(Mutex::new(Shared {
            state,
            inbox: Inbox::new(room),
            path_max_datagram: None,
            peer_close: None,
            open: None,
            unsent: 0,
            sending_since: None,
            beyond: None,
            changed: Arc::default(),
        }))
    }

    /// What is told of every change.
    pub fn changed(&self) -> Arc<Notify> {
        self.changed.clone()
    }

    pub fn state(&self) -> &ConnectionState {
        &self.state
    }

    /// The next message that has arrived on a channel.
    pub fn next(&mut self, channel: Channel) -> Option<Vec<u8>> {
        self.inbox.pop(channel)
    }

    /// Whether nothing waits on a channel.
    pub fn is_empty(&self, channel: Channel) -> bool {
        self.inbox.is_empty(channel)
    }

    fn arrived(&mut self, channel: Channel, message: Vec<u8>) {
        self.inbox.push(channel, message);
        self.changed.notify_one();
    }

    /// Whether the other end is hopelessly behind with what it is sent.
    fn too_far_behind(&self, config: &QuicConfig) -> bool {
        self.unsent > config.most_unsent
            && (self.sending_since).is_some_and(|since| since.elapsed() > config.too_far_behind)
    }

    pub fn unsent(&self) -> usize {
        self.unsent
    }

    /// How long a message takes to the far end and back, in seconds.
    pub fn round_trip(&self) -> Option<f64> {
        let here = self.open.as_ref()?.rtt().as_secs_f64();
        Some(here + self.beyond.unwrap_or(0.0))
    }

    fn carried(&self) -> Option<Carried> {
        let stats = self.open.as_ref()?.stats();
        Some(Carried {
            received: stats.udp_rx.bytes,
            sent: stats.udp_tx.bytes,
        })
    }
}

/// Hands a message to a connection's tasks, if it may be sent.
pub(crate) fn queue(
    shared: &SharedRef,
    commands: &mpsc::UnboundedSender<Command>,
    channel: Channel,
    bytes: &[u8],
) -> Result<(), SendError> {
    let max = match channel {
        Channel::Reliable => MAX_MESSAGE,
        Channel::Unreliable => QUIC_MAX_DATAGRAM,
    };
    if bytes.len() > max {
        let size = bytes.len();
        return Err(SendError::TooLarge { size, max });
    }
    let command = {
        let mut shared = lock(shared);
        if matches!(shared.state, ConnectionState::Closed(_)) {
            return Err(SendError::Closed);
        }
        match channel {
            Channel::Reliable => {
                shared.unsent += bytes.len();
                Command::Reliable(bytes.to_vec(), Instant::now())
            }
            Channel::Unreliable => Command::Unreliable(Bytes::copy_from_slice(bytes)),
        }
    };
    commands.send(command).map_err(|_| SendError::Closed)
}

/// Closes a connection from this end, unless it is closed already.
pub(crate) fn close(
    shared: &SharedRef,
    commands: &mpsc::UnboundedSender<Command>,
    code: u32,
    reason: &str,
) {
    if matches!(lock(shared).state, ConnectionState::Closed(_)) {
        return;
    }
    set_closed(shared, info(Side::Local, code, reason));
    let _ = commands.send(Command::Close {
        code,
        reason: reason.to_owned(),
    });
}

/// Closes the connection's state, unless it is closed already.
pub(crate) fn set_closed(shared: &SharedRef, info: CloseInfo) {
    let mut shared = lock(shared);
    if !matches!(shared.state, ConnectionState::Closed(_)) {
        shared.state = ConnectionState::Closed(info);
        shared.inbox.shut();
        shared.changed.notify_one();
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
    /// A message, and when it was queued.
    Reliable(Vec<u8>, Instant),
    Unreliable(Bytes),
    /// A relay's word on its far side, in seconds.
    Hop(f64),
    Close {
        code: u32,
        reason: String,
    },
}

/// One end of a connection, native QUIC or WebTransport. Every call returns at once.
/// It is `Send`, so a game server on another thread can hold it. Dropping it closes
/// it with code 0; dropping the last handle of an endpoint waits for its closes to be
/// sent, at most a few [`CLOSE_LINGER`](crate::CLOSE_LINGER)s.
pub struct QuicConnection {
    shared: SharedRef,
    commands: mpsc::UnboundedSender<Command>,
    remote: String,
    /// What a listener is told with that somebody has joined over it.
    settler: Option<Settler>,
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
            settler: None,
            _driver: driver,
        }
    }

    pub(crate) fn settled_by(mut self, settler: Settler) -> QuicConnection {
        self.settler = Some(settler);
        self
    }

    /// The largest datagram the network path took when the connection opened, as
    /// `quinn` measured it. `None` before then. [`Connection::max_datagram_size`] is
    /// the fixed [`QUIC_MAX_DATAGRAM`], which is never more than this.
    pub fn path_max_datagram(&self) -> Option<usize> {
        lock(&self.shared).path_max_datagram
    }

    /// The bytes that have arrived on a channel and wait to be taken, with what each
    /// message costs besides.
    pub fn waiting(&self, channel: Channel) -> usize {
        lock(&self.shared).inbox.waiting(channel)
    }
}

impl Connection for QuicConnection {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        queue(&self.shared, &self.commands, channel, bytes)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        lock(&self.shared).next(channel)
    }

    fn state(&self) -> ConnectionState {
        lock(&self.shared).state.clone()
    }

    fn close(&mut self, code: u32, reason: &str) {
        close(&self.shared, &self.commands, code, reason);
    }

    fn max_datagram_size(&self) -> usize {
        QUIC_MAX_DATAGRAM
    }

    fn remote_address(&self) -> &str {
        &self.remote
    }

    fn round_trip(&self) -> Option<f64> {
        lock(&self.shared).round_trip()
    }

    fn carried(&self) -> Option<Carried> {
        lock(&self.shared).carried()
    }

    fn relayed(&self) -> bool {
        lock(&self.shared).beyond.is_some()
    }

    fn settle(&mut self) {
        if let Some(settler) = &self.settler {
            settler.settle();
        }
    }

    fn unsent(&self) -> usize {
        lock(&self.shared).unsent
    }
}

impl Drop for QuicConnection {
    fn drop(&mut self) {
        self.close(0, "");
    }
}

/// The `quinn` settings both ends share: the idle timeout, the keep-alive, how much may
/// arrive unread, and how many streams the other end may open.
pub(crate) fn transport(config: &QuicConfig, bidi: u32, uni: u32) -> Arc<quinn::TransportConfig> {
    let mut transport = quinn::TransportConfig::default();
    transport.max_idle_timeout(quinn::IdleTimeout::try_from(config.idle_timeout).ok());
    transport.keep_alive_interval(Some(config.keep_alive_interval));
    transport.stream_receive_window(VarInt::from_u32(RECEIVE_WINDOW));
    transport.receive_window(VarInt::from_u32(RECEIVE_WINDOW));
    transport.datagram_receive_buffer_size(Some(DATAGRAMS_UNREAD));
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
    Message(Vec<u8>, Instant),
    Hop(f64),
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
/// closes the connection with the code. It waits at most the linger for the other end.
///
/// What arrives is read only while there is room for it, so QUIC's flow control holds the
/// reliable stream at the other end. Datagrams, keep-alives and the close have no part in
/// that and go on. `largest` is the largest message taken.
pub(crate) async fn run(
    link: Link,
    send: SendHalf,
    recv: RecvHalf,
    shared: SharedRef,
    mut commands: mpsc::UnboundedReceiver<Command>,
    config: &QuicConfig,
    largest: usize,
) {
    let connection = link.quic().clone();
    {
        let mut shared = lock(&shared);
        shared.path_max_datagram = connection.max_datagram_size();
        shared.open = Some(connection.clone());
    }
    let (finished, mut peer_finished) = oneshot::channel();
    let reader = tokio::spawn(read_stream(
        recv,
        StreamDecoder::new(link.close_records()).taking_at_most(largest),
        shared.clone(),
        connection.clone(),
        finished,
    ));
    let (session_closed, mut session_ended) = oneshot::channel();
    let datagrams = tokio::spawn(read_datagrams(link.clone(), shared.clone(), session_closed));
    let (writes, to_write) = mpsc::unbounded_channel();
    let writer = tokio::spawn(write_stream(send, to_write, shared.clone()));

    let mut peer_has_finished = false;
    let mut session_open = true;
    let close = loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Reliable(bytes, queued)) => {
                    let _ = writes.send(Write::Message(bytes, queued));
                    if lock(&shared).too_far_behind(config) {
                        let why = "the connection is too slow for the game";
                        set_closed(&shared, info(Side::Local, TIMED_OUT, why));
                        break Some((TIMED_OUT, why.to_owned()));
                    }
                }
                Some(Command::Unreliable(bytes)) => link.send_datagram(bytes),
                Some(Command::Hop(seconds)) => {
                    let _ = writes.send(Write::Hop(seconds));
                }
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
            let _ = tokio::time::timeout(config.close_linger, &mut peer_finished).await;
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
    lock(&shared).open = None;
    set_closed(&shared, why);
    datagrams.abort();
    writer.abort();
}

/// Reads the reliable stream with a [`StreamDecoder`], while there is room for what comes.
/// Says so on `finished` when the other end finishes the stream between two messages.
async fn read_stream(
    mut recv: RecvHalf,
    mut decoder: StreamDecoder,
    shared: SharedRef,
    connection: quinn::Connection,
    finished: oneshot::Sender<()>,
) {
    let broken = |why: &str| {
        set_closed(&shared, info(Side::Local, PROTOCOL, why));
        connection.close(VarInt::from_u32(PROTOCOL), why.as_bytes());
    };
    let mut buffer = vec![0; 64 * 1024];
    loop {
        poll_fn(|context| lock(&shared).inbox.poll_room(context)).await;
        match recv.quic().read(&mut buffer).await {
            Ok(Some(read)) => match decoder.push(&buffer[..read]) {
                Ok(pieces) => {
                    for piece in pieces {
                        match piece {
                            Piece::Message(bytes) => {
                                lock(&shared).arrived(Channel::Reliable, bytes);
                            }
                            Piece::Hop(seconds) => lock(&shared).beyond = Some(seconds),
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
            Ok(bytes) => lock(&shared).arrived(Channel::Unreliable, bytes),
            Err(Some(said)) => {
                set_peer_close(&shared, said);
                let _ = session_closed.send(());
                return;
            }
            Err(None) => return,
        }
    }
}

async fn write_stream(
    mut send: SendHalf,
    mut writes: mpsc::UnboundedReceiver<Write>,
    shared: SharedRef,
) {
    while let Some(write) = writes.recv().await {
        let stream = send.quic();
        match write {
            Write::Message(bytes, queued) => {
                lock(&shared).sending_since = Some(queued);
                let length = message_header(bytes.len());
                if stream.write_all(&length).await.is_err()
                    || stream.write_all(&bytes).await.is_err()
                {
                    return;
                }
                let mut shared = lock(&shared);
                shared.unsent -= bytes.len();
                shared.sending_since = None;
                shared.changed.notify_one();
            }
            Write::Hop(seconds) => {
                if stream.write_all(&hop_record(seconds)).await.is_err() {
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
        let shown = address.to_owned();
        client::connect(address, self.config, |_| shown, establish)
    }
}

impl Connector for QuicConnector {
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        self.connect_quic(address)
            .map(|c| Box::new(c) as Box<dyn Connection>)
    }
}

/// A connecting client's state turns open, unless it was closed meanwhile.
pub(crate) fn set_open(shared: &SharedRef) {
    let mut shared = lock(shared);
    if shared.state == ConnectionState::Connecting {
        shared.state = ConnectionState::Open;
    }
}

async fn establish(
    address: &QuicAddress,
    text: &str,
    config: &QuicConfig,
) -> Result<Established, CloseInfo> {
    let unreachable = |why: String| info(Side::Local, UNREACHABLE, why);
    let (target, local) = resolve(address).await?;
    let endpoint = quinn::Endpoint::client(local)
        .map_err(|e| unreachable(format!("cannot open a socket: {e}")))?;
    let (connection, send, recv) = reach(&endpoint, target, address, text, config).await?;
    Ok(Established {
        endpoint: Endpoint::Quic(endpoint),
        link: Link::Quic(connection),
        send: SendHalf::Quic(send),
        recv: RecvHalf::Quic(recv),
    })
}

/// Connects an endpoint to the game server at `target`, which must hold the address's
/// certificate, and opens the stream. `text` is the address as errors name it.
pub(crate) async fn reach(
    endpoint: &quinn::Endpoint,
    target: std::net::SocketAddr,
    address: &QuicAddress,
    text: &str,
    config: &QuicConfig,
) -> Result<(quinn::Connection, SendStream, RecvStream), CloseInfo> {
    let unreachable = |why: String| info(Side::Local, UNREACHABLE, why);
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
    Ok((connection, send, recv))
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
