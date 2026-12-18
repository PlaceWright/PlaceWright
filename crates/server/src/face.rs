//! The coordinator's face to the network: its HTTP API, served through `axum` over
//! HTTPS, or over plain HTTP to a proxy on this machine; and, from a folder given it,
//! the browser client's files, so the page and the API share one origin.
//!
//! It is a thin face. Each request becomes an [`Asked`] on a channel to the thread
//! that holds the coordinator, which answers it and goes on; the face waits for the
//! answer on a task of its own and never touches the coordinator.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_http::api::{self, Health, HealthServer};
use placewright_roles::ServerRecord;
use tokio::sync::oneshot;

/// How long a client has to finish its TLS handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// A request for the coordinator, with where its answer goes.
pub enum Asked {
    /// A frame of `placewright_login::wire` from a client, answered with the
    /// coordinator's frame.
    Client(Vec<u8>, oneshot::Sender<Vec<u8>>),
    Servers(oneshot::Sender<Vec<ServerRecord>>),
}

/// The API, served on a thread of its own until it is stopped.
pub struct Face {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Face {
    /// Serves the API on `listener`: HTTPS with `tls`, or plain HTTP without.
    /// With a `web_root`, every other path read with `GET` is a file in that folder.
    pub fn start(
        listener: std::net::TcpListener,
        tls: Option<Arc<rustls::ServerConfig>>,
        asks: mpsc::Sender<Asked>,
        web_root: Option<PathBuf>,
    ) -> Result<Face, String> {
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let (stop, stopped) = oneshot::channel::<()>();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("cannot start the coordinator's runtime: {error}"))?;
        let router = Router::new()
            .route(api::JOIN, post(join))
            .route(api::HEALTH, get(health))
            .fallback(file)
            .layer(DefaultBodyLimit::max(api::MOST_BODY))
            .with_state(Faced {
                asks,
                web_root: web_root.map(Arc::new),
            });
        let thread = std::thread::Builder::new()
            .name("coordinator api".to_owned())
            .spawn(move || {
                runtime.block_on(async move {
                    let listener = match tokio::net::TcpListener::from_std(listener) {
                        Ok(listener) => listener,
                        Err(error) => {
                            eprintln!("error: the coordinator cannot listen: {error}");
                            return;
                        }
                    };
                    let stopped = async {
                        let _ = stopped.await;
                    };
                    let served = match tls {
                        Some(tls) => {
                            let listener = TlsListener::start(listener, tls);
                            axum::serve(listener, router)
                                .with_graceful_shutdown(stopped)
                                .await
                        }
                        None => {
                            axum::serve(listener, router)
                                .with_graceful_shutdown(stopped)
                                .await
                        }
                    };
                    if let Err(error) = served {
                        eprintln!("error: the coordinator's API stopped: {error}");
                    }
                });
            })
            .map_err(|error| format!("cannot start the coordinator's thread: {error}"))?;
        Ok(Face {
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// Stops taking requests, lets those under way finish, and waits for the thread.
    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Face {
    fn drop(&mut self) {
        self.stop();
    }
}

fn stopping() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "the coordinator is stopping\n",
    )
        .into_response()
}

/// A client's frame goes to the coordinator as it is, and its answer comes back as it
/// is: a refusal is in the frame, with status 200.
/// What every request is handled with.
#[derive(Clone)]
struct Faced {
    asks: mpsc::Sender<Asked>,
    web_root: Option<Arc<PathBuf>>,
}

async fn join(State(Faced { asks, .. }): State<Faced>, body: Bytes) -> Response {
    let (answer, answered) = oneshot::channel();
    if asks.send(Asked::Client(body.to_vec(), answer)).is_err() {
        return stopping();
    }
    match answered.await {
        Ok(bytes) => (
            [(axum::http::header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        Err(_) => stopping(),
    }
}

async fn health(State(Faced { asks, .. }): State<Faced>) -> Response {
    let (answer, answered) = oneshot::channel();
    if asks.send(Asked::Servers(answer)).is_err() {
        return stopping();
    }
    match answered.await {
        Ok(records) => Json(Health {
            servers: records.iter().map(HealthServer::from_record).collect(),
        })
        .into_response(),
        Err(_) => stopping(),
    }
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "no such path\n").into_response()
}

/// A file of the web root, for a `GET` or `HEAD` of any path the API does not have.
/// `/` and a path ending in `/` are that folder's `index.html`.
async fn file(State(Faced { web_root, .. }): State<Faced>, method: Method, uri: Uri) -> Response {
    let Some(root) = web_root else {
        return not_found();
    };
    if method != Method::GET && method != Method::HEAD {
        return not_found();
    }
    let Some(path) = web_path(&root, uri.path()) else {
        return not_found();
    };
    let read = tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).ok()?;
        Some((content_type(&path), bytes))
    });
    match read.await {
        Ok(Some((kind, bytes))) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, "no-cache"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes,
        )
            .into_response(),
        _ => not_found(),
    }
}

/// The file a URL path names under `root`, or `None` for one that could reach
/// outside it: every segment must be a plain name.
fn web_path(root: &Path, path: &str) -> Option<PathBuf> {
    let mut file = root.to_path_buf();
    let path = path.strip_prefix('/')?;
    let mut segments: Vec<&str> = path.split('/').collect();
    if segments.last() == Some(&"") {
        segments.pop();
        segments.push("index.html");
    }
    for segment in segments {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        if segment.is_empty() || segment.starts_with('.') || !segment.chars().all(plain) {
            return None;
        }
        file.push(segment);
    }
    Some(file)
}

/// What a file is, by its extension: `application/wasm` matters, since a browser
/// compiles a module as it arrives only when it is told so.
fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("svg") => "image/svg+xml",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// A listener that hands `axum` connections whose TLS handshake is done. Each
/// handshake runs on a task of its own, so a slow client holds up nobody.
struct TlsListener {
    arrived: tokio::sync::mpsc::Receiver<(
        tokio_rustls::server::TlsStream<tokio::net::TcpStream>,
        SocketAddr,
    )>,
    local: std::io::Result<SocketAddr>,
}

impl TlsListener {
    fn start(listener: tokio::net::TcpListener, tls: Arc<rustls::ServerConfig>) -> TlsListener {
        let local = listener.local_addr();
        let acceptor = tokio_rustls::TlsAcceptor::from(tls);
        let (arrive, arrived) = tokio::sync::mpsc::channel(64);
        tokio::spawn(async move {
            loop {
                let (stream, remote) = match listener.accept().await {
                    Ok(accepted) => accepted,
                    Err(_) => {
                        // Out of sockets or the like: wait a moment rather than spin.
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    }
                };
                let _ = stream.set_nodelay(true);
                let acceptor = acceptor.clone();
                let arrive = arrive.clone();
                tokio::spawn(async move {
                    let shaken =
                        tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await;
                    if let Ok(Ok(stream)) = shaken {
                        let _ = arrive.send((stream, remote)).await;
                    }
                });
            }
        });
        TlsListener { arrived, local }
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.arrived.recv().await {
            Some(arrived) => arrived,
            // The accepting task has ended: there is nothing more to hand out.
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<SocketAddr> {
        match &self.local {
            Ok(address) => Ok(*address),
            Err(error) => Err(std::io::Error::new(error.kind(), error.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_web_path_stays_inside_the_root() {
        let root = Path::new("root");
        assert_eq!(web_path(root, "/"), Some(root.join("index.html")));
        assert_eq!(
            web_path(root, "/a/"),
            Some(root.join("a").join("index.html"))
        );
        assert_eq!(
            web_path(root, "/pkg/client_bg.wasm"),
            Some(root.join("pkg").join("client_bg.wasm"))
        );
        for bad in [
            "/../x",
            "/a/../../x",
            "/.hidden",
            "//x",
            "/a\\b",
            "/c:x",
            "/%2e%2e/x",
            "x",
        ] {
            assert_eq!(web_path(root, bad), None, "{bad}");
        }
        assert_eq!(content_type(Path::new("m.wasm")), "application/wasm");
    }
}
