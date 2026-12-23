//! The `place` command: one game server for one place, in this process's main
//! thread. This is the server executable's startup, the one place it chooses what
//! stands behind each interface the server calls: the listener, the data store, the
//! memory store and messaging, the ticket check and where the server's word for the
//! coordinator goes.
//!
//! Started by a launcher, with `--launched`, it speaks the [`control`] lines on its
//! standard input and output: it says where it listens and what it has for the
//! coordinator, and stops when asked or when its input ends.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use placewright_netstore::{PostgresDataStore, RedisMemoryStore, RedisMessaging, DEFAULT_PREFIX};
use placewright_quic::{QuicAddress, QuicConfig, QuicListener, ServerIdentity};
use placewright_roles::{
    DataStore, GameId, InProcessMemoryHub, InProcessMessageHub, MemoryStore, Messaging, PlaceId,
    ServerId, ServerNotice, TicketIssuer, TicketKey,
};
use placewright_script::{Outcome, OutputLevel, Stores};
use placewright_server::host::{self, Served};
use placewright_server::server::{Door, GameServer};
use placewright_store::SqliteDataStore;
use placewright_ticket::{Clock, TicketGate, TicketSigner};
use placewright_transport::{ListenError, Listener, LoopbackNetwork};

use crate::commands::pack;
use crate::commands::stop::Stop;
use crate::launcher::control;

/// The environment variable a data store's URL may be given in instead of
/// `--data-url`, which keeps its password out of the list of processes.
pub const DATA_URL_VAR: &str = "PLACEWRIGHT_DATA_URL";

/// The environment variable the Redis server's URL may be given in instead of
/// `--redis-url`, for the same reason.
pub const REDIS_URL_VAR: &str = "PLACEWRIGHT_REDIS_URL";

/// What the `place` command was asked for.
pub struct Options {
    place: String,
    listen: Option<String>,
    host: Option<String>,
    launched: bool,
    ticket_key: Option<TicketKey>,
    game: GameId,
    place_id: PlaceId,
    server: ServerId,
    save: Option<String>,
    data_url: Option<String>,
    redis_url: Option<String>,
    server_scripts: Vec<String>,
    steps: Option<u64>,
    seconds: Option<f64>,
}

/// Turns the `place` command's arguments into options.
pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut place = None;
    let mut listen = None;
    let mut host = None;
    let mut launched = false;
    let mut ticket_key = None;
    let mut game = 0;
    let mut place_id = 0;
    let mut server = 0;
    let mut save = None;
    let mut data_url = None;
    let mut redis_url = None;
    let mut server_scripts = Vec::new();
    let mut steps = None;
    let mut seconds = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |what: &str| {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("`{arg}` needs {what}"))
        };
        match arg.as_str() {
            "--listen" => listen = Some(value("an address")?),
            "--host" => host = Some(value("a host")?),
            "--launched" => launched = true,
            "--ticket-key" => ticket_key = Some(parse_key(&value("a key")?)?),
            "--game-id" => game = number(arg, &value("a number")?)?,
            "--place-id" => place_id = number(arg, &value("a number")?)?,
            "--server-id" => server = number(arg, &value("a number")?)?,
            "--save" => save = Some(value("a folder")?),
            "--data-url" => data_url = Some(value("a URL")?),
            "--redis-url" => redis_url = Some(value("a URL")?),
            "--server-script" => server_scripts.push(value("a file")?),
            "--steps" => {
                let n: u64 = number(arg, &value("a number")?)?;
                if n == 0 {
                    return Err("`--steps` needs at least one step".to_owned());
                }
                steps = Some(n);
            }
            "--seconds" => {
                let text = value("a number")?;
                let s: f64 = text
                    .parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.0)
                    .ok_or_else(|| format!("`--seconds` needs a number above 0, not `{text}`"))?;
                seconds = Some(s);
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            path if place.is_none() => place = Some(path.to_owned()),
            extra => return Err(format!("unexpected argument `{extra}`")),
        }
    }
    Ok(Options {
        place: place.ok_or("`place` needs a place file or a server pack")?,
        listen,
        host,
        launched,
        ticket_key,
        game: GameId(game),
        place_id: PlaceId(place_id),
        server: ServerId(server),
        save,
        // A URL kept out of the command line, where others on the machine see it.
        data_url: data_url.or_else(|| {
            std::env::var(DATA_URL_VAR)
                .ok()
                .filter(|url| !url.is_empty())
        }),
        redis_url: redis_url.or_else(|| {
            std::env::var(REDIS_URL_VAR)
                .ok()
                .filter(|url| !url.is_empty())
        }),
        server_scripts,
        steps,
        seconds,
    })
}

fn number<T: std::str::FromStr>(flag: &str, text: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("`{flag}` needs a whole number, not `{text}`"))
}

/// A ticket key written as 64 hex digits.
fn parse_key(text: &str) -> Result<TicketKey, String> {
    let wrong = || format!("`--ticket-key` needs 64 hex digits, not `{text}`");
    if text.len() != 64 || !text.is_ascii() {
        return Err(wrong());
    }
    let mut key = [0; 32];
    for (byte, pair) in key.iter_mut().zip(text.as_bytes().chunks(2)) {
        let pair = std::str::from_utf8(pair).map_err(|_| wrong())?;
        *byte = u8::from_str_radix(pair, 16).map_err(|_| wrong())?;
    }
    Ok(TicketKey(key))
}

/// The machine's clock, as tickets read it: milliseconds since the Unix epoch.
fn wall_clock() -> Clock {
    Box::new(unix_ms)
}

/// Where clients connect, and how to hear that it has changed.
struct Listening {
    listener: Box<dyn Listener>,
    /// The address clients connect to now.
    address: String,
    /// Gives the address anew each time it changes: a QUIC listener's with each new
    /// certificate. Nothing for the loopback, whose address never changes.
    moves: Option<Box<dyn FnMut() -> Option<String>>>,
}

/// Listens at `address`, and returns the listener and the address clients connect
/// to. This is where the transport is chosen. A `local:` address is the in-memory
/// loopback, which only this process can reach. An IP address and a port, such as
/// `127.0.0.1:0` for a port the system chooses, is QUIC, which also takes browsers
/// over WebTransport, with a certificate made now whose hash the address carries and
/// a new one every few days; `host`, if given, is the host clients reach it by. A
/// launched server whose address another program holds says so to its launcher.
fn listen(address: &str, host: Option<&str>, launched: bool) -> Result<Listening, String> {
    if address.starts_with("local:") {
        let listener = LoopbackNetwork::new()
            .listen(address)
            .map_err(|error| format!("cannot listen at `{address}`: {error}"))?;
        return Ok(Listening {
            listener: Box::new(listener),
            address: address.to_owned(),
            moves: None,
        });
    }
    if address.parse::<std::net::SocketAddr>().is_err() {
        return Err(format!(
            "cannot listen at `{address}`: give an IP address and a port, such as \
             127.0.0.1:0, or a `local:` name"
        ));
    }
    let identity = ServerIdentity::generate()?;
    let listener =
        QuicListener::bind(address, &identity, QuicConfig::default()).map_err(|error| {
            if launched && matches!(error, ListenError::AddressInUse(_)) {
                println!("{} {address}", control::TAKEN);
            }
            format!("cannot listen at `{address}`: {error}")
        })?;
    let host = host.map_or_else(|| listener.local_addr().ip().to_string(), str::to_owned);
    let reached = listener.address_for(&host);
    let renewals = listener.renewals();
    let port = listener.local_addr().port();
    let moves = move || {
        let certificate = renewals.try_iter().last()?;
        let address = QuicAddress {
            host: host.clone(),
            port,
            certificate,
        };
        Some(address.to_string())
    };
    Ok(Listening {
        listener: Box::new(listener),
        address: reached,
        moves: Some(Box::new(moves)),
    })
}

/// The milliseconds since the Unix epoch, for when a message was sent.
fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// The server's stores: `data`, and the memory store and messaging, which are a
/// Redis server every game server of the game shares, or, without one, hubs of this
/// process's own, which reach this server alone. The URL is never written out.
fn stores(
    game: GameId,
    data: Box<dyn DataStore>,
    redis_url: Option<&str>,
) -> Result<Stores, String> {
    let (messaging, memory): (Box<dyn Messaging>, Box<dyn MemoryStore>) = match redis_url {
        Some(url) => (
            Box::new(RedisMessaging::connect(url, DEFAULT_PREFIX)?),
            Box::new(RedisMemoryStore::connect(url, DEFAULT_PREFIX)?),
        ),
        None => {
            let started = Instant::now();
            let hub =
                InProcessMemoryHub::new(Box::new(move || started.elapsed().as_millis() as u64));
            (
                Box::new(InProcessMessageHub::new().connect()),
                Box::new(hub.connect()),
            )
        }
    };
    Ok(Stores {
        game,
        data,
        messaging,
        memory,
        unix_ms: Box::new(unix_ms),
    })
}

/// Where the game's saved data goes when no folder is given, as the player keeps it.
fn save_folder(place: &str) -> Result<PathBuf, String> {
    let name = Path::new(place).file_stem().unwrap_or_default();
    placewright_store::save_folder(Path::new("PlaceWright").join(name))
        .ok_or_else(|| "there is no folder to save in: give one with `--save`".to_owned())
}

/// Starts the game server and gives it turns until a limit is reached, or for ever.
pub fn run(options: &Options) -> Result<(), String> {
    // Read every file before anything runs, so a bad path fails cleanly.
    let mut scripts = Vec::new();
    for path in &options.server_scripts {
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read `{path}`: {error}"))?;
        scripts.push((path, source));
    }
    let path = &options.place;
    let classes = Rc::new(placewright_classdata::class_db());
    // A server pack gives its start place, and the game's build, which the server
    // says and compares from now on; a place file is for development.
    let model = if pack::is_pack(Path::new(path)) {
        placewright_roles::build::set_game(&pack::build_of(Path::new(path))?)?;
        pack::start_place(Path::new(path), &classes)?
    } else {
        let bytes =
            std::fs::read(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
        placewright_place::load(&bytes, &classes)
            .map_err(|error| format!("cannot load `{path}`: {error}"))?
    };

    let save = match &options.save {
        Some(folder) => PathBuf::from(folder),
        None => save_folder(path)?,
    };
    // A database shared by game servers on many machines, or the save folder's file.
    let data: Box<dyn DataStore> = match &options.data_url {
        Some(url) => Box::new(PostgresDataStore::connect(url).map_err(|error| error.to_string())?),
        None => Box::new(SqliteDataStore::open_in(&save).map_err(|error| error.to_string())?),
    };
    let stores = stores(options.game, data, options.redis_url.as_deref())?;
    // With no key from a coordinator, the server checks tickets against a key whose
    // private half is thrown away, so it admits none.
    let key = match &options.ticket_key {
        Some(key) => *key,
        None => TicketSigner::generate(wall_clock())?.key(),
    };
    let gate = TicketGate::new(
        &key,
        options.game,
        options.place_id,
        options.server,
        wall_clock(),
    )?;
    // A launched server tells its launcher; one run by hand writes the word out.
    let launched = options.launched;
    let door = Door {
        gate,
        notices: Box::new(
            move |notice: &ServerNotice| match control::notice_line(notice) {
                Some(line) if launched => println!("{line}"),
                _ => eprintln!("placewright-server: for the coordinator: {notice:?}"),
            },
        ),
    };
    let address = options
        .listen
        .clone()
        .unwrap_or_else(|| format!("local:{}", options.server));
    let Listening {
        listener,
        address,
        mut moves,
    } = listen(&address, options.host.as_deref(), launched)?;
    let stop = Stop::listen(launched)?;

    let failed = Rc::new(Cell::new(false));
    let sink = {
        let failed = Rc::clone(&failed);
        // A launched server's standard output is its launcher's to read, so what
        // scripts print goes to standard error.
        move |level: OutputLevel, text: &str| match level {
            OutputLevel::Print if launched => eprintln!("{text}"),
            OutputLevel::Print => println!("{text}"),
            OutputLevel::Warn => eprintln!("warning: {text}"),
            OutputLevel::Error => {
                failed.set(true);
                eprintln!("error: {text}");
            }
        }
    };
    let started = Instant::now();
    let clock = move || started.elapsed().as_secs_f64();
    let server = GameServer::start(model, listener, door, stores, sink, clock)?;
    for (name, source) in &scripts {
        if server.run_source(name, source) == Outcome::Failed {
            failed.set(true);
        }
    }
    eprintln!("placewright-server: serving `{path}` at `{address}`");
    if launched {
        println!("{} {address}", control::ADDRESS);
    }

    let mut served = Served { server, started };
    let limit = options.seconds.map(Duration::from_secs_f64);
    host::serve(&mut served, |served| {
        // A new certificate is a new address, which new clients must be given.
        if let Some(moved) = moves.as_mut().and_then(|moves| moves()) {
            eprintln!("placewright-server: now serving `{path}` at `{moved}`");
            if launched {
                println!("{} {moved}", control::ADDRESS);
            }
        }
        let steps = served.server.runtime().step_count();
        stop.asked()
            || options.steps.is_some_and(|most| steps >= most)
            || limit.is_some_and(|limit| served.started.elapsed() >= limit)
    });
    let steps = served.server.runtime().step_count();
    // Dropping the server closes its stores, carrying out what they were asked.
    drop(served);
    eprintln!("placewright-server: stopped after {steps} steps");
    if failed.get() {
        return Err("a script on the server wrote an error".to_owned());
    }
    Ok(())
}
