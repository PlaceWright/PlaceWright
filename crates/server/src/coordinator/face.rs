//! The coordinator's face to the network: its HTTP API, served through `axum` over
//! HTTPS, or over plain HTTP to a proxy on this machine; and, from a folder given it,
//! the browser client's files, so the page and the API share one origin. Pages from
//! the other origins it is given may use the API too.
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
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_http::api::{self, Health, HealthServer};
use placewright_http::cors::{self, Origins};
use placewright_roles::ServerRecord;
use tokio::sync::oneshot;

use crate::coordinator::agents::Agents;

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
        Face::serve(listener, tls, asks, web_root, Vec::new(), None)
    }

    /// As [`start`](Face::start), and pages served from each of `origins`, as
    /// [`cors::origin`] gives them, may use the API. With `agents`, agents on host
    /// machines may join through it too, and are answered on this thread.
    pub fn serve(
        listener: std::net::TcpListener,
        tls: Option<Arc<rustls::ServerConfig>>,
        asks: mpsc::Sender<Asked>,
        web_root: Option<PathBuf>,
        origins: Vec<String>,
        agents: Option<Arc<Agents>>,
    ) -> Result<Face, String> {
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let (stop, stopped) = oneshot::channel::<()>();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("cannot start the coordinator's runtime: {error}"))?;
        let mut router = Router::new()
            .route(api::JOIN, post(join))
            .route(api::HEALTH, get(health));
        if let Some(agents) = &agents {
            router = router.merge(agents.routes());
        }
        let router = router
            .fallback(file)
            .layer(DefaultBodyLimit::max(api::MOST_BODY))
            .layer(middleware::from_fn_with_state(
                Arc::new(Origins::new(origins)),
                cross_origin,
            ))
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

/// The API's answer to a page from another origin: a preflight `OPTIONS` is answered
/// here, 204 with what the page may send for an allowed origin and 403 for any other;
/// any other request of an allowed origin is answered with its origin allowed. A
/// request with no `Origin`, or for a file, is left as it is.
async fn cross_origin(
    State(origins): State<Arc<Origins>>,
    request: Request,
    next: Next,
) -> Response {
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let Some(origin) = origin.filter(|_| request.uri().path().starts_with("/v1/")) else {
        return next.run(request).await;
    };
    let allowed = origins
        .allows(&origin)
        .then(|| HeaderValue::from_str(&origin).ok())
        .flatten();
    if request.method() == Method::OPTIONS {
        let Some(allowed) = allowed else {
            return (
                StatusCode::FORBIDDEN,
                [(header::VARY, "origin")],
                "pages from this origin may not use the API\n",
            )
                .into_response();
        };
        return (
            StatusCode::NO_CONTENT,
            [
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed),
                (
                    header::ACCESS_CONTROL_ALLOW_METHODS,
                    HeaderValue::from_static(cors::ALLOW_METHODS),
                ),
                (
                    header::ACCESS_CONTROL_ALLOW_HEADERS,
                    HeaderValue::from_static(cors::ALLOW_HEADERS),
                ),
                (
                    header::ACCESS_CONTROL_MAX_AGE,
                    HeaderValue::from_static(cors::MAX_AGE),
                ),
                (header::VARY, HeaderValue::from_static("origin")),
            ],
        )
            .into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::VARY, HeaderValue::from_static("origin"));
    if let Some(allowed) = allowed {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, allowed);
    }
    response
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
    use std::io::{Read, Write};

    use super::*;

    /// A face over plain HTTP that allows `https://store.example`, with a coordinator
    /// that knows no servers. Its address, and the face.
    fn face() -> (SocketAddr, Face) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (ask, asks) = mpsc::channel();
        std::thread::spawn(move || {
            for asked in asks {
                match asked {
                    Asked::Servers(answer) => drop(answer.send(Vec::new())),
                    Asked::Client(_, answer) => drop(answer.send(b"frame".to_vec())),
                }
            }
        });
        let origins = vec![cors::origin("https://store.example").unwrap()];
        let face = Face::serve(listener, None, ask, None, origins, None).unwrap();
        (address, face)
    }

    /// Sends one request and returns the answer's head, in lower case, and its body.
    fn ask(address: SocketAddr, request: &str) -> (String, String) {
        let mut stream = std::net::TcpStream::connect(address).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        (head.to_ascii_lowercase(), body.to_owned())
    }

    fn request(method: &str, path: &str, origin: &str, extra: &str) -> String {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\nOrigin: {origin}\r\n{extra}\
             Connection: close\r\n\r\n"
        )
    }

    #[test]
    fn a_page_from_an_allowed_origin_may_use_the_api() {
        let (address, _face) = face();
        let preflight = "Access-Control-Request-Method: POST\r\n\
                         Access-Control-Request-Headers: content-type\r\n";
        let (head, _) = ask(
            address,
            &request("OPTIONS", api::JOIN, "https://store.example", preflight),
        );
        assert!(head.starts_with("http/1.1 204"), "{head}");
        for line in [
            "access-control-allow-origin: https://store.example",
            "access-control-allow-methods: get, post",
            "access-control-allow-headers: content-type",
            "access-control-max-age: 600",
        ] {
            assert!(head.contains(line), "{line} in {head}");
        }
        let body = "Content-Type: application/octet-stream\r\nContent-Length: 3\r\n";
        let (head, answer) = ask(
            address,
            &(request("POST", api::JOIN, "https://store.example", body) + "abc"),
        );
        assert!(head.starts_with("http/1.1 200"), "{head}");
        assert!(head.contains("access-control-allow-origin: https://store.example"));
        assert_eq!(answer, "frame");
        let (head, _) = ask(
            address,
            &request("GET", api::HEALTH, "https://store.example", ""),
        );
        assert!(head.contains("access-control-allow-origin: https://store.example"));
    }

    #[test]
    fn a_page_from_another_origin_is_refused() {
        let (address, _face) = face();
        let preflight = "Access-Control-Request-Method: POST\r\n";
        let (head, _) = ask(
            address,
            &request("OPTIONS", api::JOIN, "https://elsewhere.example", preflight),
        );
        assert!(head.starts_with("http/1.1 403"), "{head}");
        assert!(!head.contains("access-control-allow"), "{head}");
        let (head, _) = ask(
            address,
            &request("GET", api::HEALTH, "https://elsewhere.example", ""),
        );
        assert!(head.starts_with("http/1.1 200"), "{head}");
        assert!(!head.contains("access-control-allow"), "{head}");
    }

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
