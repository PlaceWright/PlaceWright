//! A game server's end of QUIC.

use std::net::{SocketAddr, UdpSocket};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use placewright_transport::close::{HANDSHAKE_FAILED, PROTOCOL};
use placewright_transport::{Connection, ConnectionState, ListenError, Listener};
use quinn::VarInt;
use tokio::sync::{mpsc as async_mpsc, oneshot};
use tokio::task::JoinSet;

use crate::address::QuicAddress;
use crate::certificate::{provider, CertificateHash, ServerIdentity};
use crate::connection::{run, transport, Command, QuicConnection, Shared, SharedRef, PREAMBLE};
use crate::driver::Driver;
use crate::{QuicConfig, ALPN};

/// A connection whose handshake is done and whose stream has arrived, waiting for
/// [`QuicListener::accept_quic`].
struct Accepted {
    shared: SharedRef,
    commands: async_mpsc::UnboundedSender<Command>,
    remote: String,
}

/// A game server's end of QUIC: one `quinn` endpoint on one UDP port.
///
/// The endpoint is ours, made from the socket, so the same port can later serve
/// browsers over WebTransport: they offer the protocol name `h3` where a native client
/// offers [`ALPN`].
///
/// Dropping the listener stops it taking connections and closes those it has not
/// accepted; connections it has accepted carry on, and the port is freed when the last
/// of them is dropped.
pub struct QuicListener {
    address: String,
    local: SocketAddr,
    hash: CertificateHash,
    arrived: Receiver<Accepted>,
    /// Dropped to say the listener is gone.
    _listening: oneshot::Sender<()>,
    driver: Arc<Driver>,
}

impl QuicListener {
    /// Listens on a local socket address, such as `127.0.0.1:0` for a port the system
    /// chooses, with the given certificate. This waits for the endpoint to be ready.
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

        let (ready, is_ready) = mpsc::channel();
        let (arrive, arrived) = mpsc::channel();
        let (listening, listener_gone) = oneshot::channel();
        let failed = ready.clone();
        let driver = Driver::start(
            move |gone| serve(socket, server, config, ready, arrive, listener_gone, gone),
            move |why| {
                let _ = failed.send(Err(why));
            },
        );
        match is_ready.recv() {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Err(ListenError::Failed(why)),
            Err(_) => return Err(ListenError::Failed("the network thread stopped".to_owned())),
        }

        let hash = identity.hash();
        let address = QuicAddress {
            host: local.ip().to_string(),
            port: local.port(),
            certificate: hash,
        };
        Ok(QuicListener {
            address: address.to_string(),
            local,
            hash,
            arrived,
            _listening: listening,
            driver: Arc::new(driver),
        })
    }

    /// The socket address the listener is bound to, with the port the system chose.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    /// The hash of the certificate the listener presents.
    pub fn certificate_hash(&self) -> CertificateHash {
        self.hash
    }

    /// The address a client elsewhere connects to, reaching this listener's port by
    /// `host`: a listener bound to every interface cannot name the one a client sees.
    pub fn address_for(&self, host: &str) -> String {
        QuicAddress {
            host: host.to_owned(),
            port: self.local.port(),
            certificate: self.hash,
        }
        .to_string()
    }

    /// Takes the next connection, as the concrete type.
    pub fn accept_quic(&mut self) -> Option<QuicConnection> {
        let accepted = self.arrived.try_recv().ok()?;
        Some(QuicConnection::new(
            accepted.shared,
            accepted.commands,
            accepted.remote,
            self.driver.clone(),
        ))
    }
}

impl Listener for QuicListener {
    /// The address of the bound socket and the certificate's hash.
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
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let crypto =
        quinn::crypto::rustls::QuicServerConfig::try_from(tls).map_err(|e| e.to_string())?;
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    server.transport_config(transport(config, 1));
    Ok(server)
}

/// The listener's thread: makes the endpoint, takes connections until the listener is
/// dropped, and runs every connection until the last handle is dropped.
async fn serve(
    socket: UdpSocket,
    server: quinn::ServerConfig,
    config: QuicConfig,
    ready: Sender<Result<(), String>>,
    arrive: Sender<Accepted>,
    mut listener_gone: oneshot::Receiver<()>,
    mut gone: oneshot::Receiver<()>,
) {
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

    let mut connections = JoinSet::new();
    let mut accepting = true;
    loop {
        tokio::select! {
            incoming = endpoint.accept(), if accepting => match incoming {
                Some(incoming) => {
                    connections.spawn(handshake(incoming, arrive.clone(), config));
                }
                None => accepting = false,
            },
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

/// Completes one incoming connection, waits for its stream, hands it to the listener
/// and runs it.
async fn handshake(incoming: quinn::Incoming, arrive: Sender<Accepted>, config: QuicConfig) {
    let Ok(Ok(connection)) = tokio::time::timeout(config.connect_timeout, incoming).await else {
        return;
    };
    let protocol = connection
        .handshake_data()
        .and_then(|data| data.downcast::<quinn::crypto::rustls::HandshakeData>().ok())
        .and_then(|data| data.protocol);
    if protocol.as_deref() != Some(ALPN) {
        let why = b"this server speaks another protocol";
        return connection.close(VarInt::from_u32(HANDSHAKE_FAILED), why);
    }

    let stream = async {
        let (send, mut recv) = connection.accept_bi().await.ok()?;
        let mut preamble = [0; PREAMBLE.len()];
        recv.read_exact(&mut preamble).await.ok()?;
        (preamble == PREAMBLE).then_some((send, recv))
    };
    let Ok(Some((send, recv))) = tokio::time::timeout(config.connect_timeout, stream).await else {
        let why = b"the reliable stream did not open";
        return connection.close(VarInt::from_u32(PROTOCOL), why);
    };

    let shared = Shared::new(ConnectionState::Open);
    let (commands, to_run) = async_mpsc::unbounded_channel();
    let accepted = Accepted {
        shared: shared.clone(),
        commands,
        remote: connection.remote_address().to_string(),
    };
    // If the listener is gone, the handle goes with the message and the connection
    // closes as a dropped one does.
    let _ = arrive.send(accepted);
    run(connection, send, recv, shared, to_run, config.close_linger).await;
}
