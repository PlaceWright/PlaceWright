//! The browser's own WebTransport behind the transport's interface: what the browser
//! client connects to a game server with. Built for `wasm32` only.
//!
//! It speaks what the game server's WebTransport side speaks (see
//! `placewright-quic`): a session to the address's
//! [`webtransport_url`](crate::QuicAddress::webtransport_url) with the certificate's
//! hash as `serverCertificateHashes`; one two-way stream laid out as
//! [`crate::stream`] says, its preamble first; the session's datagrams; and a close
//! record before the stream ends.
//!
//! Nothing here blocks or needs threads: the browser's promises are run with
//! `spawn_local`, and what arrives waits in queues for `recv`. The bindings to the
//! browser's objects are declared here, so no unstable `web-sys` feature is needed.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::rc::Rc;

use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{spawn_local, JsFuture};

use crate::close::{TIMED_OUT, UNREACHABLE};
use crate::inbox::{Inbox, Room};
use crate::mux::DATAGRAM_AGE;
use crate::stream::{close_record, cut_reason, message_header, Piece, StreamDecoder};
use crate::stream::{MAX_MESSAGE, MAX_REASON, PREAMBLE};
use crate::web_socket::now;
use crate::{
    Channel, CloseInfo, ConnectError, Connection, ConnectionState, Connector, QuicAddress,
    SendError, Side, NETWORK_MAX_DATAGRAM,
};

/// How long a session has to open before it closes with [`UNREACHABLE`]: what a
/// native client waits.
pub const CONNECT_TIMEOUT_MS: i32 = 5_000;

/// How long a closing end waits for the other to finish reading, as a native one does.
pub const CLOSE_LINGER_MS: i32 = 1_000;

#[wasm_bindgen]
extern "C" {
    #[derive(Clone)]
    type WebTransport;
    #[wasm_bindgen(constructor, catch)]
    fn new(url: &str, options: &JsValue) -> Result<WebTransport, JsValue>;
    #[wasm_bindgen(method, getter)]
    fn ready(this: &WebTransport) -> Promise;
    #[wasm_bindgen(method, getter)]
    fn closed(this: &WebTransport) -> Promise;
    #[wasm_bindgen(method, js_name = createBidirectionalStream)]
    fn create_bidirectional_stream(this: &WebTransport) -> Promise;
    #[wasm_bindgen(method, getter)]
    fn datagrams(this: &WebTransport) -> Duplex;
    #[wasm_bindgen(method, js_name = close)]
    fn close_with(this: &WebTransport, info: &JsValue);

    /// A bidirectional stream, or the session's datagrams: a readable and a writable.
    type Duplex;
    #[wasm_bindgen(method, getter)]
    fn readable(this: &Duplex) -> Readable;
    #[wasm_bindgen(method, getter)]
    fn writable(this: &Duplex) -> Writable;

    type Readable;
    #[wasm_bindgen(method, js_name = getReader)]
    fn get_reader(this: &Readable) -> Reader;
    type Reader;
    #[wasm_bindgen(method)]
    fn read(this: &Reader) -> Promise;

    type Writable;
    #[wasm_bindgen(method, js_name = getWriter)]
    fn get_writer(this: &Writable) -> Writer;
    type Writer;
    #[wasm_bindgen(method)]
    fn write(this: &Writer, chunk: &Uint8Array) -> Promise;
    #[wasm_bindgen(method, js_name = close)]
    fn finish(this: &Writer) -> Promise;

    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(handler: &js_sys::Function, ms: i32) -> JsValue;
}

/// How many datagrams the browser is asked to take before it says that one has gone. Left
/// at its own 1, it takes the next once the page hears that the last has, which a page busy
/// drawing does later than it sends.
const BROWSER_TAKES: u32 = 64;

/// The most datagrams handed to the browser that it has not said it took. The rest wait
/// here, where an old one is dropped.
const HANDED: usize = 2;

/// How often a closing end looks whether the other has finished its stream.
const LOOK_EVERY_MS: i32 = 20;

/// A promise that resolves after `ms` milliseconds.
fn sleep(ms: i32) -> JsFuture {
    JsFuture::from(Promise::new(&mut |resolve, _| {
        set_timeout(&resolve, ms);
    }))
}

/// Lets a promise settle, whichever way, without waiting on it: a write to a stream
/// that has closed fails, and that failure is no one's business.
fn ignore(promise: Promise) {
    spawn_local(async move {
        let _ = JsFuture::from(promise).await;
    });
}

/// What a connection's handle and its tasks share.
struct Shared {
    state: ConnectionState,
    inbox: Inbox,
    /// Messages sent while connecting, written once the stream is open.
    waiting: Vec<Vec<u8>>,
    session: Option<WebTransport>,
    writer: Option<Writer>,
    datagrams: Option<Writer>,
    /// The datagrams that wait for the browser to take those before them, each with when it
    /// was sent, and how many it has.
    outgoing: VecDeque<(f64, Vec<u8>)>,
    handed: usize,
    /// Why the other end said it was closing, from its close record.
    peer_close: Option<CloseInfo>,
    /// The other end's stream has ended.
    stream_ended: bool,
}

type SharedRef = Rc<RefCell<Shared>>;

fn info(by: Side, code: u32, reason: impl Into<String>) -> CloseInfo {
    CloseInfo {
        by,
        code,
        reason: reason.into(),
    }
}

fn set_closed(shared: &SharedRef, why: CloseInfo) {
    let mut shared = shared.borrow_mut();
    if !matches!(shared.state, ConnectionState::Closed(_)) {
        shared.state = ConnectionState::Closed(why);
        shared.inbox.shut();
    }
}

/// Hands the browser the datagrams it may have now. One that has waited for long is
/// dropped: a newer one says more, and a page that sends more than its browser takes would
/// else be further behind with each.
fn hand_over(shared: &SharedRef) {
    loop {
        let written = {
            let mut shared = shared.borrow_mut();
            if shared.handed >= HANDED {
                return;
            }
            let Some((at, bytes)) = shared.outgoing.pop_front() else {
                return;
            };
            let Some(datagrams) = &shared.datagrams else {
                return;
            };
            if now() - at > DATAGRAM_AGE {
                continue;
            }
            let written = datagrams.write(&Uint8Array::from(bytes.as_slice()));
            shared.handed += 1;
            written
        };
        let shared = shared.clone();
        spawn_local(async move {
            // It fails only once the session has ended.
            let _ = JsFuture::from(written).await;
            shared.borrow_mut().handed -= 1;
            hand_over(&shared);
        });
    }
}

/// Words for a browser's error.
fn words(error: &JsValue) -> String {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => String::from(error.message()),
        None => error
            .as_string()
            .unwrap_or_else(|| "the browser gave no reason".to_owned()),
    }
}

/// A message as it goes on the stream: its length, then its bytes.
fn on_stream(bytes: &[u8]) -> Uint8Array {
    let mut out = Vec::with_capacity(4 + bytes.len());
    out.extend_from_slice(&message_header(bytes.len()));
    out.extend_from_slice(bytes);
    Uint8Array::from(out.as_slice())
}

/// One end of a WebTransport session in the browser. It is not `Send`: the browser's
/// objects stay on the thread that made them. Dropping it closes it with code 0.
pub struct WebTransportConnection {
    shared: SharedRef,
    remote: String,
}

impl Connection for WebTransportConnection {
    fn send(&mut self, channel: Channel, bytes: &[u8]) -> Result<(), SendError> {
        let max = match channel {
            Channel::Reliable => MAX_MESSAGE,
            Channel::Unreliable => NETWORK_MAX_DATAGRAM,
        };
        if bytes.len() > max {
            return Err(SendError::TooLarge {
                size: bytes.len(),
                max,
            });
        }
        let mut shared = self.shared.borrow_mut();
        if matches!(shared.state, ConnectionState::Closed(_)) {
            return Err(SendError::Closed);
        }
        match channel {
            Channel::Reliable => match &shared.writer {
                // The stream keeps the order of what is written to it.
                Some(writer) => ignore(writer.write(&on_stream(bytes))),
                None => shared.waiting.push(bytes.to_vec()),
            },
            Channel::Unreliable => {
                // A datagram sent before the session opens is lost, as one may be.
                if shared.datagrams.is_some() {
                    shared.outgoing.push_back((now(), bytes.to_vec()));
                    drop(shared);
                    hand_over(&self.shared);
                }
            }
        }
        Ok(())
    }

    fn recv(&mut self, channel: Channel) -> Option<Vec<u8>> {
        self.shared.borrow_mut().inbox.pop(channel)
    }

    fn state(&self) -> ConnectionState {
        self.shared.borrow().state.clone()
    }

    fn close(&mut self, code: u32, reason: &str) {
        if self.is_closed() {
            return;
        }
        set_closed(&self.shared, info(Side::Local, code, reason));
        spawn_local(closing(self.shared.clone(), code, reason.to_owned()));
    }

    fn max_datagram_size(&self) -> usize {
        NETWORK_MAX_DATAGRAM
    }

    fn remote_address(&self) -> &str {
        &self.remote
    }
}

impl Drop for WebTransportConnection {
    fn drop(&mut self) {
        self.close(0, "");
    }
}

/// The browser client's connector: a WebTransport session to a game server's
/// `quic://` address.
#[derive(Clone, Debug, Default)]
pub struct WebTransportConnector;

impl WebTransportConnector {
    pub fn new() -> WebTransportConnector {
        WebTransportConnector
    }
}

impl Connector for WebTransportConnector {
    /// Starts a session, returned at once in `Connecting`. One that does not open in
    /// [`CONNECT_TIMEOUT_MS`], or whose certificate does not match the hash, closes
    /// with [`UNREACHABLE`]: the browser does not tell the two apart.
    fn connect(&mut self, address: &str) -> Result<Box<dyn Connection>, ConnectError> {
        let parsed = QuicAddress::parse(address)
            .ok_or_else(|| ConnectError::InvalidAddress(address.to_owned()))?;
        let shared = Rc::new(RefCell::new(Shared {
            state: ConnectionState::Connecting,
            inbox: Inbox::new(Room::AT_CLIENT),
            waiting: Vec::new(),
            session: None,
            writer: None,
            datagrams: None,
            outgoing: VecDeque::new(),
            handed: 0,
            peer_close: None,
            stream_ended: false,
        }));
        spawn_local(open(parsed, shared.clone()));
        Ok(Box::new(WebTransportConnection {
            shared,
            remote: address.to_owned(),
        }))
    }
}

/// The session's options: the one certificate it trusts, by its hash.
fn options(address: &QuicAddress) -> Result<JsValue, JsValue> {
    let hash = Object::new();
    Reflect::set(&hash, &"algorithm".into(), &"sha-256".into())?;
    Reflect::set(
        &hash,
        &"value".into(),
        &Uint8Array::from(&address.certificate.0[..]),
    )?;
    let options = Object::new();
    Reflect::set(
        &options,
        &"serverCertificateHashes".into(),
        &Array::of1(&hash),
    )?;
    Ok(options.into())
}

/// Opens the session and its stream, then starts the readers.
async fn open(address: QuicAddress, shared: SharedRef) {
    let url = address.webtransport_url();
    let unreachable = |why: String| info(Side::Local, UNREACHABLE, why);
    let session = match options(&address).and_then(|options| WebTransport::new(&url, &options)) {
        Ok(session) => session,
        Err(error) => {
            let why = format!("cannot open {url}: {}", words(&error));
            return set_closed(&shared, unreachable(why));
        }
    };
    shared.borrow_mut().session = Some(session.clone());
    let ready = Promise::race(&Array::of2(
        &session.ready(),
        &Promise::new(&mut |_, reject| {
            set_timeout(&reject, CONNECT_TIMEOUT_MS);
        }),
    ));
    let opened = async {
        JsFuture::from(ready).await?;
        JsFuture::from(session.create_bidirectional_stream()).await
    };
    let stream: Duplex = match opened.await {
        Ok(stream) => stream.unchecked_into(),
        Err(error) => {
            session.close_with(&JsValue::UNDEFINED);
            let why = format!(
                "nothing answered at {url}, or its certificate is not the one named: {}",
                words(&error)
            );
            return set_closed(&shared, unreachable(why));
        }
    };
    let writer = stream.writable().get_writer();
    ignore(writer.write(&Uint8Array::from(&PREAMBLE[..])));
    let datagrams = session.datagrams();
    // A browser without it has its own way, and is handed few at a time.
    let _ = Reflect::set(
        &datagrams,
        &"outgoingHighWaterMark".into(),
        &BROWSER_TAKES.into(),
    );
    {
        let mut shared = shared.borrow_mut();
        for message in std::mem::take(&mut shared.waiting) {
            ignore(writer.write(&on_stream(&message)));
        }
        shared.writer = Some(writer);
        shared.datagrams = Some(datagrams.writable().get_writer());
        if shared.state == ConnectionState::Connecting {
            shared.state = ConnectionState::Open;
        }
    }
    spawn_local(read_datagrams(
        datagrams.readable().get_reader(),
        shared.clone(),
    ));
    spawn_local(watch(session, shared.clone()));
    read_stream(stream.readable().get_reader(), shared).await;
}

/// What a reader gave.
enum Read {
    Chunk(Vec<u8>),
    /// The other end finished cleanly.
    End,
    /// The stream broke, or gave something that is not bytes.
    Failed,
}

async fn next(reader: &Reader) -> Read {
    let Ok(result) = JsFuture::from(reader.read()).await else {
        return Read::Failed;
    };
    let field = |name: &str| Reflect::get(&result, &name.into()).ok();
    if field("done").and_then(|done| done.as_bool()) == Some(true) {
        return Read::End;
    }
    match field("value").and_then(|value| value.dyn_into::<Uint8Array>().ok()) {
        Some(chunk) => Read::Chunk(chunk.to_vec()),
        None => Read::Failed,
    }
}

/// Reads the stream until it ends, while there is room for what comes: the browser then
/// holds back the server. When the server finishes it, everything it sent is
/// queued: the connection closes with its close record's code and reason, and our end
/// of the stream is finished in answer.
async fn read_stream(reader: Reader, shared: SharedRef) {
    let mut decoder = StreamDecoder::new(true);
    loop {
        poll_fn(|context| shared.borrow_mut().inbox.poll_room(context)).await;
        let chunk = match next(&reader).await {
            Read::Chunk(chunk) => chunk,
            Read::End => break,
            // The session's own end says why.
            Read::Failed => return,
        };
        match decoder.push(&chunk) {
            Ok(pieces) => {
                let mut shared = shared.borrow_mut();
                for piece in pieces {
                    match piece {
                        Piece::Message(bytes) => shared.inbox.push(Channel::Reliable, bytes),
                        // Only a relay writes one, and no relay speaks WebTransport.
                        Piece::Hop(_) => {}
                        Piece::Close { code, reason } => {
                            shared.peer_close = Some(info(Side::Remote, code, reason));
                        }
                    }
                }
            }
            Err(why) => {
                let code = crate::close::PROTOCOL;
                set_closed(&shared, info(Side::Local, code, why));
                return spawn_local(closing(shared.clone(), code, why.to_owned()));
            }
        }
    }
    shared.borrow_mut().stream_ended = true;
    let ended = shared.borrow_mut().peer_close.take();
    let why = match (decoder.finish(), ended) {
        (Ok(()), Some(said)) => said,
        (Ok(()), None) => info(Side::Remote, 0, ""),
        (Err(why), _) => info(Side::Local, crate::close::PROTOCOL, why),
    };
    let closing_here = matches!(shared.borrow().state, ConnectionState::Closed(_));
    set_closed(&shared, why);
    if !closing_here {
        if let Some(writer) = shared.borrow_mut().writer.take() {
            ignore(writer.finish());
        }
    }
}

async fn read_datagrams(reader: Reader, shared: SharedRef) {
    while let Read::Chunk(datagram) = next(&reader).await {
        let mut shared = shared.borrow_mut();
        shared.inbox.push(Channel::Unreliable, datagram);
    }
}

/// Watches the session's own end: one the server did not announce on the stream is a
/// lost connection.
async fn watch(session: WebTransport, shared: SharedRef) {
    let why = match JsFuture::from(session.closed()).await {
        Ok(close) => {
            let code = Reflect::get(&close, &"closeCode".into())
                .ok()
                .and_then(|code| code.as_f64())
                .map_or(0, |code| code as u32);
            let reason = Reflect::get(&close, &"reason".into())
                .ok()
                .and_then(|reason| reason.as_string())
                .unwrap_or_default();
            info(Side::Remote, code, reason)
        }
        Err(error) => info(
            Side::Local,
            TIMED_OUT,
            format!("the connection was lost: {}", words(&error)),
        ),
    };
    set_closed(&shared, why);
}

/// This end's close: the close record and the end of the stream after what is queued,
/// the server's end of its stream (at most [`CLOSE_LINGER_MS`]), then the session's
/// own close with the code and the reason.
async fn closing(shared: SharedRef, code: u32, reason: String) {
    let (writer, session) = {
        let mut shared = shared.borrow_mut();
        (shared.writer.take(), shared.session.clone())
    };
    if let Some(writer) = writer {
        ignore(writer.write(&Uint8Array::from(close_record(code, &reason).as_slice())));
        let _ = JsFuture::from(writer.finish()).await;
        let mut waited = 0;
        while !shared.borrow().stream_ended && waited < CLOSE_LINGER_MS {
            let _ = sleep(LOOK_EVERY_MS).await;
            waited += LOOK_EVERY_MS;
        }
    }
    if let Some(session) = session {
        let close = Object::new();
        let reason = cut_reason(&reason, MAX_REASON);
        let _ = Reflect::set(&close, &"closeCode".into(), &code.into());
        let _ = Reflect::set(&close, &"reason".into(), &reason.into());
        session.close_with(&close);
    }
}
