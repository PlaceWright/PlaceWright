//! Who asks whom: the windows and the servers of one game, in the process with the servers.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use placewright_native::clock::GameClock;
use placewright_player::tool::{OfServers, ServerTool, Started};
use placewright_script::Runtime;
use placewright_server::host::Beside;
use placewright_simulation::pace::Pace;

use crate::debug::{self, Debugger, Side as Scripts};
use crate::say::{Answer, Control, ServerSide, Side, State, ToHub, ToWindow, What};
use crate::server::ServerLook;

/// How long the servers are given to run a step before the windows are told to run theirs.
const STEPPING: Duration = Duration::from_millis(100);

/// How far one step moves the clock: the whole of it, whatever is lost in rounding.
pub fn step_length() -> Duration {
    Duration::from_secs_f64(Pace::step_length()) + Duration::from_nanos(1)
}

/// What a server is asked, and by whom.
pub(crate) struct Asked {
    pub window: u64,
    pub number: u64,
    pub what: What,
}

struct Window {
    key: u64,
    player: u32,
    to: Sender<ToWindow>,
}

struct Server {
    side: ServerSide,
    to: Sender<Asked>,
}

#[derive(Default)]
struct All {
    last: u64,
    windows: Vec<Window>,
    servers: Vec<Server>,
    /// What was handed on to another window, and whose it was.
    handed: HashMap<u64, (u64, u64)>,
}

struct Shared {
    clock: Mutex<GameClock>,
    /// Whether the windows run by clocks of their own, in processes of their own.
    apart: bool,
    /// What stops the scripts at a line, if anything does.
    debugger: Option<Debugger>,
    all: Mutex<All>,
}

/// Cheap to clone: each is the same one.
#[derive(Clone)]
pub struct Hub(Arc<Shared>);

/// A window's end. Dropping it is the window gone.
pub struct Link {
    pub(crate) send: Rc<dyn Fn(ToHub)>,
    pub(crate) from: Receiver<ToWindow>,
}

struct Servers(Hub);

thread_local! {
    /// The scripts of the server that starts on this thread, until it has.
    static STARTING: RefCell<Option<Rc<Scripts>>> = const { RefCell::new(None) };
}

impl OfServers for Servers {
    fn before(&self, runtime: &Runtime, place: &str, clock: &GameClock) {
        let hub = &self.0;
        // A script may stop before the server has started.
        hub.set_clock(clock);
        let Some(debugger) = &hub.0.debugger else {
            return;
        };
        let (stops, goes) = (hub.clone(), hub.clone());
        let game = debug::Game {
            clock: clock.clone(),
            apart: false,
            stop: Box::new(move || stops.control(Control::Pause)),
            go: Box::new(move || goes.control(Control::Resume)),
        };
        let name = match place {
            "" => "Server".to_owned(),
            place => format!("Server of {place}"),
        };
        STARTING.set(Some(Scripts::attach(debugger, runtime, &name, game)));
    }

    fn started(&self, started: Started<'_>) -> Box<dyn Beside> {
        Box::new(ServerLook::new(&self.0, started, STARTING.take()))
    }
}

/// Takes a window off the hub's list as it goes.
struct Listed {
    hub: Hub,
    key: u64,
}

impl Drop for Listed {
    fn drop(&mut self) {
        self.hub.all().windows.retain(|it| it.key != self.key);
        self.hub.tell();
    }
}

impl Hub {
    /// For a game with its window in this process, which runs by the same clock. That is
    /// known once its server starts.
    pub fn here(debugger: Option<Debugger>) -> (Hub, ServerTool) {
        let hub = Hub::of(GameClock::default(), false, debugger);
        let tool = hub.server_tool();
        (hub, tool)
    }

    /// For a game whose windows are in other processes.
    pub fn apart(clock: GameClock, debugger: Option<Debugger>) -> Hub {
        Hub::of(clock, true, debugger)
    }

    fn of(clock: GameClock, apart: bool, debugger: Option<Debugger>) -> Hub {
        Hub(Arc::new(Shared {
            clock: Mutex::new(clock),
            apart,
            debugger,
            all: Mutex::default(),
        }))
    }

    /// What gives each server of the game an end here.
    pub fn server_tool(&self) -> ServerTool {
        Arc::new(Servers(self.clone()))
    }

    fn all(&self) -> MutexGuard<'_, All> {
        self.0.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn clock(&self) -> GameClock {
        let clock = self.0.clock.lock();
        clock.unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The clock that the game's servers run by.
    pub(crate) fn set_clock(&self, clock: &GameClock) {
        let own = self.0.clock.lock();
        *own.unwrap_or_else(PoisonError::into_inner) = clock.clone();
    }

    /// An end for the window of this player.
    pub fn link(&self, player: u32) -> Link {
        let (to, from) = mpsc::channel();
        let key = {
            let mut all = self.all();
            all.last += 1;
            let key = all.last;
            all.windows.push(Window { key, player, to });
            key
        };
        self.tell();
        let listed = Listed {
            hub: self.clone(),
            key,
        };
        Link {
            send: Rc::new(move |said| listed.hub.take(listed.key, said)),
            from,
        }
    }

    pub(crate) fn add_server(&self, place: u64, name: String) -> (u64, Receiver<Asked>) {
        let (to, from) = mpsc::channel();
        let number = {
            let mut all = self.all();
            all.last += 1;
            let number = all.last;
            let side = ServerSide {
                number,
                place,
                name,
            };
            all.servers.push(Server { side, to });
            number
        };
        self.tell();
        (number, from)
    }

    pub(crate) fn remove_server(&self, number: u64) {
        self.all().servers.retain(|it| it.side.number != number);
        self.tell();
    }

    pub(crate) fn answer(&self, window: u64, number: u64, answer: Answer) {
        let all = self.all();
        if let Some(window) = all.windows.iter().find(|it| it.key == window) {
            let _ = window.to.send(ToWindow::Answer { number, answer });
        }
    }

    /// Tells every window how the game is.
    fn tell(&self) {
        let clock = self.clock();
        let all = self.all();
        let state = State {
            servers: all.servers.iter().map(|it| it.side.clone()).collect(),
            players: all.windows.iter().map(|it| it.player).collect(),
            stands: clock.stands(),
            steps: clock.steps(),
        };
        for window in &all.windows {
            let _ = window.to.send(ToWindow::State(state.clone()));
        }
    }

    fn take(&self, window: u64, said: ToHub) {
        match said {
            ToHub::Player(_) => {}
            ToHub::Ask { number, side, what } => {
                if !self.hand(window, number, side, what) {
                    self.answer(window, number, Answer::Gone);
                }
            }
            ToHub::Answer { number, answer } => {
                let asked = self.all().handed.remove(&number);
                if let Some((window, number)) = asked {
                    self.answer(window, number, answer);
                }
            }
            ToHub::Control(control) => self.control(control),
        }
    }

    /// Hands an ask to the side it is of. Says whether there is one.
    fn hand(&self, window: u64, number: u64, side: Side, what: What) -> bool {
        let mut all = self.all();
        match side {
            Side::Server(server) => {
                let server = all.servers.iter().find(|it| it.side.number == server);
                let asked = Asked {
                    window,
                    number,
                    what,
                };
                server.is_some_and(|it| it.to.send(asked).is_ok())
            }
            Side::Player(player) => {
                let to = all.windows.iter().find(|it| it.player == player);
                let Some(to) = to.map(|it| it.to.clone()) else {
                    return false;
                };
                all.last += 1;
                let handed = all.last;
                all.handed.insert(handed, (window, number));
                let sent = to.send(ToWindow::Ask {
                    number: handed,
                    what,
                });
                sent.is_ok()
            }
        }
    }

    fn control(&self, control: Control) {
        let clock = self.clock();
        match control {
            Control::Pause => clock.stop(),
            Control::Resume => clock.go(),
            Control::Step => {
                clock.step(step_length());
                // A window here waits for that in its own frame.
                if self.0.apart {
                    clock.until_at_rest(STEPPING);
                }
            }
        }
        self.tell();
    }
}
