//! A game server on a thread of its own, paced by its own clock.
//!
//! The thread builds its server itself, so nothing of the server's tree or runtime
//! ever crosses to another thread: only what the start function captures does, which
//! must be `Send`. The launcher holds the thread as a [`RunningServer`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use placewright_core::DataModel;
use placewright_roles::{RunningServer, ServerAddress};
use placewright_script::{Outcome, OutputSink, Stores};
use placewright_transport::Listener;

use crate::game::server::{Door, GameServer};

/// The shortest and longest a server thread sleeps between two turns. The longest
/// also bounds how long a stop takes to be seen.
const SHORTEST_WAIT: f64 = 0.001;
const LONGEST_WAIT: f64 = 0.05;

/// How long scripts have for what they bound with `BindToClose`, as Roblox documents.
pub const CLOSE_TIME: Duration = Duration::from_secs(30);

/// What a server thread runs, a turn at a time.
pub trait Turns {
    /// One turn. Returns how long, in seconds, until the next is wanted.
    fn turn(&mut self) -> f64;

    /// Told once that it is to stop.
    fn close(&mut self) {}

    /// Whether it wants more turns before it stops.
    fn is_closing(&self) -> bool {
        false
    }
}

/// A game server, as its thread runs it. The server holds its own handles on the
/// game's stores, which are closed when it stops.
pub struct Served {
    pub server: GameServer,
    /// When the server started, for its clock.
    pub started: Instant,
}

impl Served {
    /// Starts a server on a loaded place, by the real clock, and then runs `scripts`,
    /// each a name and its source, on it. `failed` is called for each that fails.
    pub fn start(
        model: DataModel,
        listener: Box<dyn Listener>,
        door: Door,
        stores: Stores,
        sink: impl OutputSink + 'static,
        scripts: &[(String, String)],
        failed: impl Fn(),
    ) -> Result<Served, String> {
        let started = Instant::now();
        let clock = move || started.elapsed().as_secs_f64();
        let server = GameServer::start(model, listener, door, stores, sink, clock)?;
        for (name, source) in scripts {
            if server.run_source(name, source) == Outcome::Failed {
                failed();
            }
        }
        Ok(Served { server, started })
    }
}

impl Turns for Served {
    /// Takes what the clients sent, runs the steps the real clock says are due, each
    /// polling the stores, and tells each client what changed.
    fn turn(&mut self) -> f64 {
        self.server.pump(self.started.elapsed().as_secs_f64());
        self.server.until_next_step()
    }

    fn close(&mut self) {
        self.server.close();
    }

    fn is_closing(&self) -> bool {
        self.server.is_closing()
    }
}

/// Gives `turns` a turn whenever one is wanted, sleeping between two, until `stop`
/// says to, and then for as long as `turns` is closing, up to [`CLOSE_TIME`]. `stop` is
/// asked before every turn.
pub fn serve<T: Turns>(turns: &mut T, mut stop: impl FnMut(&T) -> bool) {
    let turn = |turns: &mut T| {
        let wait = turns.turn().clamp(SHORTEST_WAIT, LONGEST_WAIT);
        std::thread::sleep(Duration::from_secs_f64(wait));
    };
    while !stop(turns) {
        turn(turns);
    }
    turns.close();
    let asked = Instant::now();
    while turns.is_closing() && asked.elapsed() < CLOSE_TIME {
        turn(turns);
    }
}

/// A game server running on a thread of its own.
pub struct ServerThread {
    address: ServerAddress,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// How it ended, once it has been seen to.
    ended: Option<Result<(), String>>,
}

impl ServerThread {
    /// Starts a thread that makes its server with `start` and then gives it turns
    /// until it is stopped. Returns once the server is made, so a server that cannot
    /// start is an error here.
    pub fn spawn<T: Turns + 'static>(
        address: ServerAddress,
        start: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Result<ServerThread, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, started) = mpsc::channel();
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name(format!("game server {address}"))
                .spawn(move || {
                    let mut turns = match start() {
                        Ok(turns) => turns,
                        Err(error) => {
                            let _ = ready.send(Err(error));
                            return;
                        }
                    };
                    let _ = ready.send(Ok(()));
                    serve(&mut turns, |_| stop.load(Ordering::Relaxed));
                })
                .map_err(|error| format!("cannot start a thread for the game server: {error}"))?
        };
        match started.recv() {
            Ok(Ok(())) => Ok(ServerThread {
                address,
                stop,
                thread: Some(thread),
                ended: None,
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            // The thread ended with no word: it panicked while starting.
            Err(_) => Err(ended(thread.join()).unwrap_err()),
        }
    }
}

/// How a server thread's end reads to the launcher: a panic is a failure.
fn ended(joined: std::thread::Result<()>) -> Result<(), String> {
    joined.map_err(|panic| {
        let text = panic
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no message".to_owned());
        format!("the game server panicked: {text}")
    })
}

impl RunningServer for ServerThread {
    fn address(&self) -> ServerAddress {
        self.address.clone()
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn exited(&mut self) -> Option<Result<(), String>> {
        if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            let thread = self.thread.take()?;
            self.ended = Some(ended(thread.join()));
        }
        self.ended.clone()
    }
}

impl Drop for ServerThread {
    /// Stops the server and waits for its thread, so that what it owns, its data
    /// store above all, is closed before the process goes on.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
