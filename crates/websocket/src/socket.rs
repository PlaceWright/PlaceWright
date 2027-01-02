//! One end of an open WebSocket with a [`Mux`] over it: sends what may go, answers what
//! arrives, and says when the socket is lost.

use std::future::poll_fn;
use std::pin::Pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use futures_util::{Sink, Stream};
use placewright_transport::close::{PROTOCOL, TIMED_OUT};
use placewright_transport::mux::{Arrived, Mux, LINGER, LOOK_EVERY, MOST_SOCKET_MESSAGE};
use placewright_transport::{CloseInfo, Side};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::time::Interval;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::WebSocketStream;

/// How often the relay pings the socket itself. A browser answers a ping though its page
/// is busy, so a page that is held up is not taken for one that is gone.
const PING_EVERY: f64 = 5.0;

/// How a WebSocket of either end is set up: it takes no message larger than an end
/// sends, and holds small buffers, since a coordinator may carry many.
pub fn socket_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(MOST_SOCKET_MESSAGE)
        .write_buffer_size(MOST_SOCKET_MESSAGE)
        .max_message_size(Some(MOST_SOCKET_MESSAGE))
        .max_frame_size(Some(MOST_SOCKET_MESSAGE))
}

pub(crate) fn info(by: Side, code: u32, reason: impl Into<String>) -> CloseInfo {
    CloseInfo {
        by,
        code,
        reason: reason.into(),
    }
}

pub(crate) struct Socket<S> {
    socket: WebSocketStream<S>,
    pub mux: Mux,
    began: Instant,
    /// Whether something is written that the network has not taken. Nothing more is
    /// written until it has, so what waits stays where the old can be dropped.
    unflushed: bool,
    look: Interval,
    /// When the next ping goes, if this end pings.
    ping_at: Option<f64>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Socket<S> {
    /// An end of a socket that has just opened. `pings` says whether this end is the
    /// relay's, and `largest` is the largest reliable message it takes.
    pub fn new(socket: WebSocketStream<S>, pings: bool, largest: usize) -> Socket<S> {
        let mut look = tokio::time::interval(Duration::from_secs_f64(LOOK_EVERY));
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        Socket {
            socket,
            mux: Mux::new(0.0).taking_at_most(largest),
            began: Instant::now(),
            unflushed: false,
            look,
            ping_at: pings.then_some(PING_EVERY),
        }
    }

    /// The time the socket has been open, in seconds: the mux's clock.
    pub fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    fn write(&mut self, message: Message) -> Result<(), CloseInfo> {
        self.unflushed = true;
        Pin::new(&mut self.socket)
            .start_send(message)
            .map_err(|error| lost(&error))
    }

    /// Writes what may go now, if the network has taken what went before.
    fn write_what_may_go(&mut self) -> Result<(), CloseInfo> {
        if self.unflushed {
            return Ok(());
        }
        let now = self.now();
        if self.ping_at.is_some_and(|at| now >= at) {
            self.ping_at = Some(now + PING_EVERY);
            self.write(Message::Ping(Default::default()))?;
        }
        while let Some(bytes) = self.mux.take(now) {
            self.write(Message::binary(bytes))?;
        }
        Ok(())
    }

    /// Sends what may go and waits until a socket message has arrived, which
    /// may bring nothing for this end. An error is
    /// why the socket is over. It may be dropped at any time and called again: nothing
    /// is lost, and what was queued meanwhile is sent.
    pub async fn next(&mut self) -> Result<Vec<Arrived>, CloseInfo> {
        loop {
            self.write_what_may_go()?;
            let flushing = self.unflushed;
            let socket = &mut self.socket;
            let look = &mut self.look;
            let mut flushed = false;
            let came = poll_fn(|cx| {
                if flushing {
                    if let Poll::Ready(done) = Pin::new(&mut *socket).poll_flush(cx) {
                        flushed = true;
                        return Poll::Ready(done.map(|()| None));
                    }
                }
                match Pin::new(&mut *socket).poll_next(cx) {
                    Poll::Ready(Some(message)) => return Poll::Ready(message.map(Some)),
                    Poll::Ready(None) => return Poll::Ready(Err(Error::ConnectionClosed)),
                    Poll::Pending => {}
                }
                look.poll_tick(cx).map(|_| Ok(None))
            })
            .await
            .map_err(|error| lost(&error))?;
            if flushed {
                self.unflushed = false;
            }
            let now = self.now();
            let Some(message) = came else {
                if let Some(why) = self.mux.check(now) {
                    return Err(why);
                }
                continue;
            };
            match message {
                Message::Binary(bytes) => {
                    return self.mux.receive(&bytes, now).map_err(Mux::broken);
                }
                Message::Close(frame) => {
                    let code = frame.map_or(CloseCode::Normal, |frame| frame.code);
                    // A page that is left says it goes away, and so does a proxy that
                    // restarts: only the relay, which pings, hears a page.
                    let left = code == CloseCode::Away && self.ping_at.is_some();
                    return Err(if left || code == CloseCode::Normal {
                        info(Side::Remote, 0, "")
                    } else {
                        let why = format!("the connection was lost ({})", u16::from(code));
                        info(Side::Local, TIMED_OUT, why)
                    });
                }
                Message::Text(_) => return Err(Mux::broken("a socket message that is not bytes")),
                Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {
                    self.mux.heard(now);
                    // A ping is answered by the library, which leaves the pong to flush.
                    self.unflushed = true;
                }
            }
        }
    }

    /// Ends the socket after everything sent before has gone and, if this end closes the
    /// connection, has arrived; within [`LINGER`].
    pub async fn finish(mut self) {
        let linger = Duration::from_secs_f64(LINGER);
        let _ = tokio::time::timeout(linger, async {
            while !self.mux.is_finished() && self.mux.is_closing() {
                self.next().await?;
            }
            self.unflushed = false;
            self.write_what_may_go()?;
            self.socket.close(None).await.map_err(|e| lost(&e))?;
            // The other end closes in answer, and then the network does.
            while self.next().await.is_ok() {}
            Ok::<(), CloseInfo>(())
        })
        .await;
    }
}

/// Why a socket that failed is lost.
fn lost(error: &Error) -> CloseInfo {
    match error {
        Error::Capacity(_) | Error::Protocol(_) | Error::Utf8(_)
            if !matches!(
                error,
                Error::Protocol(
                    tokio_tungstenite::tungstenite::error::ProtocolError::ResetWithoutClosingHandshake
                )
            ) =>
        {
            info(Side::Local, PROTOCOL, error.to_string())
        }
        _ => info(Side::Local, TIMED_OUT, "the connection was lost"),
    }
}
