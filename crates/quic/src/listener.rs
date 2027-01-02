//! A game server's end of QUIC, which takes browsers over WebTransport on the same
//! port.

use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use placewright_transport::close::{HANDSHAKE_FAILED, PROTOCOL, UNREACHABLE};
use placewright_transport::stream::PREAMBLE;
use placewright_transport::{
    lock, Connection, ConnectionState, ListenError, Listener, QuicAddress, Room, Side,
};
use quinn::VarInt;
use tokio::sync::{mpsc as async_mpsc, oneshot};
use tokio::task::JoinSet;

use crate::certificate::{provider, CertificateHash, ServerIdentity};
use crate::connection::{info, run, set_closed, transport, Command, Link, QuicConnection};
use crate::connection::{RecvHalf, SendHalf, Shared, SharedRef};
use crate::driver::Driver;
use crate::seat::{Seat, Seats, Settler, GAVE_WAY};
use crate::{webtransport, QuicConfig, ALPN, THREAD, WEBTRANSPORT_ALPN};

/// A connection whose handshake is done and whose stream has arrived, waiting for
/// [`QuicListener::accept_quic`].
pub(crate) struct Accepted {
    shared: SharedRef,
    commands: async_mpsc::UnboundedSender<Command>,
    remote: String,
    settler: Settler,
}

/// A connection whose handshake is done and whose stream has arrived.
pub(crate) struct Opened {
    pub link: Link,
    pub send: SendHalf,
    pub recv: RecvHalf,
    pub remote: String,
}

/// The certificate a listener presents now, and who wants to hear of the next.
struct Presented {
    hash: CertificateHash,
    watchers: Vec<Sender<CertificateHash>>,
}

/// A game server's end of QUIC: one `quinn` endpoint on one UDP port.
///
/// The endpoint is ours, made from the socket, and serves native clients and browsers
/// alike: a browser offers the protocol name `h3` where a native client offers
/// [`ALPN`], and its WebTransport session is handed out as a connection like any
/// other.
///
/// The listener presents a new certificate every
/// [`QuicConfig::certificate_renewal`]; connections already open keep theirs. Its
/// address changes with it, and [`QuicListener::renewals`] says when.
///
/// Dropping the listener stops it taking connections and closes those it has not
/// accepted; connections it has accepted carry on, and the port is freed when the last
/// of them is dropped.
pub struct QuicListener {
    /// The address as of the last [`QuicListener::accept_quic`].
    address: String,
    local: SocketAddr,
    presented: Arc<Mutex<Presented>>,
    arrived: Receiver<Accepted>,
    /// Dropped to say the listener is gone.
    _listening: oneshot::Sender<()>,
    driver: Arc<Driver>,
}

impl QuicListener {
    /// Listens on a local socket address, such as `127.0.0.1:0` for a port the system
    /// chooses, with the given certificate first. This waits for the endpoint to be
    /// ready.
    pub fn bind(
        local: &str,
        identity: &ServerIdentity,
        config: QuicConfig,
    ) -> Result<QuicListener, ListenError> {
        let local: SocketAddr = local
            .parse()
            .map_err(|_| ListenError::InvalidAddress(local.to_owned()))?;
        let socket = UdpSocket::bind(local).map_err(|error| match error.kind() {
            std::io::ErrorKind::AddrInUse => ListenError::AddressInUse(local.to_string()),
            std::io::ErrorKind::AddrNotAvailable => ListenError::InvalidAddress(local.to_string()),
            _ => ListenError::Failed(format!("cannot listen on {local}: {error}")),
        })?;
        let local = socket
            .local_addr()
            .map_err(|error| ListenError::Failed(format!("cannot listen on {local}: {error}")))?;
        let server = server_config(identity, &config).map_err(ListenError::Failed)?;
        let presented = Arc::new(Mutex::new(Presented {
            hash: identity.hash(),
            watchers: Vec::new(),
        }));

        let (ready, is_ready) = mpsc::channel();
        let (arrive, arrived) = mpsc::channel();
        let (listening, listener_gone) = oneshot::channel();
        let failed = ready.clone();
        let serving = Serving {
            config,
            ready,
            arrive,
            presented: presented.clone(),
        };
        let driver = Driver::start(
            THREAD,
            move |gone| serve(socket, server, serving, listener_gone, gone),
            move |why| {
                let _ = failed.send(Err(why));
            },
        );
        match is_ready.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Err(ListenError::Failed(why)),
            Err(_) => return Err(ListenError::Failed("the network thread stopped".to_owned())),
        }

        let mut listener = QuicListener {
            address: String::new(),
            local,
            presented,
            arrived,
            _listening: listening,
            driver: Arc::new(driver),
        };
        listener.address = listener.address_for(&local.ip().to_string());
        Ok(listener)
    }

    /// The socket address the listener is bound to, with the port the system chose.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// The hash of the certificate the listener presents now.
    pub fn certificate_hash(&self) -> CertificateHash {
        lock(&self.presented).hash
    }

    /// The address a client elsewhere connects to, reaching this listener's port by
    /// `host`: a listener bound to every interface cannot name the one a client sees.
    /// It carries the certificate presented now.
    pub fn address_for(&self, host: &str) -> String {
        QuicAddress {
            host: host.to_owned(),
            port: self.local.port(),
            certificate: self.certificate_hash(),
        }
        .to_string()
    }

    /// A channel that is told the hash of each certificate the listener presents from
    /// now on, as it starts presenting it.
    pub fn renewals(&self) -> Receiver<CertificateHash> {
        let (tell, told) = mpsc::channel();
        lock(&self.presented).watchers.push(tell);
        told
    }

    /// Takes the next connection, as the concrete type.
    pub fn accept_quic(&mut self) -> Option<QuicConnection> {
        let address = self.address_for(&self.local.ip().to_string());
        if address != self.address {
            self.address = address;
        }
        let accepted = self.arrived.try_recv().ok()?;
        let (shared, commands) = (accepted.shared, accepted.commands);
        let driver = self.driver.clone();
        let connection = QuicConnection::new(shared, commands, accepted.remote, driver);
        Some(connection.settled_by(accepted.settler))
    }
}

impl Listener for QuicListener {
    /// The address of the bound socket and the certificate's hash, as of the last
    /// accept.
    fn address(&self) -> &str {
        &self.address
    }

    fn accept(&mut self) -> Option<Box<dyn Connection>> {
        self.accept_quic()
            .map(|c| Box::new(c) as Box<dyn Connection>)
    }
}

fn server_config(
    identity: &ServerIdentity,
    config: &QuicConfig,
) -> Result<quinn::ServerConfig, String> {
    let mut tls = rustls::ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(vec![identity.certificate()], identity.key())
        .map_err(|e| format!("the certificate cannot be used: {e}"))?;
    tls.alpn_protocols = vec![ALPN.to_vec(), WEBTRANSPORT_ALPN.to_vec()];
    let crypto =
        quinn::crypto::rustls::QuicServerConfig::try_from(tls).map_err(|e| e.to_string())?;
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    // Before the protocol is known, room for a browser's: its session's request
    // stream and ours, and HTTP/3's control stream and the two of its header
    // compression. A native client is given the same and uses one.
    server.transport_config(transport(config, 2, 3));
    Ok(server)
}

/// How many handshakes may be under way before a client has to show that its address is
/// its own, which costs it one more round trip: else packets with made-up addresses could
/// take every place.
const HANDSHAKES_UNPROVEN: usize = 32;

/// What the listener's thread is given.
struct Serving {
    config: QuicConfig,
    ready: Sender<Result<(), String>>,
    arrive: Sender<Accepted>,
    presented: Arc<Mutex<Presented>>,
}

/// The listener's thread: makes the endpoint, takes connections until the listener is
/// dropped, renews the certificate while it does, and runs every connection until the
/// last handle is dropped.
async fn serve(
    socket: UdpSocket,
    server: quinn::ServerConfig,
    serving: Serving,
    mut listener_gone: oneshot::Receiver<()>,
    mut gone: oneshot::Receiver<()>,
) {
    let Serving {
        config,
        ready,
        arrive,
        presented,
    } = serving;
    let endpoint = match quinn::Endpoint::new(
        quinn::EndpointConfig::default(),
        Some(server),
        socket,
        Arc::new(quinn::TokioRuntime),
    ) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            let _ = ready.send(Err(format!("cannot start the endpoint: {error}")));
            return;
        }
    };
    let _ = ready.send(Ok(()));

    let renewal = config.certificate_renewal;
    let mut renew = tokio::time::interval_at(tokio::time::Instant::now() + renewal, renewal);
    let mut connections = JoinSet::new();
    let mut accepting = true;
    let seats = Seats::new(config.most_connections);
    // Held once more by each connection that is not handed out yet.
    let shaking = Arc::new(());
    loop {
        tokio::select! {
            incoming = endpoint.accept(), if accepting => match incoming {
                Some(incoming) => {
                    let proven = incoming.remote_address_validated();
                    // Nor does anybody give way for an address that may be made up.
                    let many = Arc::strong_count(&shaking) > HANDSHAKES_UNPROVEN;
                    if !proven && (many || seats.are_taken()) {
                        let _ = incoming.retry();
                    } else if let Some(seat) = seats.take(incoming.remote_address(), proven) {
                        let shaking = shaking.clone();
                        let arrive = arrive.clone();
                        let open = endpoint.clone();
                        connections.spawn(serve_one(incoming, open, arrive, config, seat, shaking));
                    } else {
                        incoming.refuse();
                    }
                }
                None => accepting = false,
            },
            _ = renew.tick(), if accepting => renew_certificate(&endpoint, &config, &presented),
            _ = &mut listener_gone, if accepting => {
                accepting = false;
                endpoint.set_server_config(None);
            }
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            _ = &mut gone => break,
        }
    }
    // Every handle is gone, so each connection is closing: let them finish, then let
    // the endpoint send its last packets.
    drop(arrive);
    let finishing = async { while connections.join_next().await.is_some() {} };
    let _ = tokio::time::timeout(config.close_linger * 2, finishing).await;
    let _ = tokio::time::timeout(config.close_linger, endpoint.wait_idle()).await;
}

/// Makes a new certificate and presents it to every connection from now on. One that
/// cannot be made leaves the old in place, and says so.
fn renew_certificate(
    endpoint: &quinn::Endpoint,
    config: &QuicConfig,
    presented: &Mutex<Presented>,
) {
    let renewed = ServerIdentity::generate_for(config.certificate_lifetime).and_then(|identity| {
        let server = server_config(&identity, config)?;
        Ok((identity.hash(), server))
    });
    match renewed {
        Ok((hash, server)) => {
            endpoint.set_server_config(Some(server));
            let mut presented = lock(presented);
            presented.hash = hash;
            presented
                .watchers
                .retain(|watcher| watcher.send(hash).is_ok());
        }
        Err(why) => eprintln!("warning: the game server's certificate was not renewed: {why}"),
    }
}

/// Runs one connection from its first packet until it has gone, or has to give way.
async fn serve_one(
    incoming: quinn::Incoming,
    endpoint: quinn::Endpoint,
    arrive: Sender<Accepted>,
    config: QuicConfig,
    seat: Seat,
    shaking: Arc<()>,
) {
    let opened = tokio::select! {
        opened = handshake(incoming, &endpoint, &config, &seat) => opened,
        () = seat.is_wanted() => return seat.give_way(),
    };
    drop(shaking);
    let Some(Opened {
        link,
        send,
        recv,
        remote,
    }) = opened
    else {
        return;
    };
    let shared = Shared::new(ConnectionState::Open, Room::AT_SERVER);
    let (commands, to_run) = async_mpsc::unbounded_channel();
    let accepted = Accepted {
        shared: shared.clone(),
        commands,
        remote,
        settler: seat.settler(),
    };
    // If the listener is gone, the handle goes with the message and the connection
    // closes as a dropped one does.
    let _ = arrive.send(accepted);
    let largest = config.largest_received;
    let running = run(link, send, recv, shared.clone(), to_run, &config, largest);
    tokio::pin!(running);
    tokio::select! {
        () = &mut running => return,
        () = seat.is_wanted() => {
            set_closed(&shared, info(Side::Local, UNREACHABLE, GAVE_WAY));
            seat.give_way();
        }
    }
    running.await;
}

/// Completes one incoming connection by the protocol it offers, and waits for its stream.
async fn handshake(
    incoming: quinn::Incoming,
    endpoint: &quinn::Endpoint,
    config: &QuicConfig,
    seat: &Seat,
) -> Option<Opened> {
    let mut connecting = incoming.accept().ok()?;
    let protocol = tokio::time::timeout(config.connect_timeout, connecting.handshake_data())
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|data| data.downcast::<quinn::crypto::rustls::HandshakeData>().ok())
        .and_then(|data| data.protocol);
    if protocol.as_deref() == Some(WEBTRANSPORT_ALPN) {
        if !seat.seats.take_browsers(endpoint.open_connections()) {
            return None;
        }
        return webtransport::accept(connecting, config, seat).await;
    }
    let connection = tokio::time::timeout(config.connect_timeout, connecting);
    let connection = connection.await.ok()?.ok()?;
    seat.connected(&connection);
    if protocol.as_deref() != Some(ALPN) {
        let why = b"this server speaks another protocol";
        connection.close(VarInt::from_u32(HANDSHAKE_FAILED), why);
        return None;
    }

    let stream = async {
        let (send, mut recv) = connection.accept_bi().await.ok()?;
        let mut preamble = [0; PREAMBLE.len()];
        recv.read_exact(&mut preamble).await.ok()?;
        (preamble == PREAMBLE).then_some((send, recv))
    };
    let Ok(Some((send, recv))) = tokio::time::timeout(config.connect_timeout, stream).await else {
        let why = b"the reliable stream did not open";
        connection.close(VarInt::from_u32(PROTOCOL), why);
        return None;
    };
    Some(Opened {
        remote: connection.remote_address().to_string(),
        link: Link::Quic(connection),
        send: SendHalf::Quic(send),
        recv: RecvHalf::Quic(recv),
    })
}
