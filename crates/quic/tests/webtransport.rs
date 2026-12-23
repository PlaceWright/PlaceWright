//! WebTransport on a QUIC listener's port: the checks every transport passes, run with
//! a native WebTransport client in place of a browser, and what is WebTransport's own.

use std::time::Duration;

use placewright_quic::{
    QuicConfig, QuicConnection, QuicConnector, QuicListener, ServerIdentity, WebTransportClient,
    QUIC_MAX_DATAGRAM,
};
use placewright_transport::close::HANDSHAKE_FAILED;
use placewright_transport::conformance::{closed_wait, recv_wait, wait_until, Pair};
use placewright_transport::{Channel, Connection, ConnectionState, Listener, Side};

fn listen(config: QuicConfig) -> QuicListener {
    let identity = ServerIdentity::generate().unwrap();
    QuicListener::bind("127.0.0.1:0", &identity, config).unwrap()
}

fn accept(listener: &mut QuicListener) -> QuicConnection {
    let mut server = None;
    wait_until("the server to accept", || {
        server = listener.accept_quic();
        server.is_some()
    });
    server.unwrap()
}

fn open(connection: &QuicConnection) {
    wait_until("the client to open", || {
        connection.state() == ConnectionState::Open
    });
}

fn pair() -> Pair {
    let mut listener = listen(QuicConfig::default());
    let client = WebTransportClient::new()
        .connect_web(listener.address())
        .unwrap();
    let server = accept(&mut listener);
    open(&client);
    Pair {
        listener: Box::new(listener),
        server: Box::new(server),
        client: Box::new(client),
    }
}

placewright_transport::transport_conformance!(pair());

#[test]
fn a_browser_and_a_native_client_share_the_port() {
    let mut listener = listen(QuicConfig::default());
    let mut web = WebTransportClient::new()
        .connect_web(listener.address())
        .unwrap();
    let mut native = QuicConnector::new()
        .connect_quic(listener.address())
        .unwrap();
    web.send(Channel::Reliable, b"web").unwrap();
    native.send(Channel::Reliable, b"native").unwrap();
    let mut servers = [accept(&mut listener), accept(&mut listener)];
    let mut said = Vec::new();
    for server in &mut servers {
        let word = recv_wait(server, Channel::Reliable);
        server.send(Channel::Unreliable, &word).unwrap();
        said.push(word);
    }
    said.sort();
    assert_eq!(said, [b"native".to_vec(), b"web".to_vec()]);
    assert_eq!(recv_wait(&mut web, Channel::Unreliable), b"web");
    assert_eq!(recv_wait(&mut native, Channel::Unreliable), b"native");
}

#[test]
fn the_datagram_limit_fits_a_session_on_the_smallest_path() {
    let mut listener = listen(QuicConfig::default());
    let mut client = WebTransportClient::new()
        .connect_web(listener.address())
        .unwrap();
    let mut server = accept(&mut listener);
    open(&client);
    for end in [&client, &server] {
        // A session's datagram carries its id in front: one byte for the first.
        let path = end.path_max_datagram().expect("datagrams are on");
        assert!(path > QUIC_MAX_DATAGRAM, "the path takes only {path}");
    }
    let full = vec![7; QUIC_MAX_DATAGRAM];
    client.send(Channel::Unreliable, &full).unwrap();
    assert_eq!(recv_wait(&mut server, Channel::Unreliable), full);
    server.send(Channel::Unreliable, &full).unwrap();
    assert_eq!(recv_wait(&mut client, Channel::Unreliable), full);
}

#[test]
fn a_certificate_that_does_not_match_the_hash_is_refused() {
    let mut listener = listen(QuicConfig::default());
    let other = ServerIdentity::generate().unwrap().hash();
    let address = format!(
        "quic://127.0.0.1:{}/sha256:{other}",
        listener.local_addr().port()
    );
    let client = WebTransportClient::new().connect_web(&address).unwrap();
    let why = closed_wait(&client);
    assert_eq!(
        (why.by, why.code),
        (Side::Local, HANDSHAKE_FAILED),
        "{why:?}"
    );
    assert!(listener.accept().is_none());
}

#[test]
fn a_long_reason_reaches_the_other_end_cut_to_what_webtransport_carries() {
    let mut pair = pair();
    let reason = "x".repeat(2000);
    pair.server.close(9, &reason);
    let why = closed_wait(&*pair.client);
    assert_eq!((why.by, why.code), (Side::Remote, 9));
    assert_eq!(why.reason, "x".repeat(1024));
}

/// Both ends of a connection made by `connect` to the address `listener` has now, and
/// that address. A certificate renewed while the connection was being made is why it
/// may be refused, and then it is made again; one refused with no renewal is a failure.
fn connected(
    listener: &mut QuicListener,
    mut connect: impl FnMut(&str) -> QuicConnection,
) -> (QuicConnection, QuicConnection, String) {
    loop {
        let presented = listener.certificate_hash();
        let address = listener.address_for("127.0.0.1");
        let client = connect(&address);
        wait_until("the client to open or be refused", || {
            client.state() == ConnectionState::Open || client.is_closed()
        });
        if !client.is_closed() {
            return (client, accept(listener), address);
        }
        let why = closed_wait(&client);
        assert_eq!(why.code, HANDSHAKE_FAILED, "{why:?}");
        assert_ne!(listener.certificate_hash(), presented, "refused: {why:?}");
    }
}

/// A listener renews its certificate on time; connections open on the old one carry
/// on past its end, and new ones need the new hash.
#[test]
fn a_certificate_is_renewed_and_open_connections_keep_theirs() {
    let config = QuicConfig {
        certificate_lifetime: Duration::from_millis(3200),
        certificate_renewal: Duration::from_secs(3),
        ..QuicConfig::default()
    };
    let identity = ServerIdentity::generate_for(config.certificate_lifetime).unwrap();
    let mut listener = QuicListener::bind("127.0.0.1:0", &identity, config).unwrap();
    let renewals = listener.renewals();
    let native = |address: &str| QuicConnector::new().connect_quic(address).unwrap();
    let web = |address: &str| WebTransportClient::new().connect_web(address).unwrap();
    let mut first = [
        connected(&mut listener, native),
        connected(&mut listener, web),
    ];

    // The first renewal after both are open.
    while renewals.try_recv().is_ok() {}
    let before = listener.certificate_hash();
    let renewed = renewals.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_ne!(identity.hash(), renewed);
    assert_ne!(before, renewed);
    assert!(listener.accept().is_none());
    assert!(!listener.address().contains(&before.to_string()));
    // Past the old certificate's end.
    std::thread::sleep(Duration::from_millis(500));

    for (client, server, _) in &mut first {
        client.send(Channel::Reliable, b"still").unwrap();
        assert_eq!(recv_wait(server, Channel::Reliable), b"still");
        assert!(!server.is_closed());
    }

    let [(_, _, old), (_, _, old_web)] = &first;
    assert_eq!(closed_wait(&native(old)).code, HANDSHAKE_FAILED);
    assert_eq!(closed_wait(&web(old_web)).code, HANDSHAKE_FAILED);

    // Held, since an end that is dropped closes its connection.
    let _second = [
        connected(&mut listener, native),
        connected(&mut listener, web),
    ];
}
