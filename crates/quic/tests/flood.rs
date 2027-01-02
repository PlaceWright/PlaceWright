//! An end that sends faster than the other reads: what waits is bounded, the rest of the
//! connection and the others on the server carry on, and nothing reliable is lost. Over
//! native QUIC and over WebTransport.

use std::time::{Duration, Instant};

use placewright_quic::{
    QuicConfig, QuicConnection, QuicConnector, QuicListener, ServerIdentity, WebTransportClient,
};
use placewright_transport::close::{PROTOCOL, TIMED_OUT, UNREACHABLE};
use placewright_transport::conformance::{closed_wait, recv_wait, wait_until};
use placewright_transport::{Channel, CloseInfo, Connection, ConnectionState, Room, Side};

/// What one read of the stream may bring past the limit: 64 KiB, all of it empty messages.
const ONE_READ: usize = 64 * 1024 / 4 * 68;

fn listen(config: QuicConfig) -> QuicListener {
    let identity = ServerIdentity::generate().unwrap();
    QuicListener::bind("127.0.0.1:0", &identity, config).unwrap()
}

/// A client, native or as a browser is, and the server's end of it.
fn join(listener: &mut QuicListener, browser: bool) -> (QuicConnection, QuicConnection) {
    let address = placewright_transport::Listener::address(listener).to_owned();
    let client = match browser {
        false => QuicConnector::new().connect_quic(&address).unwrap(),
        true => WebTransportClient::new().connect_web(&address).unwrap(),
    };
    let mut server = None;
    wait_until("the server to accept", || {
        server = listener.accept_quic();
        server.is_some()
    });
    wait_until("the client to open", || {
        client.state() == ConnectionState::Open
    });
    (client, server.unwrap())
}

/// A message of its own, of some length from nothing to 4,000 bytes.
fn message(number: u32) -> Vec<u8> {
    number.to_le_bytes().repeat((number as usize * 7919) % 1001)
}

/// Looks for a while, and gives the most that ever waited.
fn most_waiting(server: &QuicConnection, channel: Channel, time: Duration) -> usize {
    let until = Instant::now() + time;
    let mut most = 0;
    while Instant::now() < until {
        most = most.max(server.waiting(channel));
        std::thread::sleep(Duration::from_millis(1));
    }
    most
}

#[test]
fn a_reliable_flood_waits_with_its_sender_and_arrives_whole() {
    for browser in [false, true] {
        let mut listener = listen(QuicConfig::for_players(Some(10)));
        let (mut flooding, mut server) = join(&mut listener, browser);
        let (mut other, mut other_server) = join(&mut listener, browser);

        // 20 MB, and the server takes none of it.
        for number in 0..10_000 {
            let message = message(number);
            flooding.send(Channel::Reliable, &message).unwrap();
        }
        let time = Duration::from_millis(1500);
        let most = most_waiting(&server, Channel::Reliable, time);
        let limit = Room::AT_SERVER.reliable;
        assert!((limit..limit + ONE_READ).contains(&most), "{most} waited");

        // Its datagrams still pass, both ways, and its round trip is still known.
        flooding.send(Channel::Unreliable, b"moved").unwrap();
        assert_eq!(recv_wait(&mut server, Channel::Unreliable), b"moved");
        server.send(Channel::Unreliable, b"seen").unwrap();
        assert_eq!(recv_wait(&mut flooding, Channel::Unreliable), b"seen");
        server.send(Channel::Reliable, b"and this").unwrap();
        assert_eq!(recv_wait(&mut flooding, Channel::Reliable), b"and this");
        assert!(server.round_trip().is_some());

        // The other client is served as ever.
        other.send(Channel::Reliable, b"hello").unwrap();
        assert_eq!(recv_wait(&mut other_server, Channel::Reliable), b"hello");
        other_server.send(Channel::Reliable, b"welcome").unwrap();
        assert_eq!(recv_wait(&mut other, Channel::Reliable), b"welcome");

        for number in 0..10_000 {
            let came = recv_wait(&mut server, Channel::Reliable);
            assert!(came == message(number), "message {number}");
        }
        assert_eq!(server.waiting(Channel::Reliable), 0);
    }
}

#[test]
fn a_datagram_flood_leaves_the_newest_and_the_reliable_channel_free() {
    for browser in [false, true] {
        let mut listener = listen(QuicConfig::for_players(Some(10)));
        let (mut client, mut server) = join(&mut listener, browser);
        for number in 0..20_000u32 {
            let bytes = number.to_le_bytes().repeat(250);
            client.send(Channel::Unreliable, &bytes).unwrap();
            // The sender's own buffer drops what goes faster than the network.
            if number.is_multiple_of(200) {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let time = Duration::from_millis(300);
        let most = most_waiting(&server, Channel::Unreliable, time);
        assert!(most <= Room::AT_SERVER.unreliable, "{most} waited");

        client.send(Channel::Reliable, b"still heard").unwrap();
        assert_eq!(recv_wait(&mut server, Channel::Reliable), b"still heard");
        let mut last = None;
        while let Some(bytes) = server.recv(Channel::Unreliable) {
            last = Some(u32::from_le_bytes(bytes[..4].try_into().unwrap()));
        }
        assert!(last.is_some_and(|last| last > 19_000), "{last:?}");
    }
}

#[test]
fn either_end_closes_cleanly_while_the_client_is_held_back() {
    for browser in [false, true] {
        for by_server in [true, false] {
            let mut listener = listen(QuicConfig::for_players(Some(10)));
            let (mut client, mut server) = join(&mut listener, browser);
            for number in 0..10_000 {
                let message = message(number);
                client.send(Channel::Reliable, &message).unwrap();
            }
            wait_until("the client to be held back", || {
                server.waiting(Channel::Reliable) >= Room::AT_SERVER.reliable
            });
            let (closing, other) = match by_server {
                true => (&mut server, &mut client),
                false => (&mut client, &mut server),
            };
            closing.close(7, "enough");
            let why = CloseInfo {
                by: Side::Remote,
                code: 7,
                reason: "enough".to_owned(),
            };
            if by_server {
                assert_eq!(closed_wait(other), why, "browser: {browser}");
                continue;
            }
            // The server hears of it once it has taken what came before, in order. What
            // had not come when the client gave up waiting is lost, as it says.
            let mut came = 0;
            wait_until("the server to hear of the close", || {
                while let Some(bytes) = other.recv(Channel::Reliable) {
                    assert!(bytes == message(came), "message {came}");
                    came += 1;
                }
                other.is_closed()
            });
            assert!(came > 500, "{came} came");
            assert_eq!(other.state(), ConnectionState::Closed(why), "{browser}");
        }
    }
}

#[test]
fn a_server_that_lets_go_of_a_flooding_client_is_not_held_up() {
    let mut listener = listen(QuicConfig::for_players(Some(10)));
    let (mut client, server) = join(&mut listener, false);
    for _ in 0..20 {
        client.send(Channel::Reliable, &vec![1; 1_000_000]).unwrap();
    }
    wait_until("the client to be held back", || {
        server.waiting(Channel::Reliable) >= Room::AT_SERVER.reliable
    });
    let began = Instant::now();
    drop(server);
    drop(listener);
    assert!(began.elapsed() < Duration::from_secs(5));
    assert!(client.is_closed() || closed_wait(&client).by == Side::Remote);
}

#[test]
fn a_message_larger_than_a_client_sends_closes_the_connection_by_its_length() {
    for browser in [false, true] {
        let mut listener = listen(QuicConfig::for_players(Some(10)));
        let (mut client, server) = join(&mut listener, browser);
        client.send(Channel::Reliable, &vec![1; 3_000_000]).unwrap();
        let why = closed_wait(&server);
        assert_eq!((why.by, why.code), (Side::Local, PROTOCOL));
        assert!(why.reason.contains("size limit"), "{}", why.reason);
        assert_eq!(server.waiting(Channel::Reliable), 0);
        assert_eq!(closed_wait(&client).code, PROTOCOL);
    }
}

#[test]
fn a_client_that_reads_nothing_is_let_go_once_it_is_far_behind() {
    let mut listener = listen(QuicConfig {
        most_unsent: 1_000_000,
        too_far_behind: Duration::from_millis(500),
        ..QuicConfig::for_players(Some(10))
    });
    let (mut client, mut server) = join(&mut listener, false);

    // Much at once to one that reads is neither: a large place.
    let place = vec![3; 10_000_000];
    for _ in 0..3 {
        server.send(Channel::Reliable, &place).unwrap();
    }
    for _ in 0..3 {
        assert!(recv_wait(&mut client, Channel::Reliable) == place);
    }

    let mut sent = 0;
    wait_until("the server to give up", || {
        if sent < 30 {
            sent += 1;
            return server.send(Channel::Reliable, &place).is_err();
        }
        // As a game does, turn after turn.
        server.send(Channel::Reliable, b"news").is_err()
    });
    let why = closed_wait(&server);
    assert_eq!((why.by, why.code), (Side::Local, TIMED_OUT));
    assert!(why.reason.contains("too slow"), "{}", why.reason);
    assert!(client.waiting(Channel::Reliable) < Room::AT_CLIENT.reliable + 2 * place.len());
    while client.recv(Channel::Reliable).is_some() || !client.is_closed() {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(closed_wait(&client).code, TIMED_OUT);
}

#[test]
fn a_listener_takes_so_many_connections_and_refuses_more() {
    let mut listener = listen(QuicConfig {
        most_connections: 3,
        ..QuicConfig::for_players(Some(10))
    });
    let mut here: Vec<_> = (0..3).map(|n| join(&mut listener, n == 1)).collect();
    for (_, server) in &mut here {
        server.settle();
    }
    let address = placewright_transport::Listener::address(&listener).to_owned();
    let refused = QuicConnector::new().connect_quic(&address).unwrap();
    let why = closed_wait(&refused);
    assert_eq!((why.by, why.code), (Side::Remote, UNREACHABLE));
    for (client, server) in &mut here {
        client.send(Channel::Reliable, b"here").unwrap();
        assert_eq!(recv_wait(server, Channel::Reliable), b"here");
    }
    // A place that is given up is there for the next.
    drop(here.pop());
    std::thread::sleep(Duration::from_millis(300));
    join(&mut listener, false);
}

#[test]
fn many_who_join_at_once_all_get_in() {
    let mut listener = listen(QuicConfig::for_players(Some(100)));
    let address = placewright_transport::Listener::address(&listener).to_owned();
    // More than may shake hands at once without showing that their address is theirs.
    let clients: Vec<_> = (0..80)
        .map(|_| QuicConnector::new().connect_quic(&address).unwrap())
        .collect();
    let mut servers = Vec::new();
    wait_until("all of them", || {
        servers.extend(listener.accept_quic());
        assert!(clients.iter().all(|client| !client.is_closed()));
        servers.len() == clients.len()
    });
}
