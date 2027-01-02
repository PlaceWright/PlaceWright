//! A relay's end of a connection to a game server: the same connection as a native
//! client's, on the runtime of whoever carries it, and waited on rather than polled.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use placewright_transport::close::UNREACHABLE;
use placewright_transport::stream::MAX_MESSAGE;
use placewright_transport::{
    lock, Channel, CloseInfo, ConnectionState, QuicAddress, Room, SendError, Side,
};
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinSet;

use crate::client::resolve;
use crate::connection::{
    close, info, queue, reach, run, Command, Link, RecvHalf, SendHalf, Shared, SharedRef,
};
use crate::QuicConfig;

/// Reaches game servers over QUIC from a `tokio` runtime, all of them from one socket
/// of each address family.
#[derive(Default)]
pub struct Dialer {
    config: QuicConfig,
    v4: Mutex<Option<quinn::Endpoint>>,
    v6: Mutex<Option<quinn::Endpoint>>,
}

impl Dialer {
    pub fn new(config: QuicConfig) -> Dialer {
        Dialer {
            config,
            ..Dialer::default()
        }
    }

    /// The socket to reach `target` from, opened the first time.
    fn endpoint(&self, target: SocketAddr) -> Result<quinn::Endpoint, CloseInfo> {
        let (slot, any): (_, IpAddr) = match target {
            SocketAddr::V4(_) => (&self.v4, Ipv4Addr::UNSPECIFIED.into()),
            SocketAddr::V6(_) => (&self.v6, Ipv6Addr::UNSPECIFIED.into()),
        };
        let mut slot = lock(slot);
        if let Some(endpoint) = &*slot {
            return Ok(endpoint.clone());
        }
        let endpoint = quinn::Endpoint::client(SocketAddr::new(any, 0)).map_err(|e| {
            let why = format!("cannot open a socket: {e}");
            info(Side::Local, UNREACHABLE, why)
        })?;
        Ok(slot.insert(endpoint).clone())
    }

    /// Connects to the game server at `address`, looked for at each of `hosts` in place
    /// of the address's own, by whichever answers first within the connect timeout. Only a
    /// server with the address's certificate counts as an answer. Call it on a `tokio`
    /// runtime, which then runs the connection.
    pub async fn dial(
        self: &Arc<Self>,
        address: &str,
        hosts: &[String],
    ) -> Result<RelayEnd, CloseInfo> {
        let known = QuicAddress::parse(address).ok_or_else(|| {
            let why = format!("`{address}` is not a game server's address");
            info(Side::Local, UNREACHABLE, why)
        })?;
        let mut tries = JoinSet::new();
        for host in hosts {
            let dialer = self.clone();
            let address = QuicAddress {
                host: host.clone(),
                ..known.clone()
            };
            tries.spawn(async move {
                let text = address.to_string();
                let (target, _) = resolve(&address).await?;
                let endpoint = dialer.endpoint(target)?;
                reach(&endpoint, target, &address, &text, &dialer.config).await
            });
        }
        let first = async {
            let mut why = info(Side::Local, UNREACHABLE, "there is no address to try");
            while let Some(tried) = tries.join_next().await {
                match tried {
                    Ok(Ok(reached)) => return Ok(reached),
                    Ok(Err(error)) => why = error,
                    Err(error) => why = info(Side::Local, UNREACHABLE, error.to_string()),
                }
            }
            Err(why)
        };
        let (connection, send, recv) =
            match tokio::time::timeout(self.config.connect_timeout, first).await {
                Ok(reached) => reached?,
                Err(_) => {
                    let seconds = self.config.connect_timeout.as_secs_f32();
                    let why = format!("nothing answered within {seconds} s");
                    return Err(info(Side::Local, UNREACHABLE, why));
                }
            };
        let shared = Shared::new(ConnectionState::Open, Room::AT_RELAY);
        let changed = lock(&shared).changed();
        let (commands, to_run) = mpsc::unbounded_channel();
        let (config, run_shared) = (self.config, shared.clone());
        tokio::spawn(async move {
            let (link, send) = (Link::Quic(connection), SendHalf::Quic(send));
            let recv = RecvHalf::Quic(recv);
            run(link, send, recv, run_shared, to_run, &config, MAX_MESSAGE).await;
        });
        Ok(RelayEnd {
            shared,
            commands,
            changed,
        })
    }
}

/// A relay's end of a connection to a game server. Dropping it closes it with code 0.
pub struct RelayEnd {
    shared: SharedRef,
    commands: mpsc::UnboundedSender<Command>,
    changed: Arc<Notify>,
}

impl RelayEnd {
    /// Queues one whole message for the game server.
    pub fn send(&self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        queue(&self.shared, &self.commands, channel, bytes)
    }

    /// Takes the next message from the game server.
    pub fn recv(&self, channel: Channel) -> Option<Vec<u8>> {
        lock(&self.shared).next(channel)
    }

    /// Whether nothing from the game server waits on a channel.
    pub fn is_empty(&self, channel: Channel) -> bool {
        lock(&self.shared).is_empty(channel)
    }

    pub fn state(&self) -> ConnectionState {
        lock(&self.shared).state().clone()
    }

    /// Closes the connection, after what was sent before it.
    pub fn close(&self, code: u32, reason: &str) {
        close(&self.shared, &self.commands, code, reason);
    }

    /// What closes it as [`close`](Self::close) does, for whoever does not hold it.
    pub fn closer(&self) -> impl FnOnce(u32, &str) + Send + 'static {
        let (shared, commands) = (self.shared.clone(), self.commands.clone());
        move |code, reason| close(&shared, &commands, code, reason)
    }

    /// Tells the game server how long the relay's other side takes there and back, in
    /// seconds.
    pub fn send_hop(&self, seconds: f64) {
        let _ = self.commands.send(Command::Hop(seconds));
    }

    /// How long a message takes to the game server and back, in seconds.
    pub fn round_trip(&self) -> Option<f64> {
        lock(&self.shared).round_trip()
    }

    /// The bytes of reliable messages the network has not taken yet.
    pub fn unsent(&self) -> usize {
        lock(&self.shared).unsent()
    }

    /// Waits until something has arrived, been sent or closed since the last wait. It
    /// may be dropped and called again without missing anything.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }
}

impl Drop for RelayEnd {
    fn drop(&mut self) {
        self.close(0, "");
    }
}
