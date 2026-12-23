//! What is QUIC's own: addresses, certificates, the datagram limit, timeouts and
//! connecting to nothing.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use placewright_quic::{
    CertificateHash, QuicAddress, QuicConfig, QuicConnection, QuicConnector, QuicListener,
    ServerIdentity, QUIC_MAX_DATAGRAM,
};
use placewright_transport::close::{HANDSHAKE_FAILED, UNREACHABLE};
use placewright_transport::conformance::{closed_wait, recv_wait, wait_until};
use placewright_transport::{
    Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, ListenError,
    Listener, Side,
};

/// Timings short enough for a test to see them run out.
fn quick() -> QuicConfig {
    QuicConfig {
        idle_timeout: Duration::from_millis(600),
        keep_alive_interval: Duration::from_millis(150),
        connect_timeout: Duration::from_millis(800),
        close_linger: Duration::from_millis(300),
        ..QuicConfig::default()
    }
}

fn listen() -> QuicListener {
    let identity = ServerIdentity::generate().unwrap();
    QuicListener::bind("127.0.0.1:0", &identity, QuicConfig::default()).unwrap()
}

fn accept(listener: &mut QuicListener) -> QuicConnection {
    let mut server = None;
    wait_until("the server to accept", || {
        server = listener.accept_quic();
        server.is_some()
    });
    server.unwrap()
}

#[test]
fn an_address_names_the_host_the_port_and_the_certificate() {
    let listener = listen();
    let address = listener.address();
    let parsed = QuicAddress::parse(address).unwrap();
    assert_eq!(parsed.host, "127.0.0.1");
    assert_eq!(parsed.port, listener.local_addr().port());
    assert_eq!(parsed.certificate, listener.certificate_hash());
    assert_eq!(parsed.to_string(), address);
    assert!(address.starts_with("quic://127.0.0.1:"));

    let elsewhere = listener.address_for("game.example.com");
    assert_eq!(
        QuicAddress::parse(&elsewhere).unwrap().host,
        "game.example.com"
    );

    let hash = "ab".repeat(32);
    let v6 = QuicAddress::parse(&format!("quic://[::1]:4433/sha256:{hash}")).unwrap();
    assert_eq!(v6.host, "::1");
    assert_eq!(v6.to_string(), format!("quic://[::1]:4433/sha256:{hash}"));
    assert_eq!(
        QuicAddress::parse(&format!(
            "quic://localhost:1/sha256:{}",
            hash.to_uppercase()
        ))
        .unwrap()
        .certificate,
        CertificateHash([0xab; 32])
    );
}

#[test]
fn a_malformed_address_is_refused_at_once() {
    let hash = "00".repeat(32);
    let bad = [
        String::new(),
        "127.0.0.1:4433".to_owned(),
        "quic://127.0.0.1:4433".to_owned(),
        format!("quic://127.0.0.1/sha256:{hash}"),
        format!("quic://127.0.0.1:0/sha256:{hash}"),
        format!("quic://127.0.0.1:70000/sha256:{hash}"),
        format!("quic://:4433/sha256:{hash}"),
        format!("quic://::1:4433/sha256:{hash}"),
        format!("quic://127.0.0.1:4433/sha1:{hash}"),
        format!("quic://127.0.0.1:4433/sha256:{}", &hash[1..]),
        "quic://127.0.0.1:4433/sha256:".to_owned() + &"zz".repeat(32),
        format!("tcp://127.0.0.1:4433/sha256:{hash}"),
    ];
    let mut connector = QuicConnector::new();
    for address in bad {
        assert_eq!(
            connector.connect(&address).err(),
            Some(ConnectError::InvalidAddress(address.clone())),
            "{address}"
        );
    }
}

#[test]
fn listening_on_a_bad_or_taken_address_fails() {
    let identity = ServerIdentity::generate().unwrap();
    let config = QuicConfig::default();
    assert_eq!(
        QuicListener::bind("nowhere", &identity, config).err(),
        Some(ListenError::InvalidAddress("nowhere".into()))
    );
    let first = QuicListener::bind("127.0.0.1:0", &identity, config).unwrap();
    let taken = first.local_addr().to_string();
    assert_eq!(
        QuicListener::bind(&taken, &identity, config).err(),
        Some(ListenError::AddressInUse(taken))
    );
}

#[test]
fn connecting_to_nothing_closes_with_a_clear_reason() {
    // A port that was free a moment ago, with nothing on it now.
    let port = UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let hash = ServerIdentity::generate().unwrap().hash();
    let address = format!("quic://127.0.0.1:{port}/sha256:{hash}");

    let started = Instant::now();
    let client = QuicConnector::with_config(quick())
        .connect(&address)
        .unwrap();
    assert_eq!(client.state(), ConnectionState::Connecting);
    let why = closed_wait(&*client);
    assert_eq!(why.by, Side::Local);
    assert_eq!(why.code, UNREACHABLE);
    assert!(why.reason.contains(&address), "{}", why.reason);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_server_that_never_answers_is_unreachable() {
    // Something is there, but it does not speak QUIC.
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let hash = ServerIdentity::generate().unwrap().hash();
    let client = QuicConnector::with_config(quick())
        .connect(&format!("quic://127.0.0.1:{port}/sha256:{hash}"))
        .unwrap();
    assert_eq!(closed_wait(&*client).code, UNREACHABLE);
}

#[test]
fn a_certificate_that_does_not_match_the_address_is_refused() {
    let mut listener = listen();
    let other = ServerIdentity::generate().unwrap().hash();
    let address = format!(
        "quic://127.0.0.1:{}/sha256:{other}",
        listener.local_addr().port()
    );
    let client = QuicConnector::with_config(quick())
        .connect(&address)
        .unwrap();
    let why = closed_wait(&*client);
    assert_eq!(
        (why.by, why.code),
        (Side::Local, HANDSHAKE_FAILED),
        "{why:?}"
    );
    assert!(why.reason.contains("certificate"), "{}", why.reason);
    assert!(listener.accept().is_none());
}

#[test]
fn sends_made_while_connecting_go_once_open() {
    let mut listener = listen();
    let mut client = QuicConnector::new().connect(listener.address()).unwrap();
    client.send(Channel::Reliable, b"early").unwrap();
    let mut server = accept(&mut listener);
    assert_eq!(recv_wait(&mut server, Channel::Reliable), b"early");
    assert_eq!(client.state(), ConnectionState::Open);
    assert_eq!(server.remote_address().split(':').next(), Some("127.0.0.1"));
}

#[test]
fn the_datagram_limit_fits_the_smallest_path() {
    let mut listener = listen();
    let client = QuicConnector::new()
        .connect_quic(listener.address())
        .unwrap();
    let server = accept(&mut listener);
    wait_until("the client to open", || {
        client.state() == ConnectionState::Open
    });
    for end in [&client, &server] {
        let path = end.path_max_datagram().expect("datagrams are on");
        assert!(path >= QUIC_MAX_DATAGRAM, "the path takes only {path}");
        assert_eq!(end.max_datagram_size(), QUIC_MAX_DATAGRAM);
    }
}

#[test]
fn a_listener_dropped_before_accepting_closes_the_waiting_client() {
    let listener = listen();
    let client = QuicConnector::new().connect(listener.address()).unwrap();
    wait_until("the client to open", || {
        client.state() == ConnectionState::Open
    });
    // Give the server's side time to queue it for accepting.
    std::thread::sleep(Duration::from_millis(50));
    drop(listener);
    assert!(matches!(
        closed_wait(&*client),
        CloseInfo {
            by: Side::Remote,
            code: 0,
            ..
        }
    ));
}

#[test]
fn an_accepted_connection_outlives_its_listener() {
    let mut listener = listen();
    let mut client = QuicConnector::new().connect(listener.address()).unwrap();
    let mut server = accept(&mut listener);
    drop(listener);
    client.send(Channel::Reliable, b"still here").unwrap();
    assert_eq!(recv_wait(&mut server, Channel::Reliable), b"still here");
    server.send(Channel::Unreliable, b"and here").unwrap();
    assert_eq!(recv_wait(&mut *client, Channel::Unreliable), b"and here");
}

#[test]
fn dropping_a_connection_does_not_hold_up_the_caller() {
    // A linger far longer than any pause of a busy machine, so a drop that waited
    // for it could not be taken for a slow one that did not.
    let config = QuicConfig {
        close_linger: Duration::from_secs(20),
        ..QuicConfig::default()
    };
    let identity = ServerIdentity::generate().unwrap();
    let mut listener = QuicListener::bind("127.0.0.1:0", &identity, config).unwrap();
    let client = QuicConnector::with_config(config)
        .connect(listener.address())
        .unwrap();
    let server = accept(&mut listener);
    let started = Instant::now();
    drop(client);
    // The close exchange takes a round trip or two, not the linger.
    assert!(
        started.elapsed() < config.close_linger / 2,
        "{:?}",
        started.elapsed()
    );
    assert_eq!(closed_wait(&server).code, 0);
}

#[test]
fn a_connection_moves_to_another_thread() {
    fn is_send<T: Send>() {}
    is_send::<QuicConnection>();
    is_send::<QuicListener>();
    is_send::<QuicConnector>();
}
