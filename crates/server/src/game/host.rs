//! A game server on a thread of its own, paced by its own clock.
//!
//! The thread builds its server itself, so nothing of the server's tree or runtime
//! ever crosses to another thread: only what the start function captures does, which
//! must be `Send`. The launcher holds the thread as a [`RunningServer`].

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use placewright_core::DataModel;
use placewright_native::clock::{GameClock, Part};
use placewright_roles::{RunningServer, ServerAddress, ServerReply};
use placewright_script::{Outcome, OutputSink, Runtime, Stores};
use placewright_transport::Listener;

use crate::game::server::{Door, GameServer};

/// The shortest and longest a server thread sleeps between two turns. The longest
/// also bounds how long a stop takes to be seen.
const SHORTEST_WAIT: f64 = 0.001;
const LONGEST_WAIT: f64 = 0.05;
/// How long a server at rest waits at most before it looks whether it is to stop.
const AT_REST: Duration = Duration::from_millis(250);
/// The same where something [beside](Beside) it waits for what it finds.
const LOOKED_AT: Duration = Duration::from_millis(10);
/// How long the functions given to `game:BindToClose` have before the server stops all
/// the same, as documented for Roblox.
pub const CLOSING_TIME: Duration = Duration::from_secs(30);

/// Gives a runtime the machine's time of day and a seed of its own for what is random,
/// as a game that is really played has them.
pub fn give_real_time(runtime: &Runtime) {
    runtime.set_wall_clock(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |since| since.as_secs_f64())
    });
    // The standard library's hashers are seeded by the system.
    runtime.set_random_seed(RandomState::new().build_hasher().finish());
}

/// A name for a running server that no other has: a random UUID, for the `game.JobId` of
/// one that no coordinator named.
pub fn new_job_id() -> String {
    let half = || RandomState::new().build_hasher().finish();
    let bits = (u128::from(half()) << 64) | u128::from(half());
    placewright_roles::uuid(bits.to_be_bytes())
}

/// What a server thread runs, a turn at a time.
pub trait Turns {
    /// One turn. Returns how long, in seconds, until the next is wanted.
    fn turn(&mut self) -> f64;
    /// Told once that the server is to stop. It is given turns until
    /// [`is_closed`](Self::is_closed), for [`CLOSING_TIME`] at most.
    fn begin_close(&mut self) {}
    /// Whether nothing is left to do before stopping.
    fn is_closed(&self) -> bool {
        true
    }
}

/// What a program does with a game server it runs beside what the server does itself, as a
/// tool that shows its tree: it is given a look at it each turn, on its thread. A server that
/// plays a built game has none.
pub trait Beside {
    fn turn(&mut self, server: &GameServer);
}

/// A game server, as its thread runs it. The server holds its own handles on the
/// game's stores, which are closed when it stops.
pub struct Served {
    pub server: GameServer,
    /// The server's part in the game's clock, which it runs by.
    clock: Part,
    /// Whether all that was asked of the data store is done, since the clock stands still.
    settled: bool,
    /// How many of the steps that a standing clock was moved on by it has run.
    stepped: u64,
    /// What else has a look at it each turn.
    pub beside: Option<Box<dyn Beside>>,
    /// How many steps it runs in all before it is to stop, if it is to stop by itself.
    /// What it does at its close may take more.
    pub most_steps: Option<u64>,
}

impl Served {
    /// Starts a server on a loaded place, by `clock`, and then runs `scripts`, each a name
    /// and its source, on it. `before` is called on the runtime before any script starts, and
    /// `failed` for each of `scripts` that fails.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        model: DataModel,
        listener: Box<dyn Listener>,
        door: Door,
        stores: Stores,
        sink: impl OutputSink + 'static,
        scripts: &[(String, String)],
        clock: &GameClock,
        before: impl FnOnce(&Runtime),
        failed: impl Fn(),
    ) -> Result<Served, String> {
        let reads = clock.clone();
        let reads = move || reads.seconds();
        let prepare = |runtime: &Runtime| {
            give_real_time(runtime);
            before(runtime);
        };
        let server =
            GameServer::start_prepared(model, listener, door, stores, sink, reads, prepare)?;
        if let Some(pulse) = server.runtime().pulse() {
            placewright_native::work::pulse(clock, "server scripts", move || pulse.beat());
        }
        let maker = placewright_native::work::runner("script code");
        server.runtime().make_code_with(maker);
        for (name, source) in scripts {
            if server.run_file(name, source) == Outcome::Failed {
                failed();
            }
        }
        Ok(Served {
            server,
            clock: clock.take_part(),
            settled: false,
            stepped: clock.steps(),
            beside: None,
            most_steps: None,
        })
    }
}

impl Turns for Served {
    /// Takes what the clients sent, runs the steps the real clock says are due, each
    /// polling the stores, and tells each client what changed. While the clock stands still
    /// no step is due: what was asked of the data store is carried out, and the server rests,
    /// but for one step each time the clock is moved on by one.
    fn turn(&mut self) -> f64 {
        if let Some(beside) = &mut self.beside {
            beside.turn(&self.server);
        }
        if self.server.runtime().is_behind() {
            // A script is stopped in the middle of something, and nothing goes on without it.
            self.clock.rests();
            (self.clock.clock()).until_it_moves(self.clock.clock().steps(), LOOKED_AT);
            return 0.0;
        }
        if self.clock.clock().stands() {
            if self.clock.clock().steps() != self.stepped {
                self.stepped += 1;
                self.settled = false;
                self.server.pump_one(self.clock.clock().seconds());
                return 0.0;
            }
            self.settled |= self.server.runtime().settle_data();
            if self.settled {
                self.clock.rests();
                let most = match self.beside {
                    Some(_) => LOOKED_AT,
                    None => AT_REST,
                };
                self.clock.clock().until_it_moves(self.stepped, most);
            }
            return 0.0;
        }
        self.settled = false;
        let left = self.most_steps.map_or(u32::MAX, |most| {
            let left = most.saturating_sub(self.server.runtime().step_count());
            left.try_into().unwrap_or(u32::MAX)
        });
        let now = self.clock.clock().seconds();
        self.server.pump_at_most(now, left);
        self.server.until_next_step()
    }

    fn begin_close(&mut self) {
        self.most_steps = None;
        self.server.begin_close();
    }

    fn is_closed(&self) -> bool {
        self.server.runtime().is_closed()
    }
}

/// Gives `turns` a turn whenever one is wanted, sleeping between two, until `stop`
/// says to, and then until what it does at its close is done. `stop` is asked before
/// every turn.
pub fn serve<T: Turns>(turns: &mut T, mut stop: impl FnMut(&T) -> bool) {
    while !stop(turns) {
        turn_and_wait(turns);
    }
    turns.begin_close();
    let begun = Instant::now();
    while !turns.is_closed() && begun.elapsed() < CLOSING_TIME {
        turn_and_wait(turns);
    }
}

fn turn_and_wait(turns: &mut impl Turns) {
    let wait = turns.turn().clamp(SHORTEST_WAIT, LONGEST_WAIT);
    std::thread::sleep(Duration::from_secs_f64(wait));
}

/// A game server running on a thread of its own.
pub struct ServerThread {
    address: ServerAddress,
    /// Hands the server what the coordinator answers.
    replies: mpsc::Sender<(u64, ServerReply)>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// How it ended, once it has been seen to.
    ended: Option<Result<(), String>>,
}

impl ServerThread {
    /// Starts a thread that makes its server with `start` and then gives it turns
    /// until it is stopped. Returns once the server is made, so a server that cannot
    /// start is an error here. What the coordinator answers the server goes on
    /// `replies`, whose other end is in the server's door.
    pub fn spawn<T: Turns + 'static>(
        address: ServerAddress,
        replies: mpsc::Sender<(u64, ServerReply)>,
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
                replies,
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

    fn tell(&mut self, number: u64, reply: &ServerReply) {
        // A server that has ended waits for no answer.
        let _ = self.replies.send((number, reply.clone()));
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
