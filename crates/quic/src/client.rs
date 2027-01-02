//! What the two clients share, native QUIC and WebTransport: starting a connection's
//! thread, waiting for the server within the connect timeout, and running the
//! connection to its end. Each brings only how it reaches the server.

use std::future::Future;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use placewright_transport::close::UNREACHABLE;
use placewright_transport::stream::MAX_MESSAGE;
use placewright_transport::{CloseInfo, ConnectError, ConnectionState, QuicAddress, Room, Side};
use tokio::sync::{mpsc, oneshot};

use crate::connection::{
    info, run, set_closed, set_open, Command, Link, RecvHalf, SendHalf, Shared, SharedRef,
};
use crate::driver::Driver;
use crate::{QuicConfig, QuicConnection, THREAD};

/// A client's own endpoint, kept until its last packets are sent.
pub(crate) enum Endpoint {
    Quic(quinn::Endpoint),
    WebTransport(wtransport::Endpoint<wtransport::endpoint::endpoint_side::Client>),
}

impl Endpoint {
    async fn wait_idle(&self) {
        match self {
            Endpoint::Quic(endpoint) => endpoint.wait_idle().await,
            Endpoint::WebTransport(endpoint) => endpoint.wait_idle().await,
        }
    }
}

/// A connection made: its handshake done, its stream open and the preamble written.
pub(crate) struct Established {
    pub endpoint: Endpoint,
    pub link: Link,
    pub send: SendHalf,
    pub recv: RecvHalf,
}

/// Starts a connection to a [`QuicAddress`] on a thread of its own. `establish` is
/// given the address, `shown` of it, which is the address as errors name it, and the
/// timings.
pub(crate) fn connect(
    address: &str,
    config: QuicConfig,
    shown: impl FnOnce(&QuicAddress) -> String,
    establish: impl AsyncFnOnce(&QuicAddress, &str, &QuicConfig) -> Result<Established, CloseInfo>
        + Send
        + 'static,
) -> Result<QuicConnection, ConnectError> {
    let parsed = QuicAddress::parse(address)
        .ok_or_else(|| ConnectError::InvalidAddress(address.to_owned()))?;
    let shown = shown(&parsed);
    let shared = Shared::new(ConnectionState::Connecting, Room::AT_CLIENT);
    let (commands, to_run) = mpsc::unbounded_channel();
    let task_shared = shared.clone();
    let fail_shared = shared.clone();
    let driver = Driver::start(
        THREAD,
        async move |gone| {
            let established = establish(&parsed, &shown, &config);
            drive(established, &shown, config, task_shared, to_run, gone).await;
        },
        move |why| set_closed(&fail_shared, info(Side::Local, UNREACHABLE, why)),
    );
    Ok(QuicConnection::new(
        shared,
        commands,
        address.to_owned(),
        Arc::new(driver),
    ))
}

/// The client's thread: connects, then runs the connection, then lets the endpoint
/// send its last packets.
async fn drive(
    establish: impl Future<Output = Result<Established, CloseInfo>>,
    shown: &str,
    config: QuicConfig,
    shared: SharedRef,
    commands: mpsc::UnboundedReceiver<Command>,
    gone: oneshot::Receiver<()>,
) {
    let established = tokio::select! {
        result = tokio::time::timeout(config.connect_timeout, establish) => result,
        // The handle was dropped while connecting.
        _ = gone => return,
    };
    let Established {
        endpoint,
        link,
        send,
        recv,
    } = match established {
        Ok(Ok(established)) => established,
        Ok(Err(why)) => return set_closed(&shared, why),
        Err(_) => {
            let seconds = config.connect_timeout.as_secs_f32();
            let why = format!("nothing answered at {shown} within {seconds} s");
            return set_closed(&shared, info(Side::Local, UNREACHABLE, why));
        }
    };
    set_open(&shared);
    run(link, send, recv, shared, commands, &config, MAX_MESSAGE).await;
    let _ = tokio::time::timeout(config.close_linger, endpoint.wait_idle()).await;
}

/// Finds the server's socket address, and the one a client's socket binds to: any, of
/// the same family.
pub(crate) async fn resolve(address: &QuicAddress) -> Result<(SocketAddr, SocketAddr), CloseInfo> {
    let unreachable = |why: String| info(Side::Local, UNREACHABLE, why);
    let found: Vec<SocketAddr> = tokio::net::lookup_host((address.host.as_str(), address.port))
        .await
        .map_err(|e| unreachable(format!("cannot find {}: {e}", address.host)))?
        .collect();
    let target = found
        .iter()
        .find(|a| a.is_ipv4())
        .or(found.first())
        .copied()
        .ok_or_else(|| unreachable(format!("cannot find {}", address.host)))?;
    let local: SocketAddr = if target.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    Ok((target, local))
}
