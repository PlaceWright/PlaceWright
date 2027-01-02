//! The browser's own WebSocket behind the transport's interface: how the browser client
//! reaches a game server where WebTransport does not, through the coordinator. Built for
//! `wasm32` only.
//!
//! Each socket message is what [`crate::mux`] says. Nothing here blocks: what arrives is
//! taken in the socket's own events, which also send what may then go, and a timer looks
//! after a socket that is silent. A page in the background has its timers slowed, but
//! its events still come, and the relay's beats bring those.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{ArrayBuffer, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use crate::address::{relay_path, split_relay};
use crate::close::{TIMED_OUT, UNREACHABLE};
use crate::inbox::{Inbox, Room};
use crate::mux::{Arrived, Mux, CONNECT_TIMEOUT, LINGER, LOOK_EVERY};
use crate::stream::MAX_MESSAGE;
use crate::{
    Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, SendError, Side,
    NETWORK_MAX_DATAGRAM,
};

#[wasm_bindgen]
extern "C" {
    type WebSocket;
    #[wasm_bindgen(constructor, catch)]
    fn new(url: &str) -> Result<WebSocket, JsValue>;
    #[wasm_bindgen(method, setter = binaryType)]
    fn set_binary_type(this: &WebSocket, kind: &str);
    #[wasm_bindgen(method, setter = onopen)]
    fn set_onopen(this: &WebSocket, handler: Option<&js_sys::Function>);
    #[wasm_bindgen(method, setter = onmessage)]
    fn set_onmessage(this: &WebSocket, handler: Option<&js_sys::Function>);
    #[wasm_bindgen(method, setter = onclose)]
    fn set_onclose(this: &WebSocket, handler: Option<&js_sys::Function>);
    #[wasm_bindgen(method, catch)]
    fn send(this: &WebSocket, data: &Uint8Array) -> Result<(), JsValue>;
    #[wasm_bindgen(method)]
    fn close(this: &WebSocket);

    /// A `MessageEvent` or a `CloseEvent`.
    type SocketEvent;
    #[wasm_bindgen(method, getter)]
    fn data(this: &SocketEvent) -> JsValue;
    #[wasm_bindgen(method, getter)]
    fn code(this: &SocketEvent) -> u16;

    #[wasm_bindgen(js_name = setInterval)]
    fn set_interval(handler: &js_sys::Function, ms: i32) -> JsValue;
    #[wasm_bindgen(js_name = clearInterval)]
    fn clear_interval(id: &JsValue);
    #[wasm_bindgen(js_namespace = performance, js_name = now)]
    fn performance_now() -> f64;
}

/// The page's clock, in seconds.
pub(crate) fn now() -> f64 {
    performance_now() / 1000.0
}

/// The code a socket closes with when all went well.
const NORMAL: u16 = 1000;

/// What calls back from the browser, kept for as long as it may.
struct Handlers {
    _open: Closure<dyn FnMut()>,
    _message: Closure<dyn FnMut(SocketEvent)>,
    _close: Closure<dyn FnMut(SocketEvent)>,
    _tick: Closure<dyn FnMut()>,
    timer: JsValue,
}

struct Shared {
    state: ConnectionState,
    socket: WebSocket,
    mux: Mux,
    /// Whether the socket has opened, and so may be sent on.
    opened: bool,
    began: f64,
    looked: f64,
    /// When this end closed, while it waits for the other to have read everything.
    closing: Option<f64>,
    inbox: Inbox,
    handlers: Option<Handlers>,
}

fn info(by: Side, code: u32, reason: impl Into<String>) -> CloseInfo {
    CloseInfo {
        by,
        code,
        reason: reason.into(),
    }
}

impl Shared {
    fn set_closed(&mut self, why: CloseInfo) {
        if !matches!(self.state, ConnectionState::Closed(_)) {
            self.state = ConnectionState::Closed(why);
            self.inbox.shut();
        }
    }

    /// Sends what may go now, and lets go of the socket once a close has been read.
    fn pump(&mut self) {
        if !self.opened || self.handlers.is_none() {
            return;
        }
        while let Some(bytes) = self.mux.take(now()) {
            // It fails only on a socket that has closed, which its own event tells of.
            let _ = self.socket.send(&Uint8Array::from(bytes.as_slice()));
        }
        if self.mux.is_finished() {
            self.end();
        }
    }

    /// Closes the socket and lets go of what listens to it.
    fn end(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        self.socket.close();
        if let Some(handlers) = self.handlers.take() {
            clear_interval(&handlers.timer);
            // One of them may be what is running.
            spawn_local(async move { drop(handlers) });
        }
    }

    fn opened(&mut self) {
        self.opened = true;
        self.mux.was_away(now());
        if self.state == ConnectionState::Connecting {
            self.state = ConnectionState::Open;
        }
        self.pump();
    }

    fn arrived(&mut self, event: &SocketEvent) {
        let bytes = match event.data().dyn_into::<ArrayBuffer>() {
            Ok(buffer) => Uint8Array::new(&buffer).to_vec(),
            Err(_) => return self.broken("a socket message that is not bytes"),
        };
        match self.mux.receive(&bytes, now()) {
            Ok(arrived) => {
                for arrived in arrived {
                    match arrived {
                        Arrived::Reliable(bytes) => self.inbox.push(Channel::Reliable, bytes),
                        Arrived::Unreliable(bytes) => {
                            self.inbox.push(Channel::Unreliable, bytes);
                        }
                        Arrived::Close { code, reason } => {
                            self.set_closed(info(Side::Remote, code, reason));
                            // The other end is told that it has all arrived.
                            self.pump();
                            return self.end();
                        }
                    }
                }
                self.mux.hold(!self.inbox.has_room());
                self.pump();
            }
            Err(why) => self.broken(why),
        }
    }

    fn broken(&mut self, why: &str) {
        self.set_closed(Mux::broken(why));
        self.end();
    }

    /// The socket closed without a word on it.
    fn socket_closed(&mut self, code: u16) {
        self.set_closed(if !self.opened {
            let why = "the game's server did not open a WebSocket";
            info(Side::Local, UNREACHABLE, why)
        } else if code == NORMAL {
            info(Side::Remote, 0, "")
        } else {
            let why = format!("the connection was lost ({code})");
            info(Side::Local, TIMED_OUT, why)
        });
        self.end();
    }

    fn tick(&mut self) {
        let now = now();
        let gap = now - std::mem::replace(&mut self.looked, now);
        if !self.opened {
            if now - self.began > CONNECT_TIMEOUT {
                let why = "the game's server did not open a WebSocket in time";
                self.set_closed(info(Side::Local, UNREACHABLE, why));
                self.end();
            }
            return;
        }
        // The page was held up, and what arrived meanwhile may still be waiting.
        if gap > 4.0 * LOOK_EVERY {
            self.mux.was_away(now);
        }
        if (self.closing).is_some_and(|since| now - since > LINGER) {
            return self.end();
        }
        if let Some(why) = self.mux.check(now) {
            self.set_closed(why);
            return self.end();
        }
        self.pump();
    }
}

/// One end of a WebSocket in the browser. It is not `Send`: the browser's objects stay
/// on the thread that made them. Dropping it closes it with code 0.
struct WebSocketConnection {
    shared: Rc<RefCell<Shared>>,
    remote: String,
}

impl Connection for WebSocketConnection {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        let max = match channel {
            Channel::Reliable => MAX_MESSAGE,
            Channel::Unreliable => NETWORK_MAX_DATAGRAM,
        };
        if bytes.len() > max {
            let size = bytes.len();
            return Err(SendError::TooLarge { size, max });
        }
        let mut shared = self.shared.borrow_mut();
        if matches!(shared.state, ConnectionState::Closed(_)) {
            return Err(SendError::Closed);
        }
        match channel {
            Channel::Reliable => shared.mux.send_reliable(bytes),
            Channel::Unreliable => shared.mux.send_unreliable(bytes.to_vec(), now()),
        }
        shared.pump();
        Ok(())
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        let mut shared = self.shared.borrow_mut();
        let full = !shared.inbox.has_room();
        let message = shared.inbox.pop(channel);
        if full && shared.inbox.has_room() {
            shared.mux.hold(false);
            shared.pump();
        }
        message
    }

    fn state(&self) -> ConnectionState {
        self.shared.borrow().state.clone()
    }

    fn close(&mut self, code: u32, reason: &str) {
        let mut shared = self.shared.borrow_mut();
        if matches!(shared.state, ConnectionState::Closed(_)) {
            return;
        }
        shared.set_closed(info(Side::Local, code, reason));
        if !shared.opened {
            return shared.end();
        }
        shared.closing = Some(now());
        shared.mux.close(code, reason);
        shared.pump();
    }

    fn max_datagram_size(&self) -> usize {
        NETWORK_MAX_DATAGRAM
    }

    fn remote_address(&self) -> &str {
        &self.remote
    }

    fn round_trip(&self) -> Option<f64> {
        self.shared.borrow().mux.whole_round_trip()
    }
}

impl Drop for WebSocketConnection {
    fn drop(&mut self) {
        self.close(0, "");
    }
}

/// The browser client's way to a game server through the coordinator.
#[derive(Clone, Debug)]
pub struct WebSocketConnector {
    /// Where the coordinator is, as `wss://host:port`.
    base: String,
}

impl WebSocketConnector {
    /// Connects through the coordinator at `origin`, `https://host:port` or, on this
    /// machine, `http://host:port`.
    pub fn new(origin: &str) -> WebSocketConnector {
        let origin = origin.trim_end_matches('/');
        // `https` becomes `wss` and `http` `ws`.
        let base = match origin.strip_prefix("http") {
            Some(rest) => format!("ws{rest}"),
            None => origin.to_owned(),
        };
        WebSocketConnector { base }
    }
}

impl Connector for WebSocketConnector {
    /// Starts a WebSocket to the relay the address carries, returned at once in
    /// `Connecting`. One that does not open closes with [`UNREACHABLE`]: the browser
    /// does not say why.
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        let (direct, pass) = split_relay(address);
        let path = (pass.and_then(relay_path))
            .ok_or_else(|| ConnectError::InvalidAddress(direct.to_owned()))?;
        let url = format!("{}{path}", self.base);
        let socket = WebSocket::new(&url).map_err(|_| ConnectError::Refused(self.base.clone()))?;
        socket.set_binary_type("arraybuffer");
        let began = now();
        let shared = Rc::new(RefCell::new(Shared {
            state: ConnectionState::Connecting,
            socket,
            mux: Mux::new(began),
            opened: false,
            began,
            looked: began,
            closing: None,
            inbox: Inbox::new(Room::AT_CLIENT),
            handlers: None,
        }));
        let on = |shared: &Rc<RefCell<Shared>>| shared.clone();
        let (at_open, at_message, at_close, at_tick) =
            (on(&shared), on(&shared), on(&shared), on(&shared));
        let open = Closure::new(move || at_open.borrow_mut().opened());
        let message = Closure::new(move |event: SocketEvent| {
            at_message.borrow_mut().arrived(&event);
        });
        let close = Closure::new(move |event: SocketEvent| {
            at_close.borrow_mut().socket_closed(event.code());
        });
        let tick = Closure::new(move || at_tick.borrow_mut().tick());
        {
            let mut shared = shared.borrow_mut();
            shared
                .socket
                .set_onopen(Some(open.as_ref().unchecked_ref()));
            shared
                .socket
                .set_onmessage(Some(message.as_ref().unchecked_ref()));
            shared
                .socket
                .set_onclose(Some(close.as_ref().unchecked_ref()));
            let every = (LOOK_EVERY * 1000.0) as i32;
            shared.handlers = Some(Handlers {
                timer: set_interval(tick.as_ref().unchecked_ref(), every),
                _open: open,
                _message: message,
                _close: close,
                _tick: tick,
            });
        }
        Ok(Box::new(WebSocketConnection {
            shared,
            remote: direct.to_owned(),
        }))
    }
}
