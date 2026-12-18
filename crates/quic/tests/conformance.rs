//! QUIC passes the checks every transport passes, over UDP on 127.0.0.1.

use placewright_quic::{QuicConfig, QuicConnector, QuicListener, ServerIdentity};
use placewright_transport::conformance::{wait_until, Pair};
use placewright_transport::{ConnectionState, Connector, Listener};

fn pair() -> Pair {
    let identity = ServerIdentity::generate().unwrap();
    let mut listener = QuicListener::bind("127.0.0.1:0", &identity, QuicConfig::default()).unwrap();
    let client = QuicConnector::new().connect(listener.address()).unwrap();
    let mut server = None;
    wait_until("the server to accept", || {
        server = listener.accept();
        server.is_some()
    });
    wait_until("the client to open", || {
        client.state() == ConnectionState::Open
    });
    Pair {
        listener: Box::new(listener),
        server: server.unwrap(),
        client,
    }
}

placewright_transport::transport_conformance!(pair());
