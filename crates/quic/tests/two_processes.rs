//! A client in this process and a listener in another, over UDP on 127.0.0.1.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use placewright_quic::{QuicConfig, QuicConnector};
use placewright_transport::close::TIMED_OUT;
use placewright_transport::conformance::{closed_wait, recv_message_wait, wait_until};
use placewright_transport::{
    Channel, CloseInfo, Connection, ConnectionState, Control, MessageConnection, Side,
};

/// The echo listener in a child process, and the address it wrote.
struct Echo {
    child: Child,
    address: String,
}

impl Echo {
    fn start() -> Echo {
        let mut child = Command::new(env!("CARGO_BIN_EXE_quic-echo"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the echo listener starts");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .expect("the echo listener writes its address");
        let address = line.trim().to_owned();
        assert!(address.starts_with("quic://127.0.0.1:"), "{address:?}");
        Echo { child, address }
    }
}

impl Drop for Echo {
    fn drop(&mut self) {
        // Ending its input asks it to stop; killing is for one that does not.
        drop(self.child.stdin.take());
        for _ in 0..2000 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn connect(address: &str, config: QuicConfig) -> Box<dyn Connection> {
    let client = QuicConnector::with_config(config)
        .connect_quic(address)
        .unwrap();
    wait_until("the client to open", || {
        client.state() == ConnectionState::Open
    });
    Box::new(client)
}

#[test]
fn frames_cross_to_another_process_and_back_on_both_channels() {
    let echo = Echo::start();
    let mut client = connect(&echo.address, QuicConfig::default());
    for sequence in 0..100 {
        client
            .send_message(Channel::Reliable, &Control::Ping { sequence })
            .unwrap();
    }
    for sequence in 0..100 {
        assert_eq!(
            recv_message_wait(&mut *client, Channel::Reliable),
            Ok(Control::Ping { sequence })
        );
    }
    let hello = Control::Hello {
        build_id: "build-7".into(),
    };
    client.send_message(Channel::Unreliable, &hello).unwrap();
    assert_eq!(
        recv_message_wait(&mut *client, Channel::Unreliable),
        Ok(hello)
    );
}

#[test]
fn a_close_code_and_reason_cross_from_the_other_process() {
    let echo = Echo::start();
    let mut client = connect(&echo.address, QuicConfig::default());
    client
        .send(Channel::Reliable, b"close 7 That ticket has been used")
        .unwrap();
    assert_eq!(
        closed_wait(&*client),
        CloseInfo {
            by: Side::Remote,
            code: 7,
            reason: "That ticket has been used".into(),
        }
    );
}

#[test]
fn a_process_that_vanishes_is_noticed() {
    let mut echo = Echo::start();
    let config = QuicConfig {
        idle_timeout: Duration::from_millis(800),
        keep_alive_interval: Duration::from_millis(200),
        ..QuicConfig::default()
    };
    let client = connect(&echo.address, config);
    // Killed, it sends nothing more: no close, no answer.
    echo.child.kill().unwrap();
    echo.child.wait().unwrap();
    let why = closed_wait(&*client);
    assert_eq!((why.by, why.code), (Side::Local, TIMED_OUT), "{why:?}");
}
