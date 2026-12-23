//! The loopback through the transport interface: the checks every transport passes,
//! and what is the loopback's own: names for addresses, and threads.

use placewright_transport::{
    Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, Control, ListenError,
    Listener, LoopbackConnection, LoopbackNetwork, MessageConnection, Side, LOOPBACK_MAX_DATAGRAM,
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

placewright_transport::transport_conformance!({
    let (listener, server, client) = connected();
    placewright_transport::conformance::Pair {
        listener: Box::new(listener),
        server,
        client,
    }
});

#[test]
fn a_message_too_large_for_a_datagram_goes_reliably() {
    let (_listener, mut server, mut client) = connected();
    for (length, expected) in [
        (8, Channel::Unreliable),
        (LOOPBACK_MAX_DATAGRAM, Channel::Reliable),
    ] {
        let message = Control::Hello {
            build_id: "b".repeat(length),
        };
        assert_eq!(client.send_datagram_message(&message), Ok(expected));
        assert_eq!(server.recv_message(expected), Some(Ok(message)));
    }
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
