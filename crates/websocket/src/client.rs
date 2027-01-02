//! The native client's end: a WebSocket to the coordinator on a thread of its own.

use std::future::poll_fn;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use placewright_http1::{authority, USER_AGENT};
use placewright_quic::Driver;
use placewright_transport::address::{relay_path, split_relay};
use placewright_transport::close::UNREACHABLE;
use placewright_transport::mux::{Arrived, CONNECT_TIMEOUT};
use placewright_transport::stream::MAX_MESSAGE;
use placewright_transport::{
    lock, Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, Inbox, Room,
    SendError, Side, NETWORK_MAX_DATAGRAM,
};
use rustls::pki_types::ServerName;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Error;
use tokio_tungstenite::{client_async_with_config, WebSocketStream};

use crate::socket::{info, socket_config, Socket};

struct Shared {
    state: ConnectionState,
    inbox: Inbox,
    round_trip: Option<f64>,
}

type SharedRef = Arc<Mutex<Shared>>;

fn set_closed(shared: &SharedRef, why: CloseInfo) {
    let mut shared = lock(shared);
    if !matches!(shared.state, ConnectionState::Closed(_)) {
        shared.state = ConnectionState::Closed(why);
        shared.inbox.shut();
    }
}

enum Command {
    Reliable(Vec<u8>),
    Unreliable(Vec<u8>),
    Close { code: u32, reason: String },
}

/// Where the coordinator is and how it is trusted.
#[derive(Clone)]
struct Target {
    host: String,
    port: u16,
    /// `None` for plain HTTP.
    tls: Option<Arc<rustls::ClientConfig>>,
}

/// The native client's way to a game server through the coordinator. Each connection has
/// a thread of its own, as over QUIC.
#[derive(Clone)]
pub struct WebSocketConnector {
    target: Target,
}

impl WebSocketConnector {
    /// Connects through the coordinator at `host` and `port`, which must pass `tls`'s
    /// checks: the ones the coordinator's API is asked with. `None` is plain HTTP.
    pub fn new(
        host: &str,
        port: u16,
        tls: Option<Arc<rustls::ClientConfig>>,
    ) -> WebSocketConnector {
        WebSocketConnector {
            target: Target {
                host: host.to_owned(),
                port,
                tls,
            },
        }
    }
}

impl Connector for WebSocketConnector {
    /// Starts a WebSocket to the relay the address carries, returned at once in
    /// [`ConnectionState::Connecting`]. One that does not open closes with
    /// [`UNREACHABLE`] and why.
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        let (direct, pass) = split_relay(address);
        let path = (pass.and_then(relay_path))
            .ok_or_else(|| ConnectError::InvalidAddress(direct.to_owned()))?;
        let shared = Arc::new(Mutex::new(Shared {
            state: ConnectionState::Connecting,
            inbox: Inbox::new(Room::AT_CLIENT),
            round_trip: None,
        }));
        let (commands, to_run) = mpsc::unbounded_channel();
        let target = self.target.clone();
        let (run_shared, fail_shared) = (shared.clone(), shared.clone());
        let driver = Driver::start(
            "placewright-websocket",
            move |gone| run(target, path, run_shared, to_run, gone),
            move |why| set_closed(&fail_shared, info(Side::Local, UNREACHABLE, why)),
        );
        Ok(Box::new(WebSocketConnection {
            shared,
            commands,
            remote: direct.to_owned(),
            _driver: driver,
        }))
    }
}

/// The client's end of a WebSocket. Dropping it closes it with code 0, and waits a
/// moment for that to be sent.
struct WebSocketConnection {
    shared: SharedRef,
    commands: mpsc::UnboundedSender<Command>,
    remote: String,
    /// Dropped last, which ends the thread.
    _driver: Driver,
}

impl Connection for WebSocketConnection {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        let max = match channel {
            Channel::Reliable => MAX_MESSAGE,
            Channel::Unreliable => NETWORK_MAX_DATAGRAM,
        };
        if bytes.len() > max {
            let size = bytes.len();
            return Err(SendError::TooLarge { size, max });
        }
        if self.is_closed() {
            return Err(SendError::Closed);
        }
        let command = match channel {
            Channel::Reliable => Command::Reliable(bytes.to_vec()),
            Channel::Unreliable => Command::Unreliable(bytes.to_vec()),
        };
        self.commands.send(command).map_err(|_| SendError::Closed)
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        lock(&self.shared).inbox.pop(channel)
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
        NETWORK_MAX_DATAGRAM
    }

    fn remote_address(&self) -> &str {
        &self.remote
    }

    fn round_trip(&self) -> Option<f64> {
        lock(&self.shared).round_trip
    }
}

impl Drop for WebSocketConnection {
    fn drop(&mut self) {
        self.close(0, "");
    }
}

/// The thread: opens the socket, then carries it to its end.
async fn run(
    target: Target,
    path: String,
    shared: SharedRef,
    mut commands: mpsc::UnboundedReceiver<Command>,
    gone: oneshot::Receiver<()>,
) {
    let limit = Duration::from_secs_f64(CONNECT_TIMEOUT);
    let opened = tokio::select! {
        opened = tokio::time::timeout(limit, open(&target, &path)) => opened,
        // The handle was dropped while connecting.
        _ = gone => return,
    };
    let socket = match opened {
        Ok(Ok(socket)) => socket,
        Ok(Err(why)) => return set_closed(&shared, info(Side::Local, UNREACHABLE, why)),
        Err(_) => {
            let at = authority(&target.host, target.port);
            let why = format!("{at} did not open a WebSocket within {CONNECT_TIMEOUT} s");
            return set_closed(&shared, info(Side::Local, UNREACHABLE, why));
        }
    };
    {
        let mut shared = lock(&shared);
        if shared.state == ConnectionState::Connecting {
            shared.state = ConnectionState::Open;
        }
    }
    let mut socket = Socket::new(socket, false, MAX_MESSAGE);
    loop {
        let full = !lock(&shared).inbox.has_room();
        socket.mux.hold(full);
        tokio::select! {
            () = poll_fn(|context| lock(&shared).inbox.poll_room(context)), if full => {}
            command = commands.recv() => {
                let Some(command) = command else {
                    // The handle closes before it lets go, so this end is over.
                    return socket.finish().await;
                };
                let mut next = Some(command);
                // Everything queued goes before the socket is looked at again.
                while let Some(command) = next {
                    match command {
                        Command::Reliable(bytes) => socket.mux.send_reliable(&bytes),
                        Command::Unreliable(bytes) => {
                            let now = socket.now();
                            socket.mux.send_unreliable(bytes, now);
                        }
                        Command::Close { code, reason } => {
                            socket.mux.close(code, &reason);
                            return socket.finish().await;
                        }
                    }
                    next = commands.try_recv().ok();
                }
            }
            arrived = socket.next() => match arrived {
                Ok(arrived) => {
                    let mut closed = None;
                    {
                        let mut shared = lock(&shared);
                        shared.round_trip = socket.mux.whole_round_trip();
                        for arrived in arrived {
                            match arrived {
                                Arrived::Reliable(bytes) => {
                                    shared.inbox.push(Channel::Reliable, bytes);
                                }
                                Arrived::Unreliable(bytes) => {
                                    shared.inbox.push(Channel::Unreliable, bytes);
                                }
                                Arrived::Close { code, reason } => {
                                    closed = Some(info(Side::Remote, code, reason));
                                }
                            }
                        }
                    }
                    if let Some(why) = closed {
                        set_closed(&shared, why);
                        return socket.finish().await;
                    }
                }
                Err(why) => {
                    let ours = why.by == Side::Local;
                    if ours {
                        socket.mux.close(why.code, &why.reason);
                    }
                    set_closed(&shared, why);
                    return socket.finish().await;
                }
            },
        }
    }
}

/// A stream the handshake runs over, plain or secure.
trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<S: AsyncRead + AsyncWrite + Unpin + Send> Stream for S {}

/// Opens the socket. An error is why it did not, in words.
async fn open(target: &Target, path: &str) -> Result<WebSocketStream<Box<dyn Stream>>, String> {
    let at = authority(&target.host, target.port);
    let tcp = TcpStream::connect((target.host.as_str(), target.port))
        .await
        .map_err(|error| format!("cannot connect to {at}: {error}"))?;
    let _ = tcp.set_nodelay(true);
    let (scheme, stream): (_, Box<dyn Stream>) = match &target.tls {
        None => ("ws", Box::new(tcp)),
        Some(tls) => {
            let name = ServerName::try_from(target.host.clone())
                .map_err(|_| format!("`{}` is not a host name", target.host))?;
            let secure = tokio_rustls::TlsConnector::from(tls.clone());
            let stream = secure
                .connect(name, tcp)
                .await
                .map_err(|error| format!("{at}: {}", refusal(&error)))?;
            ("wss", Box::new(stream))
        }
    };
    let mut request = format!("{scheme}://{at}{path}")
        .into_client_request()
        .map_err(|error| format!("{at}: {error}"))?;
    let headers = request.headers_mut();
    headers.insert("User-Agent", HeaderValue::from_static(USER_AGENT));
    match client_async_with_config(request, stream, Some(socket_config())).await {
        Ok((socket, _)) => Ok(socket),
        Err(Error::Http(answer)) => {
            let status = answer.status().as_u16();
            Err(format!("{at} answered with status {status}"))
        }
        Err(error) => Err(format!("{at}: {error}")),
    }
}

/// Words for a secure connection that failed; our own reason reads as it is.
fn refusal(error: &std::io::Error) -> String {
    let inner = error.get_ref().and_then(|e| e.downcast_ref());
    match inner {
        Some(rustls::Error::InvalidCertificate(rustls::CertificateError::Other(why))) => {
            format!("the server is refused: {}", why.0)
        }
        Some(tls) => format!("the secure connection failed: {tls}"),
        None => format!("the secure connection failed: {error}"),
    }
}
