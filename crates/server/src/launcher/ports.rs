//! The UDP ports a launcher gives its game servers when it is given a range, so a
//! firewall in front of the machine can be opened for that range alone.
//!
//! The pool is plain data: which ports of the range are given to a live server and
//! which were found held by another program. [`start_on_a_port`] is how a launcher
//! uses it: the lowest free port first, the next when another program holds one, and
//! the port back in the pool when the server's [`Lease`] is dropped, once it has
//! exited.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::rc::Rc;
use std::time::{Duration, Instant};

use placewright_roles::{
    LaunchError, Ready, RunningServer, ServerAddress, ServerOrder, ServerReply,
};
use placewright_server::quiet;

/// How long a port found held by another program is tried only after every other.
pub const SET_ASIDE_FOR: Duration = Duration::from_secs(60);

/// The ports of `--server-ports`: one port, or the first and last of a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortRange {
    pub first: u16,
    pub last: u16,
}

impl PortRange {
    /// Reads `N` or `N-M`, each a port from 1 to 65535, the first not above the last.
    pub fn parse(text: &str) -> Result<PortRange, String> {
        let malformed = || {
            format!(
                "`--server-ports` needs a port or a range of ports, such as 50000-50099, \
                 each from 1 to 65535, not `{text}`"
            )
        };
        let (first, last) = text.split_once('-').unwrap_or((text, text));
        let port = |part: &str| {
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(malformed());
            }
            part.parse::<u16>().map_err(|_| malformed())
        };
        let (first, last) = (port(first)?, port(last)?);
        if first == 0 || last == 0 {
            return Err(format!(
                "`--server-ports` cannot hold port 0, which asks the system to choose, \
                 not `{text}`: give ports from 1 to 65535, or leave the flag out"
            ));
        }
        if first > last {
            return Err(format!(
                "`--server-ports` `{text}` is empty: its first port is above its last"
            ));
        }
        Ok(PortRange { first, last })
    }
}

impl std::fmt::Display for PortRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}", self.first, self.last)
    }
}

/// Which ports of a range are given to a live server, and which were found held by
/// another program and when.
#[derive(Debug)]
pub struct PortPool {
    range: PortRange,
    given: BTreeSet<u16>,
    aside: BTreeMap<u16, Instant>,
    /// When the log last said that no port is free: once a minute at most, since every join
    /// finds it so.
    said_full: Option<Instant>,
}

impl PortPool {
    pub fn new(range: PortRange) -> PortPool {
        PortPool {
            range,
            given: BTreeSet::new(),
            aside: BTreeMap::new(),
            said_full: None,
        }
    }

    /// The ports given to no live server, in the order to try them: lowest first,
    /// and those set aside less than [`SET_ASIDE_FOR`] ago after every other.
    pub fn free(&self, now: Instant) -> Vec<u16> {
        let aside = |port: &u16| {
            self.aside
                .get(port)
                .is_some_and(|&when| now.saturating_duration_since(when) < SET_ASIDE_FOR)
        };
        let free = (self.range.first..=self.range.last).filter(|port| !self.given.contains(port));
        let (later, first): (Vec<u16>, Vec<u16>) = free.partition(aside);
        first.into_iter().chain(later).collect()
    }

    /// Gives a port to a server. It is not given again until it is given back.
    pub fn give(&mut self, port: u16) {
        debug_assert!(!self.given.contains(&port), "port {port} is given twice");
        self.given.insert(port);
    }

    /// Takes back a port whose server has exited, or never started.
    pub fn give_back(&mut self, port: u16) {
        self.given.remove(&port);
    }

    /// Notes that another program holds a port.
    pub fn set_aside(&mut self, port: u16, now: Instant) {
        self.aside.insert(port, now);
    }

    /// Notes that a port was bound, so it is no longer set aside.
    fn bound(&mut self, port: u16) {
        self.aside.remove(&port);
    }

    /// How many ports are given to live servers.
    #[cfg(test)]
    pub fn given(&self) -> usize {
        self.given.len()
    }
}

/// A pool shared by a launcher and the leases of its servers.
pub type SharedPool = Rc<RefCell<PortPool>>;

/// A port given to one server: it goes back to the pool when this is dropped.
pub struct Lease {
    pool: SharedPool,
    port: u16,
}

impl Lease {
    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.pool.borrow_mut().give_back(self.port);
    }
}

/// Why a server could not be started on one port.
#[derive(Debug)]
pub enum Attempt {
    /// Another program holds the port: the next is tried.
    Taken(String),
    /// Something else went wrong, which another port would not mend.
    Failed(String),
}

impl Attempt {
    /// The words, whichever it was.
    pub fn why(self) -> String {
        match self {
            Attempt::Taken(why) | Attempt::Failed(why) => why,
        }
    }
}

/// Whether a UDP socket can be bound at `ip` and `port` now, as a server would: one
/// another program holds, or the system keeps from us, is [`Attempt::Taken`]. The
/// socket is closed again at once, and the port can be bound again at once.
pub fn probe(ip: IpAddr, port: u16) -> Result<(), Attempt> {
    match UdpSocket::bind((ip, port)) {
        Ok(_) => Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::AddrInUse | ErrorKind::PermissionDenied
            ) =>
        {
            Err(Attempt::Taken(format!(
                "cannot bind UDP {}: {error}",
                SocketAddr::new(ip, port)
            )))
        }
        Err(error) => Err(Attempt::Failed(format!(
            "cannot bind UDP {}: {error}",
            SocketAddr::new(ip, port)
        ))),
    }
}

/// Starts a server with `start` on a free port of the pool: the lowest, and when
/// another program holds a port, that one is set aside and the next is tried. The
/// port is the server's until the lease is dropped. With no free port, or every free
/// port held by another program, the answer is [`LaunchError::Full`].
pub fn start_on_a_port<T>(
    pool: &SharedPool,
    now: impl Fn() -> Instant,
    mut start: impl FnMut(u16) -> Result<T, Attempt>,
) -> Result<(T, Lease), LaunchError> {
    let free = pool.borrow().free(now());
    let mut taken = Vec::new();
    for port in free {
        pool.borrow_mut().give(port);
        // The pool is not borrowed while the server starts.
        let result = start(port);
        let mut held = pool.borrow_mut();
        match result {
            Ok(server) => {
                held.bound(port);
                drop(held);
                let lease = Lease {
                    pool: Rc::clone(pool),
                    port,
                };
                return Ok((server, lease));
            }
            Err(Attempt::Taken(why)) => {
                held.give_back(port);
                held.set_aside(port, now());
                eprintln!(
                    "warning: port {port} is held by another program, so it is skipped: {why}"
                );
                taken.push(port);
            }
            Err(Attempt::Failed(why)) => {
                held.give_back(port);
                return Err(LaunchError::Failed(why));
            }
        }
    }
    let mut held = pool.borrow_mut();
    let (now, range) = (now(), held.range);
    let is_said =
        (held.said_full).is_some_and(|said| now.duration_since(said).as_secs_f64() < quiet::WINDOW);
    if is_said {
        return Err(LaunchError::Full);
    }
    held.said_full = Some(now);
    if taken.is_empty() {
        eprintln!("warning: every port of {range} is in use by a game server: a join is refused");
    } else {
        eprintln!(
            "warning: every port of {range} is in use by a game server or held by another \
             program: a join is refused"
        );
    }
    Err(LaunchError::Full)
}

/// A server that holds a port of the pool, which goes back once it has exited and
/// been dropped.
pub struct OnPort {
    // Dropped first: a server still running is stopped and waited for before its
    // port goes back.
    server: Box<dyn RunningServer>,
    lease: Lease,
}

impl OnPort {
    pub fn new(server: Box<dyn RunningServer>, lease: Lease) -> OnPort {
        OnPort { server, lease }
    }
}

impl RunningServer for OnPort {
    fn address(&self) -> ServerAddress {
        self.server.address()
    }
    fn ready(&mut self) -> Ready {
        let ready = self.server.ready();
        if let Ready::Again(why) = &ready {
            // Taken since it was probed: another is tried first.
            let port = self.lease.port;
            self.lease.pool.borrow_mut().set_aside(port, Instant::now());
            eprintln!("warning: port {port} is held by another program, so it is skipped: {why}");
        }
        ready
    }
    fn order(&mut self, number: u64, order: &ServerOrder) -> bool {
        self.server.order(number, order)
    }
    fn stop(&mut self) {
        self.server.stop();
    }
    fn tell(&mut self, number: u64, reply: &ServerReply) {
        self.server.tell(number, reply);
    }
    fn exited(&mut self) -> Option<Result<(), String>> {
        self.server.exited()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(first: u16, last: u16) -> PortRange {
        PortRange { first, last }
    }

    #[test]
    fn a_range_reads_as_one_port_or_two() {
        assert_eq!(PortRange::parse("5000"), Ok(range(5000, 5000)));
        assert_eq!(PortRange::parse("5000-5000"), Ok(range(5000, 5000)));
        assert_eq!(PortRange::parse("5000-5099"), Ok(range(5000, 5099)));
        assert_eq!(PortRange::parse("1-65535"), Ok(range(1, 65535)));
        assert_eq!(range(5000, 5099).to_string(), "5000-5099");
    }

    #[test]
    fn a_range_that_is_malformed_empty_reversed_or_holds_port_0_is_refused() {
        for text in [
            "",
            "-",
            "5000-",
            "-5000",
            "a",
            "5000-b",
            "5000-5001-5002",
            " 5000",
            "+5000",
            "65536",
            "5000-70000",
            "5000 - 5001",
            "50.5",
        ] {
            let why = PortRange::parse(text).unwrap_err();
            assert!(why.contains("needs a port or a range"), "{text:?}: {why}");
        }
        for text in ["0", "0-10", "0-0"] {
            let why = PortRange::parse(text).unwrap_err();
            assert!(why.contains("cannot hold port 0"), "{text:?}: {why}");
        }
        let why = PortRange::parse("5001-5000").unwrap_err();
        assert!(
            why.contains("is empty: its first port is above its last"),
            "{why}"
        );
    }

    fn pool(first: u16, last: u16) -> SharedPool {
        Rc::new(RefCell::new(PortPool::new(range(first, last))))
    }

    /// Starts a "server" that is its port, on whichever port the pool gives.
    fn start(pool: &SharedPool, now: Instant) -> Result<(u16, Lease), LaunchError> {
        start_on_a_port(pool, || now, Ok)
    }

    #[test]
    fn the_lowest_free_port_is_given_and_none_twice() {
        let pool = pool(100, 102);
        let now = Instant::now();
        let (a, lease_a) = start(&pool, now).unwrap();
        let (b, lease_b) = start(&pool, now).unwrap();
        let (c, _lease_c) = start(&pool, now).unwrap();
        assert_eq!((a, b, c), (100, 101, 102));
        assert_eq!(lease_b.port(), 101);
        assert_eq!(pool.borrow().given(), 3);

        // Full: the join is refused, and nothing changes.
        assert_eq!(start(&pool, now).err(), Some(LaunchError::Full));
        assert_eq!(pool.borrow().given(), 3);

        // A server that exits gives its port back, at once, and the lowest free port
        // is given next.
        drop(lease_b);
        drop(lease_a);
        assert_eq!(pool.borrow().free(now), [100, 101]);
        assert_eq!(start(&pool, now).unwrap().0, 100);
    }

    #[test]
    fn a_port_another_program_holds_is_skipped_and_tried_last_for_a_while() {
        let pool = pool(100, 102);
        let now = Instant::now();
        let mut tried = Vec::new();
        let (port, _first) = start_on_a_port(
            &pool,
            || now,
            |port| {
                tried.push(port);
                if port == 100 {
                    Err(Attempt::Taken("in use".to_owned()))
                } else {
                    Ok(port)
                }
            },
        )
        .unwrap();
        assert_eq!((port, tried), (101, vec![100, 101]));
        // Port 100 is free, but tried after the others while it is set aside.
        assert_eq!(pool.borrow().free(now), [102, 100]);
        assert_eq!(pool.borrow().free(now + SET_ASIDE_FOR), [100, 102]);

        // When it is all that is left, it is tried again, and it may be free now.
        let (_, _second) = start(&pool, now).unwrap();
        let (port, third) = start(&pool, now).unwrap();
        assert_eq!(port, 100);
        // Once bound, it is no longer set aside.
        drop(third);
        assert_eq!(pool.borrow().free(now), [100]);
    }

    #[test]
    fn a_probe_finds_a_port_held_and_a_port_let_go_free_at_once() {
        let ip = IpAddr::from([127, 0, 0, 1]);
        let held = UdpSocket::bind((ip, 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        assert!(matches!(probe(ip, port), Err(Attempt::Taken(_))));
        drop(held);
        probe(ip, port).unwrap();
        // And again straight after a probe: UDP keeps nothing back once closed.
        probe(ip, port).unwrap();
    }

    #[test]
    fn every_free_port_held_by_another_program_is_a_full_game() {
        let pool = pool(100, 101);
        let now = Instant::now();
        let mut tried = Vec::new();
        let result = start_on_a_port(
            &pool,
            || now,
            |port| {
                tried.push(port);
                Err::<(), _>(Attempt::Taken("in use".to_owned()))
            },
        );
        assert_eq!(result.err(), Some(LaunchError::Full));
        assert_eq!(tried, [100, 101]);
        assert_eq!(
            pool.borrow().given(),
            0,
            "no port is kept for a server that never ran"
        );
    }

    #[test]
    fn a_server_that_fails_otherwise_is_not_tried_on_another_port() {
        let pool = pool(100, 101);
        let now = Instant::now();
        let mut tried = Vec::new();
        let result = start_on_a_port(
            &pool,
            || now,
            |port| {
                tried.push(port);
                Err::<(), _>(Attempt::Failed("no place".to_owned()))
            },
        );
        assert_eq!(
            result.err(),
            Some(LaunchError::Failed("no place".to_owned()))
        );
        assert_eq!(tried, [100]);
        assert_eq!(pool.borrow().free(now), [100, 101], "nothing is set aside");
    }

    /// A launcher of servers that hold a port: the port goes back only once the
    /// launcher has seen the server exit.
    #[test]
    fn a_launched_server_holds_its_port_until_it_has_exited() {
        use placewright_roles::{
            GameId, InProcessLauncher, Launcher, PlaceId, ServerId, ServerSpec, TicketKey,
        };
        use std::cell::Cell;

        struct Server(ServerAddress, Rc<Cell<bool>>);
        impl RunningServer for Server {
            fn address(&self) -> ServerAddress {
                self.0.clone()
            }
            fn stop(&mut self) {}
            fn tell(&mut self, _: u64, _: &ServerReply) {}
            fn exited(&mut self) -> Option<Result<(), String>> {
                self.1.get().then_some(Ok(()))
            }
        }
        let pool = pool(100, 100);
        let ended = Rc::new(Cell::new(false));
        let mut launcher = {
            let (pool, ended) = (Rc::clone(&pool), Rc::clone(&ended));
            InProcessLauncher::new(move |_| {
                let (server, lease) = start_on_a_port(&pool, Instant::now, |port| {
                    Ok(Server(
                        ServerAddress(format!("at:{port}")),
                        Rc::clone(&ended),
                    ))
                })?;
                Ok(Box::new(OnPort::new(Box::new(server), lease)) as Box<dyn RunningServer>)
            })
        };
        let spec = |server| ServerSpec {
            game: GameId(1),
            place: PlaceId(1),
            server: ServerId(server),
            ticket_key: TicketKey([0; 32]),
            max_players: 50,
            job: String::new(),
            private_server: None,
        };
        assert_eq!(launcher.start(&spec(1)).unwrap().0, "at:100");
        assert_eq!(launcher.start(&spec(2)), Err(LaunchError::Full));
        launcher.stop(GameId(1), ServerId(1)).unwrap();
        // Asked to stop is not yet stopped.
        assert_eq!(launcher.start(&spec(2)), Err(LaunchError::Full));
        ended.set(true);
        launcher.watch();
        assert_eq!(launcher.start(&spec(2)).unwrap().0, "at:100");
    }
}
