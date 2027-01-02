//! A game server's listener, a relay to it, and a TCP proxy between the client and the
//! relay that a test makes slow, stops or cuts.

#![allow(dead_code, reason = "each test file uses its part")]

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use placewright_quic::{Dialer, QuicConfig, QuicListener, ServerIdentity};
use placewright_transport::address::with_relay;
use placewright_transport::conformance::{wait_until, Pair};
use placewright_transport::stream::MAX_MESSAGE;
use placewright_transport::{ConnectionState, Connector, Listener};
use placewright_websocket::{carry, socket_config, WebSocketConnector, FIRST_MESSAGE};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// What the proxy does to what crosses it.
pub struct Link {
    /// Bytes a second to the client; 0 for no limit.
    pub rate: AtomicU64,
    /// Whether nothing crosses.
    pub stalled: AtomicBool,
    /// Bytes that have crossed to the client.
    pub crossed: AtomicU64,
    /// Bytes that have crossed from the client.
    pub came: AtomicU64,
}

pub struct World {
    pub listener: QuicListener,
    /// The address the coordinator would give, with a pass.
    pub address: String,
    pub connector: WebSocketConnector,
    pub link: Arc<Link>,
    /// How many clients' first messages went to the game server.
    pub joined: Arc<AtomicUsize>,
    _runtime: tokio::runtime::Runtime,
}

pub fn world() -> World {
    world_with(FIRST_MESSAGE)
}

pub fn world_with(patience: Duration) -> World {
    let identity = ServerIdentity::generate().unwrap();
    let listener = QuicListener::bind("127.0.0.1:0", &identity, QuicConfig::default()).unwrap();
    let target = listener.address().to_owned();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let joined = Arc::new(AtomicUsize::new(0));
    let link = Arc::new(Link {
        rate: AtomicU64::new(0),
        stalled: AtomicBool::new(false),
        crossed: AtomicU64::new(0),
        came: AtomicU64::new(0),
    });
    let (relay, proxy) = runtime.block_on(async {
        let relay = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        (relay, proxy)
    });
    let relay_at = relay.local_addr().unwrap();
    let port = proxy.local_addr().unwrap().port();
    let counted = joined.clone();
    runtime.spawn(async move {
        let dialer = Arc::new(Dialer::default());
        while let Ok((stream, _)) = relay.accept().await {
            stream.set_nodelay(true).unwrap();
            let (dialer, target, counted) = (dialer.clone(), target.clone(), counted.clone());
            tokio::spawn(async move {
                let hosts = ["127.0.0.1".to_owned()];
                let server = dialer.dial(&target, &hosts).await.unwrap();
                let config = Some(socket_config());
                let accepted = tokio_tungstenite::accept_async_with_config(stream, config).await;
                let Ok(socket) = accepted else { return };
                let joined = move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                };
                carry(socket, server, patience, MAX_MESSAGE, joined).await;
            });
        }
    });
    let through = link.clone();
    runtime.spawn(async move {
        while let Ok((client, _)) = proxy.accept().await {
            let server = TcpStream::connect(relay_at).await.unwrap();
            client.set_nodelay(true).unwrap();
            server.set_nodelay(true).unwrap();
            let (from_client, to_client) = client.into_split();
            let (from_server, to_server) = server.into_split();
            tokio::spawn(pass(from_client, to_server, through.clone(), false));
            tokio::spawn(pass(from_server, to_client, through.clone(), true));
        }
    });
    World {
        address: with_relay(listener.address(), "0a1b2c").unwrap(),
        listener,
        connector: WebSocketConnector::new("127.0.0.1", port, None),
        link,
        joined,
        _runtime: runtime,
    }
}

/// Moves bytes one way, as fast as the link allows. It takes them off the sender's hands
/// at once, up to a large buffer, as a proxy does, so the sender cannot tell from its own
/// socket that the far end is behind.
async fn pass(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    link: Arc<Link>,
    limited: bool,
) {
    let (hold, mut held) = tokio::sync::mpsc::channel::<Vec<u8>>(4096);
    tokio::spawn(async move {
        let mut buffer = vec![0; 2048];
        while let Ok(size @ 1..) = from.read(&mut buffer).await {
            if hold.send(buffer[..size].to_vec()).await.is_err() {
                return;
            }
        }
    });
    let mut free_at = Instant::now();
    while let Some(bytes) = held.recv().await {
        while link.stalled.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let rate = link.rate.load(Ordering::SeqCst);
        if limited && rate > 0 {
            let takes = Duration::from_secs_f64(bytes.len() as f64 / rate as f64);
            free_at = free_at.max(Instant::now()) + takes;
            tokio::time::sleep_until(free_at.into()).await;
        }
        let count = if limited { &link.crossed } else { &link.came };
        count.fetch_add(bytes.len() as u64, Ordering::SeqCst);
        if to.write_all(&bytes).await.is_err() {
            return;
        }
    }
}

/// A listener and both ends of one connection through the relay.
pub fn pair() -> (Pair, World) {
    let mut world = world();
    let client = world.connector.connect(&world.address).unwrap();
    let mut server = None;
    wait_until("the server to accept", || {
        server = world.listener.accept();
        server.is_some()
    });
    wait_until("the client to open", || {
        client.state() == ConnectionState::Open
    });
    let identity = ServerIdentity::generate().unwrap();
    let spare = QuicListener::bind("127.0.0.1:0", &identity, QuicConfig::default()).unwrap();
    let listener = std::mem::replace(&mut world.listener, spare);
    let pair = Pair {
        listener: Box::new(listener),
        server: server.unwrap(),
        client,
    };
    (pair, world)
}
