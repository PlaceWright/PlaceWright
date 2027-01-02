//! One machine that takes every place a server has for those who are joining keeps nobody
//! else out, and those who share its address neither; and none who plays gives way.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use placewright_quic::{
    QuicAddress, QuicConfig, QuicConnection, QuicConnector, QuicListener, ServerIdentity,
    WebTransportClient, ALPN, WEBTRANSPORT_ALPN,
};
use placewright_transport::close::UNREACHABLE;
use placewright_transport::conformance::{closed_wait, recv_wait, wait_until};
use placewright_transport::stream::PREAMBLE;
use placewright_transport::{Channel, Connection, ConnectionState, Listener};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::runtime::Runtime;

/// What a server has for those who are joining, beside its players.
const SPARE: usize = 128;

fn listen(players: usize) -> QuicListener {
    let identity = ServerIdentity::generate().unwrap();
    let config = QuicConfig::for_players(Some(players));
    QuicListener::bind("127.0.0.1:0", &identity, config).unwrap()
}

/// Whoever attacks does not mind who answers.
#[derive(Debug)]
struct Anybody;

impl ServerCertVerifier for Anybody {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

/// A machine at an address of its own that connects as often as it likes and never joins.
struct Machine {
    runtime: Runtime,
    endpoint: quinn::Endpoint,
    target: SocketAddr,
    held: Vec<(quinn::Connection, Option<quinn::SendStream>)>,
}

impl Machine {
    fn new(at: &str, listener: &QuicListener, alpn: &[u8], streams: u32) -> Machine {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        // See `certificate::provider`.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Anybody))
            .with_no_client_auth();
        tls.alpn_protocols = vec![alpn.to_vec()];
        let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap();
        let mut config = quinn::ClientConfig::new(Arc::new(crypto));
        let mut transport = quinn::TransportConfig::default();
        transport.keep_alive_interval(Some(Duration::from_secs(1)));
        transport.max_concurrent_uni_streams(streams.into());
        config.transport_config(Arc::new(transport));
        let endpoint = {
            let _inside = runtime.enter();
            let mut endpoint = quinn::Endpoint::client(SocketAddr::new(at.parse().unwrap(), 0));
            endpoint.as_mut().unwrap().set_default_client_config(config);
            endpoint.unwrap()
        };
        let port = QuicAddress::parse(listener.address()).unwrap().port;
        Machine {
            runtime,
            endpoint,
            target: SocketAddr::new("127.0.0.1".parse().unwrap(), port),
            held: Vec::new(),
        }
    }

    /// Takes so many more places, with its stream opened in each if `opens`.
    fn take(&mut self, many: usize, opens: bool) {
        // No more at a moment than the system keeps packets for.
        for taken in (0..many).step_by(16) {
            self.take_some((many - taken).min(16), opens);
        }
    }

    fn take_some(&mut self, many: usize, opens: bool) {
        let (endpoint, target) = (self.endpoint.clone(), self.target);
        let taken = self.runtime.block_on(async move {
            let mut all = tokio::task::JoinSet::new();
            for _ in 0..many {
                let connecting = endpoint.connect(target, "localhost").unwrap();
                all.spawn(async move {
                    let connection = connecting.await.ok()?;
                    if !opens {
                        return Some((connection, None));
                    }
                    let (mut send, _) = connection.open_bi().await.ok()?;
                    send.write_all(&PREAMBLE).await.ok()?;
                    Some((connection, Some(send)))
                });
            }
            all.join_all().await
        });
        self.held.extend(taken.into_iter().flatten());
    }

    /// How many of its places it still has.
    fn has(&self) -> usize {
        let open = |(connection, _): &&(quinn::Connection, _)| connection.close_reason().is_none();
        self.held.iter().filter(open).count()
    }
}

/// Connects as a player does, and has the server take the join. `all` keeps what the
/// server has of others.
fn join(
    listener: &mut QuicListener,
    browser: bool,
    all: &mut Vec<QuicConnection>,
) -> (QuicConnection, QuicConnection) {
    let address = listener.address().to_owned();
    let mut client = match browser {
        false => QuicConnector::new().connect_quic(&address).unwrap(),
        true => WebTransportClient::new().connect_web(&address).unwrap(),
    };
    client.send(Channel::Reliable, b"join").unwrap();
    let mut found = None;
    wait_until("the player to be let in", || {
        assert!(!client.is_closed(), "{:?}", client.state());
        all.extend(std::iter::from_fn(|| listener.accept_quic()));
        found = (all.iter_mut()).position(|one| one.recv(Channel::Reliable).is_some());
        found.is_some()
    });
    let mut server = all.swap_remove(found.unwrap());
    server.settle();
    (client, server)
}

fn speaks(client: &mut QuicConnection, server: &mut QuicConnection) {
    client.send(Channel::Reliable, b"here").unwrap();
    assert_eq!(recv_wait(server, Channel::Reliable), b"here");
}

#[test]
fn who_takes_every_place_keeps_nobody_out() {
    for (at, opens) in [
        ("127.0.0.2", true),
        ("127.0.0.2", false),
        // And nobody who shares its address, as in a school.
        ("127.0.0.1", true),
    ] {
        let mut listener = listen(0);
        let mut all = Vec::new();
        let mut greedy = Machine::new(at, &listener, ALPN, 0);
        greedy.take(SPARE, opens);
        assert_eq!(greedy.has(), SPARE);
        let began = Instant::now();
        let mut players: Vec<_> = (0..4)
            .map(|n| join(&mut listener, n % 2 == 1, &mut all))
            .collect();
        assert!(began.elapsed() < Duration::from_secs(3), "{at}");
        // It comes again and again, and those who play stay.
        for _ in 0..3 {
            greedy.take(SPARE, opens);
        }
        players.push(join(&mut listener, false, &mut all));
        wait_until("the places to be given up", || {
            greedy.has() <= SPARE - players.len()
        });
        for (client, server) in &mut players {
            speaks(client, server);
        }
    }
}

#[test]
fn a_full_server_behind_one_address_plays_on_and_one_more_is_refused() {
    let identity = ServerIdentity::generate().unwrap();
    let config = QuicConfig {
        most_connections: 12,
        ..QuicConfig::for_players(Some(12))
    };
    let mut listener = QuicListener::bind("127.0.0.1:0", &identity, config).unwrap();
    let mut all = Vec::new();
    let players: Vec<_> = (0..12)
        .map(|_| join(&mut listener, false, &mut all))
        .collect();
    let address = listener.address().to_owned();
    let refused = QuicConnector::new().connect_quic(&address).unwrap();
    assert_eq!(closed_wait(&refused).code, UNREACHABLE);
    assert!(players.iter().all(|(client, _)| !client.is_closed()));
}

#[test]
fn a_class_that_joins_at_one_moment_gets_in_past_who_holds_every_place() {
    let mut listener = listen(40);
    let mut greedy = Machine::new("127.0.0.1", &listener, ALPN, 0);
    greedy.take(SPARE + 40, true);
    let address = listener.address().to_owned();
    let mut clients: Vec<_> = (0..40)
        .map(|_| {
            let mut client = QuicConnector::new().connect_quic(&address).unwrap();
            client.send(Channel::Reliable, b"join").unwrap();
            client
        })
        .collect();
    let (mut waiting, mut joined) = (Vec::new(), Vec::new());
    wait_until("all of them", || {
        waiting.extend(std::iter::from_fn(|| listener.accept_quic()));
        let came = |one: &mut QuicConnection| one.recv(Channel::Reliable).is_some();
        for mut server in waiting.extract_if(.., came) {
            server.settle();
            joined.push(server);
        }
        joined.len() == clients.len()
    });
    assert!(clients.iter().all(|c| c.state() == ConnectionState::Open));
    for client in &mut clients {
        client.send(Channel::Reliable, b"here").unwrap();
    }
    for server in &mut joined {
        assert_eq!(recv_wait(server, Channel::Reliable), b"here");
    }
}

#[test]
fn a_browser_that_says_nothing_is_let_go() {
    let listener = listen(0);
    let mut silent = Machine::new("127.0.0.2", &listener, WEBTRANSPORT_ALPN, 3);
    silent.take(20, false);
    assert_eq!(silent.has(), 20);
    wait_until("the server to let go", || silent.has() == 0);
}

/// One that says it is a browser and grants the server no stream holds its connection open
/// for as long as it likes, so there are only so many of those.
#[test]
fn a_browser_that_grants_no_stream_keeps_out_browsers_alone_and_no_longer_than_it_stays() {
    let mut listener = listen(0);
    let mut stuck = Machine::new("127.0.0.2", &listener, WEBTRANSPORT_ALPN, 0);
    stuck.take(64, false);
    // Each gives up its place by then.
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(stuck.has(), 64);
    stuck.take(64, false);
    wait_until("the rest to be let go", || stuck.has() == 64);
    let mut all = Vec::new();
    let (mut client, mut server) = join(&mut listener, false, &mut all);
    speaks(&mut client, &mut server);
    let address = listener.address().to_owned();
    let browser = WebTransportClient::new().connect_web(&address).unwrap();
    closed_wait(&browser);

    stuck.endpoint.close(0u32.into(), b"");
    stuck.runtime.block_on(stuck.endpoint.wait_idle());
    std::thread::sleep(Duration::from_secs(4));
    let (mut client, mut server) = join(&mut listener, true, &mut all);
    speaks(&mut client, &mut server);
}
