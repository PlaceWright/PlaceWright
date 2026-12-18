//! A QUIC listener that echoes, for the tests that cross a process boundary.
//!
//! It listens on 127.0.0.1 at a port the system chooses and writes its address as the
//! first line of its output. Every message that arrives goes back on the channel it
//! came on, except a reliable `close <code> <reason>`, which closes that connection
//! with the code and the reason. It exits when its input ends.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use placewright_quic::{QuicConfig, QuicConnection, QuicListener, ServerIdentity};
use placewright_transport::{Channel, Connection, Listener};

fn main() {
    let identity = ServerIdentity::generate().expect("a certificate");
    let mut listener =
        QuicListener::bind("127.0.0.1:0", &identity, QuicConfig::default()).expect("a port");
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", listener.address()).expect("the address is written");
    out.flush().expect("the address is written");
    drop(out);

    let input_ended = Arc::new(AtomicBool::new(false));
    let ended = input_ended.clone();
    std::thread::spawn(move || {
        for _ in std::io::stdin().lock().lines() {}
        ended.store(true, Ordering::SeqCst);
    });

    let mut connections: Vec<QuicConnection> = Vec::new();
    while !input_ended.load(Ordering::SeqCst) {
        connections.extend(std::iter::from_fn(|| listener.accept_quic()));
        for connection in &mut connections {
            echo(connection);
        }
        connections.retain(|c| !c.is_closed());
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn echo(connection: &mut QuicConnection) {
    for channel in [Channel::Reliable, Channel::Unreliable] {
        while let Some(bytes) = connection.recv(channel) {
            if let Some((code, reason)) = close_request(channel, &bytes) {
                connection.close(code, reason);
                return;
            }
            let _ = connection.send(channel, &bytes);
        }
    }
}

fn close_request(channel: Channel, bytes: &[u8]) -> Option<(u32, &str)> {
    if channel != Channel::Reliable {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?.strip_prefix("close ")?;
    let (code, reason) = text.split_once(' ')?;
    Some((code.parse().ok()?, reason))
}
