//! The loopback through the transport interface: messages cross as bytes, damaged
//! frames are rejected, order holds, and a close is seen at the other end.

use placewright_transport::{
    encode, Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, Control,
    FrameError, ListenError, Listener, LoopbackConnection, LoopbackNetwork, MessageConnection,
    SendError, Side, LOOPBACK_MAX_DATAGRAM,
};

/// A listener at "server", one client connected through the trait objects, and the
/// server's end accepted.
fn connected() -> (
    placewright_transport::LoopbackListener,
    Box<dyn Connection>,
    Box<dyn Connection>,
) {
    let network = LoopbackNetwork::new();
    let mut listener = network.listen("server").unwrap();
    let client = network.connector().connect("server").unwrap();
    let server = listener.accept().expect("the connection is waiting");
    (listener, server, client)
}

fn hello() -> Control {
    Control::Hello {
        build_id: "build-7".into(),
    }
}

#[test]
fn messages_round_trip_on_both_channels_and_both_directions() {
    let (_listener, mut server, mut client) = connected();
    assert_eq!(client.state(), ConnectionState::Open);
    assert_eq!(client.remote_address(), "server");

    for channel in [Channel::Reliable, Channel::Unreliable] {
        client.send_message(channel, &hello()).unwrap();
        server
            .send_message(channel, &Control::Pong { sequence: 9 })
            .unwrap();

        assert_eq!(server.recv_message::<Control>(channel), Some(Ok(hello())));
        assert_eq!(
            client.recv_message::<Control>(channel),
            Some(Ok(Control::Pong { sequence: 9 }))
        );
        assert_eq!(server.recv_message::<Control>(channel), None);
        assert_eq!(client.recv_message::<Control>(channel), None);
    }
}

#[test]
fn what_arrives_is_the_encoded_bytes() {
    let (_listener, mut server, mut client) = connected();
    let message = Control::Ping {
        sequence: 0x0102_0304,
    };
    client.send_message(Channel::Reliable, &message).unwrap();
    let bytes = server.recv(Channel::Reliable).unwrap();
    assert_eq!(bytes, encode(&message).unwrap());
    // Version, kind, payload length 4, the sequence, then a 4-byte checksum.
    assert_eq!(&bytes[..10], &[1, 2, 4, 0, 0, 0, 4, 3, 2, 1]);
    assert_eq!(bytes.len(), 14);
}

#[test]
fn channels_are_separate() {
    let (_listener, mut server, mut client) = connected();
    client
        .send_message(Channel::Unreliable, &Control::Ping { sequence: 1 })
        .unwrap();
    assert_eq!(server.recv(Channel::Reliable), None);
    assert!(server.recv(Channel::Unreliable).is_some());
}

#[test]
fn a_flipped_bit_is_rejected_and_the_connection_carries_on() {
    let (_listener, mut server, mut client) = connected();
    let good = encode(&hello()).unwrap();
    // Every bit of the frame, in turn: none may get through.
    for bit in 0..good.len() * 8 {
        let mut bad = good.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        client.send(Channel::Reliable, &bad).unwrap();
        let result = server.recv_message::<Control>(Channel::Reliable).unwrap();
        assert!(result.is_err(), "bit {bit} got through as {result:?}");
    }

    let mut bad = good.clone();
    bad[8] ^= 0x10; // inside the payload
    client.send(Channel::Unreliable, &bad).unwrap();
    assert!(matches!(
        server.recv_message::<Control>(Channel::Unreliable),
        Some(Err(FrameError::Checksum { .. }))
    ));

    client.send_message(Channel::Reliable, &hello()).unwrap();
    assert_eq!(
        server.recv_message::<Control>(Channel::Reliable),
        Some(Ok(hello()))
    );
}

#[test]
fn a_truncated_frame_is_rejected_and_the_connection_carries_on() {
    let (_listener, mut server, mut client) = connected();
    let good = encode(&hello()).unwrap();
    for len in 0..good.len() {
        client.send(Channel::Reliable, &good[..len]).unwrap();
        assert_eq!(
            server.recv_message::<Control>(Channel::Reliable),
            Some(Err(FrameError::Truncated {
                expected: if len < 6 { 10 } else { good.len() },
                actual: len,
            }))
        );
    }

    let mut long = good.clone();
    long.push(0);
    client.send(Channel::Reliable, &long).unwrap();
    assert!(matches!(
        server.recv_message::<Control>(Channel::Reliable),
        Some(Err(FrameError::TrailingBytes { .. }))
    ));

    client.send_message(Channel::Reliable, &hello()).unwrap();
    assert_eq!(
        server.recv_message::<Control>(Channel::Reliable),
        Some(Ok(hello()))
    );
}

#[test]
fn order_holds_on_the_reliable_channel() {
    let (_listener, mut server, mut client) = connected();
    for sequence in 0..1000 {
        client
            .send_message(Channel::Reliable, &Control::Ping { sequence })
            .unwrap();
    }
    for sequence in 0..1000 {
        assert_eq!(
            server.recv_message::<Control>(Channel::Reliable),
            Some(Ok(Control::Ping { sequence }))
        );
    }
    assert_eq!(server.recv(Channel::Reliable), None);
}

#[test]
fn closing_one_end_is_seen_at_the_other() {
    let (_listener, mut server, mut client) = connected();
    client.send_message(Channel::Reliable, &hello()).unwrap();
    client.close(4, "Build mismatch");

    let seen = CloseInfo {
        by: Side::Remote,
        code: 4,
        reason: "Build mismatch".into(),
    };
    assert_eq!(server.state(), ConnectionState::Closed(seen));
    assert!(server.is_closed());
    assert!(matches!(
        client.state(),
        ConnectionState::Closed(CloseInfo {
            by: Side::Local,
            code: 4,
            ..
        })
    ));

    // What arrived before the close can still be read; nothing more can be sent.
    assert_eq!(
        server.recv_message::<Control>(Channel::Reliable),
        Some(Ok(hello()))
    );
    assert_eq!(
        server.send_message(Channel::Reliable, &hello()),
        Err(SendError::Closed)
    );
    assert_eq!(
        client.send(Channel::Unreliable, &[1]),
        Err(SendError::Closed)
    );

    // A second close changes nothing.
    server.close(9, "later");
    assert!(matches!(
        server.state(),
        ConnectionState::Closed(CloseInfo {
            by: Side::Remote,
            code: 4,
            ..
        })
    ));
}

#[test]
fn dropping_one_end_closes_it() {
    let (_listener, server, client) = connected();
    drop(client);
    assert_eq!(
        server.state(),
        ConnectionState::Closed(CloseInfo {
            by: Side::Remote,
            code: 0,
            reason: String::new(),
        })
    );
}

#[test]
fn a_datagram_larger_than_the_limit_is_refused() {
    let (_listener, mut server, mut client) = connected();
    assert_eq!(client.max_datagram_size(), LOOPBACK_MAX_DATAGRAM);
    let big = vec![0; LOOPBACK_MAX_DATAGRAM + 1];
    assert_eq!(
        client.send(Channel::Unreliable, &big),
        Err(SendError::TooLarge {
            size: LOOPBACK_MAX_DATAGRAM + 1,
            max: LOOPBACK_MAX_DATAGRAM,
        })
    );
    client.send(Channel::Reliable, &big).unwrap();
    assert_eq!(
        server.recv(Channel::Reliable).map(|b| b.len()),
        Some(big.len())
    );
}

#[test]
fn addresses_are_names_on_one_network() {
    let network = LoopbackNetwork::new();
    let mut connector = network.connector();
    assert_eq!(
        connector.connect("nobody").err(),
        Some(ConnectError::Refused("nobody".into()))
    );
    assert_eq!(
        network.listen("").err(),
        Some(ListenError::InvalidAddress(String::new()))
    );

    let first = network.listen("place-1").unwrap();
    assert_eq!(Listener::address(&first), "place-1");
    assert_eq!(
        network.listen("place-1").err(),
        Some(ListenError::AddressInUse("place-1".into()))
    );
    let mut second = network.listen("place-2").unwrap();

    let to_first = connector.connect("place-1").unwrap();
    let to_second = connector.connect("place-2").unwrap();
    let accepted = second.accept().expect("the connection is waiting");
    assert_eq!(accepted.remote_address(), "client-2");
    assert!(second.accept().is_none());

    // A listener that goes frees its name and closes what it never accepted.
    drop(first);
    assert!(to_first.is_closed());
    assert!(network.listen("place-1").is_ok());
    assert!(!to_second.is_closed());

    // Another network does not see these names.
    assert!(LoopbackNetwork::new().connect("place-2").is_err());
}

#[test]
fn a_listener_dropped_before_accepting_closes_the_waiting_client() {
    let network = LoopbackNetwork::new();
    let listener = network.listen("server").unwrap();
    let client = network.connect("server").unwrap();
    drop(listener);
    assert!(matches!(
        client.state(),
        ConnectionState::Closed(CloseInfo {
            by: Side::Remote,
            ..
        })
    ));
}

#[test]
fn a_loopback_connection_can_move_to_another_thread() {
    fn is_send<T: Send>() {}
    is_send::<LoopbackConnection>();
    is_send::<placewright_transport::LoopbackListener>();
    is_send::<LoopbackNetwork>();
}
