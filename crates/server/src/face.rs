//! The coordinator's face to the network: its HTTP API, served through `axum` over
//! HTTPS, or over plain HTTP to a proxy on this machine.
//!
//! It is a thin face. Each request becomes an [`Asked`] on a channel to the thread
//! that holds the coordinator, which answers it and goes on; the face waits for the
//! answer on a task of its own and never touches the coordinator.

use std::net::SocketAddr;
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use placewright_http::api::{self, code, ErrorReply, Health, HealthServer, JoinBody, JoinReply};
use placewright_roles::{JoinAnswer, JoinError, JoinRequest, ServerRecord};
use tokio::sync::oneshot;

/// How long a client has to finish its TLS handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// A request for the coordinator, with where its answer goes.
pub enum Asked {
    Join(JoinRequest, oneshot::Sender<Result<JoinAnswer, JoinError>>),
    Servers(oneshot::Sender<Vec<ServerRecord>>),
}

/// The API, served on a thread of its own until it is stopped.
pub struct Face {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Face {
    /// Serves the API on `listener`: HTTPS with `tls`, or plain HTTP without.
    pub fn start(
        listener: std::net::TcpListener,
        tls: Option<Arc<rustls::ServerConfig>>,
        asks: mpsc::Sender<Asked>,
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
            .fallback(not_found)
            .layer(DefaultBodyLimit::max(api::MOST_BODY))
            .with_state(asks);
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

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    let reply = ErrorReply {
        error: code.to_owned(),
        message: message.into(),
    };
    (status, Json(reply)).into_response()
}

fn stopping() -> Response {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        code::STOPPING,
        "the coordinator is stopping",
    )
}

async fn join(State(asks): State<mpsc::Sender<Asked>>, body: Bytes) -> Response {
    let request = match serde_json::from_slice::<JoinBody>(&body)
        .map_err(|error| error.to_string())
        .and_then(|body| body.to_request())
    {
        Ok(request) => request,
        Err(why) => {
            return error(
                StatusCode::BAD_REQUEST,
                code::BAD_REQUEST,
                format!("not a join: {why}"),
            )
        }
    };
    let (answer, answered) = oneshot::channel();
    if asks.send(Asked::Join(request, answer)).is_err() {
        return stopping();
    }
    match answered.await {
        Ok(Ok(answer)) => Json(JoinReply::from_answer(&answer)).into_response(),
        Ok(Err(join_error)) => {
            let (status, reply) = ErrorReply::from_join_error(&join_error);
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
            (status, Json(reply)).into_response()
        }
        Err(_) => stopping(),
    }
}

async fn health(State(asks): State<mpsc::Sender<Asked>>) -> Response {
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

async fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, code::BAD_REQUEST, "no such path")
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
