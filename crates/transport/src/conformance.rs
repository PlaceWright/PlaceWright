//! The checks every transport must pass, shared by each implementation's tests.
//!
//! Each check takes a fresh [`Pair`]: a listener and both ends of one open connection.
//! [`transport_conformance!`](crate::transport_conformance) makes one test of each.
//! Built for this crate's tests and, with the `conformance` feature, for the tests of a
//! crate that implements a transport.
//!
//! A message over a network takes time to arrive, so the checks wait for it by polling
//! with a short sleep, which only a test may do: a game polls once a frame.

use std::time::Duration;

use crate::{
    encode, Channel, CloseInfo, Connection, ConnectionState, Control, FrameError, Listener,
    MessageConnection, SendError, Side, FRAME_OVERHEAD, LOOPBACK_MAX_DATAGRAM, MAX_PAYLOAD,
};

/// A listener and both ends of one connection it accepted, open.
pub struct Pair {
    pub listener: Box<dyn Listener>,
    pub server: Box<dyn Connection>,
    pub client: Box<dyn Connection>,
}

/// How long [`wait_until`] sleeps between two looks.
const NAP: Duration = Duration::from_millis(1);

/// How many looks [`wait_until`] takes before it gives up: about 20 seconds.
const PATIENCE: u32 = 20_000;

/// Polls until `done` holds. Panics, naming `what`, if it does not.
#[expect(
    clippy::disallowed_methods,
    reason = "only a test waits for a connection; the game polls it each frame"
)]
pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..PATIENCE {
        if done() {
            return;
        }
        std::thread::sleep(NAP);
    }
    panic!("gave up waiting for {what}");
}

/// Waits for the next message on a channel.
pub fn recv_wait(connection: &mut dyn Connection, channel: Channel) -> Vec<u8> {
    let mut arrived = None;
    wait_until(&format!("a message on {channel:?}"), || {
        arrived = connection.recv(channel);
        arrived.is_some()
    });
    arrived.expect("the wait ended with a message")
}

/// Waits for the next frame on a channel and decodes it.
pub fn recv_message_wait(
    connection: &mut dyn Connection,
    channel: Channel,
) -> Result<Control, FrameError> {
    crate::decode(&recv_wait(connection, channel))
}

/// Waits for a connection to close and returns why.
pub fn closed_wait(connection: &dyn Connection) -> CloseInfo {
    wait_until("the connection to close", || connection.is_closed());
    match connection.state() {
        ConnectionState::Closed(info) => info,
        other => unreachable!("closed, yet {other:?}"),
    }
}

fn hello() -> Control {
    Control::Hello {
        build_id: "build-7".into(),
    }
}

pub fn messages_round_trip_on_both_channels_and_both_directions(mut pair: Pair) {
    assert_eq!(pair.client.state(), ConnectionState::Open);
    assert_eq!(pair.server.state(), ConnectionState::Open);
    for channel in [Channel::Reliable, Channel::Unreliable] {
        pair.client.send_message(channel, &hello()).unwrap();
        pair.server
            .send_message(channel, &Control::Pong { sequence: 9 })
            .unwrap();
        assert_eq!(recv_message_wait(&mut *pair.server, channel), Ok(hello()));
        assert_eq!(
            recv_message_wait(&mut *pair.client, channel),
            Ok(Control::Pong { sequence: 9 })
        );
        assert_eq!(pair.server.recv(channel), None);
        assert_eq!(pair.client.recv(channel), None);
    }
}

pub fn what_arrives_is_the_encoded_bytes(mut pair: Pair) {
    let message = Control::Ping {
        sequence: 0x0102_0304,
    };
    for channel in [Channel::Reliable, Channel::Unreliable] {
        pair.client.send_message(channel, &message).unwrap();
        let bytes = recv_wait(&mut *pair.server, channel);
        assert_eq!(bytes, encode(&message).unwrap());
        // Version, kind, payload length 4, the sequence, then a 4-byte checksum.
        assert_eq!(&bytes[..10], &[1, 2, 4, 0, 0, 0, 4, 3, 2, 1]);
        assert_eq!(bytes.len(), 14);
    }
}

pub fn channels_are_separate(mut pair: Pair) {
    pair.client
        .send_message(Channel::Unreliable, &Control::Ping { sequence: 1 })
        .unwrap();
    recv_wait(&mut *pair.server, Channel::Unreliable);
    assert_eq!(pair.server.recv(Channel::Reliable), None);

    pair.client
        .send_message(Channel::Reliable, &Control::Ping { sequence: 2 })
        .unwrap();
    recv_wait(&mut *pair.server, Channel::Reliable);
    assert_eq!(pair.server.recv(Channel::Unreliable), None);
}

pub fn a_flipped_bit_is_rejected_and_the_connection_carries_on(mut pair: Pair) {
    let good = encode(&hello()).unwrap();
    // Every bit of the frame, in turn: none may get through.
    for bit in 0..good.len() * 8 {
        let mut bad = good.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        pair.client.send(Channel::Reliable, &bad).unwrap();
        let result = recv_message_wait(&mut *pair.server, Channel::Reliable);
        assert!(result.is_err(), "bit {bit} got through as {result:?}");
    }

    let mut bad = good.clone();
    bad[8] ^= 0x10; // inside the payload
    pair.client.send(Channel::Unreliable, &bad).unwrap();
    assert!(matches!(
        recv_message_wait(&mut *pair.server, Channel::Unreliable),
        Err(FrameError::Checksum { .. })
    ));

    pair.client
        .send_message(Channel::Reliable, &hello())
        .unwrap();
    assert_eq!(
        recv_message_wait(&mut *pair.server, Channel::Reliable),
        Ok(hello())
    );
}

pub fn a_truncated_frame_is_rejected_and_the_connection_carries_on(mut pair: Pair) {
    let good = encode(&hello()).unwrap();
    for len in 0..good.len() {
        pair.client.send(Channel::Reliable, &good[..len]).unwrap();
        assert_eq!(
            recv_message_wait(&mut *pair.server, Channel::Reliable),
            Err(FrameError::Truncated {
                expected: if len < 6 { 10 } else { good.len() },
                actual: len,
            })
        );
    }

    let mut long = good.clone();
    long.push(0);
    pair.client.send(Channel::Reliable, &long).unwrap();
    assert!(matches!(
        recv_message_wait(&mut *pair.server, Channel::Reliable),
        Err(FrameError::TrailingBytes { .. })
    ));

    pair.client
        .send_message(Channel::Reliable, &hello())
        .unwrap();
    assert_eq!(
        recv_message_wait(&mut *pair.server, Channel::Reliable),
        Ok(hello())
    );
}

pub fn order_holds_on_the_reliable_channel(mut pair: Pair) {
    for sequence in 0..1000 {
        pair.client
            .send_message(Channel::Reliable, &Control::Ping { sequence })
            .unwrap();
    }
    for sequence in 0..1000 {
        assert_eq!(
            recv_message_wait(&mut *pair.server, Channel::Reliable),
            Ok(Control::Ping { sequence })
        );
    }
    assert_eq!(pair.server.recv(Channel::Reliable), None);
}

pub fn a_large_reliable_message_arrives_whole(mut pair: Pair) {
    let big: Vec<u8> = (0..4 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    pair.server.send(Channel::Reliable, &big).unwrap();
    pair.server.send(Channel::Reliable, &[7]).unwrap();
    assert_eq!(recv_wait(&mut *pair.client, Channel::Reliable), big);
    assert_eq!(recv_wait(&mut *pair.client, Channel::Reliable), vec![7]);

    let max = MAX_PAYLOAD + FRAME_OVERHEAD;
    assert_eq!(
        pair.client.send(Channel::Reliable, &vec![0; max + 1]),
        Err(SendError::TooLarge { size: max + 1, max })
    );
}

pub fn a_datagram_larger_than_the_limit_is_refused(mut pair: Pair) {
    let max = pair.client.max_datagram_size();
    assert_eq!(max, pair.server.max_datagram_size());
    // Code written against the loopback's limit must not meet a larger one elsewhere.
    assert!(max <= LOOPBACK_MAX_DATAGRAM, "{max} is over the loopback's");
    assert!(max >= 1000, "{max} is too small for a movement");

    let full = vec![3; max];
    pair.client.send(Channel::Unreliable, &full).unwrap();
    assert_eq!(recv_wait(&mut *pair.server, Channel::Unreliable), full);

    let big = vec![0; max + 1];
    assert_eq!(
        pair.client.send(Channel::Unreliable, &big),
        Err(SendError::TooLarge { size: max + 1, max })
    );
    pair.client.send(Channel::Reliable, &big).unwrap();
    assert_eq!(recv_wait(&mut *pair.server, Channel::Reliable), big);
}

pub fn closing_one_end_is_seen_at_the_other(mut pair: Pair) {
    // Everything sent before the close arrives before it.
    for sequence in 0..100 {
        pair.client
            .send_message(Channel::Reliable, &Control::Ping { sequence })
            .unwrap();
    }
    pair.client.close(4, "Build mismatch");
    assert!(matches!(
        pair.client.state(),
        ConnectionState::Closed(CloseInfo {
            by: Side::Local,
            code: 4,
            ..
        })
    ));

    let seen = closed_wait(&*pair.server);
    assert_eq!(
        seen,
        CloseInfo {
            by: Side::Remote,
            code: 4,
            reason: "Build mismatch".into(),
        }
    );

    // What arrived before the close can still be read; nothing more can be sent.
    for sequence in 0..100 {
        assert_eq!(
            pair.server.recv_message::<Control>(Channel::Reliable),
            Some(Ok(Control::Ping { sequence }))
        );
    }
    assert_eq!(pair.server.recv(Channel::Reliable), None);
    assert_eq!(
        pair.server.send_message(Channel::Reliable, &hello()),
        Err(SendError::Closed)
    );
    assert_eq!(
        pair.client.send(Channel::Unreliable, &[1]),
        Err(SendError::Closed)
    );

    // A second close changes nothing.
    pair.server.close(9, "later");
    assert_eq!(pair.server.state(), ConnectionState::Closed(seen));
}

pub fn a_server_close_code_and_reason_reach_the_client(mut pair: Pair) {
    pair.server
        .send_message(Channel::Reliable, &Control::Pong { sequence: 1 })
        .unwrap();
    // The ticket's time is up, as `placewright_replication::close` numbers it.
    pair.server.close(5, "Your ticket has expired; join again");
    assert_eq!(
        closed_wait(&*pair.client),
        CloseInfo {
            by: Side::Remote,
            code: 5,
            reason: "Your ticket has expired; join again".into(),
        }
    );
    assert_eq!(
        pair.client.recv_message::<Control>(Channel::Reliable),
        Some(Ok(Control::Pong { sequence: 1 }))
    );
}

pub fn dropping_one_end_closes_it(pair: Pair) {
    let Pair {
        listener: _listener,
        server,
        client,
    } = pair;
    drop(client);
    assert_eq!(
        closed_wait(&*server),
        CloseInfo {
            by: Side::Remote,
            code: 0,
            reason: String::new(),
        }
    );
}

/// Makes one test of each check, each given a fresh pair from `$pair`.
#[macro_export]
macro_rules! transport_conformance {
    ($pair:expr) => {
        $crate::transport_conformance!(@tests $pair;
            messages_round_trip_on_both_channels_and_both_directions,
            what_arrives_is_the_encoded_bytes,
            channels_are_separate,
            a_flipped_bit_is_rejected_and_the_connection_carries_on,
            a_truncated_frame_is_rejected_and_the_connection_carries_on,
            order_holds_on_the_reliable_channel,
            a_large_reliable_message_arrives_whole,
            a_datagram_larger_than_the_limit_is_refused,
            closing_one_end_is_seen_at_the_other,
            a_server_close_code_and_reason_reach_the_client,
            dropping_one_end_closes_it,
        );
    };
    (@tests $pair:expr; $($check:ident,)*) => {
        $(
            #[test]
            fn $check() {
                $crate::conformance::$check($pair);
            }
        )*
    };
}
