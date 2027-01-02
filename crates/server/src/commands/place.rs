//! The `place` command: one game server for one place, in this process's main
//! thread. This is the server executable's startup, the one place it chooses what
//! stands behind each interface the server calls: the listener, the data store, the
//! memory store and messaging, the ticket check and where the server's word for the
//! coordinator goes.
//!
//! Started by a launcher, with `--launched`, it speaks the [`control`] lines on its
//! standard input and output: it says where it listens and what it has for the
//! coordinator, and stops when asked or when its input ends.

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use placewright_admin::log::clean;
use placewright_native::clock::GameClock;
use placewright_native::{files, loose, machine, stderr};
use placewright_netstore::{PostgresDataStore, RedisMemoryStore, RedisMessaging, DEFAULT_PREFIX};
use placewright_pack::Loader;
use placewright_payments::Till;
use placewright_quic::{QuicAddress, QuicConfig, QuicListener, ServerIdentity};
use placewright_roles::{
    hex, DataStore, GameId, InProcessMemoryHub, InProcessMessageHub, MemoryStore, Messaging,
    PlaceId, ServerId, ServerNotice, TicketIssuer, TicketKey, BUILD_ID,
};
use placewright_script::{terminal_output, OutputLevel, Outside, Stores};
use placewright_server::host::{self, Served};
use placewright_server::hosting::Hosted;
use placewright_server::server::Door;
use placewright_simulation::animations::AnimationFeed;
use placewright_simulation::details::DetailFeed;
use placewright_simulation::models::ModelFeed;
use placewright_simulation::sounds::SoundLengths;
use placewright_simulation::MeshFeed;
use placewright_store::{place_save_folder, SqliteDataStore};
use placewright_ticket::{unix_ms, wall_clock, TicketGate, TicketSigner};
use placewright_transport::{ListenError, Listener, LoopbackNetwork};
use placewright_web::Settings;

use crate::commands::script_errors::ScriptErrors;
use crate::commands::stop::Stop;
use crate::commands::{flags, pack};
use crate::launcher::{control, marked};

/// The environment variable a data store's URL may be given in instead of
/// `--data-url`, which keeps its password out of the list of processes.
pub const DATA_URL_VAR: &str = "PLACEWRIGHT_DATA_URL";

/// The environment variable the Redis server's URL may be given in instead of
/// `--redis-url`, for the same reason.
pub const REDIS_URL_VAR: &str = "PLACEWRIGHT_REDIS_URL";

/// The environment variable the file of how players pay may be given in instead of
/// `--payments`.
pub const PAYMENTS_VAR: &str = "PLACEWRIGHT_PAYMENTS";

/// Reads the file of how players pay.
pub fn read_till(file: &str) -> Result<Till, String> {
    Till::read(&files::read_text(file)?, from_env).map_err(|why| format!("`{file}`: {why}"))
}

/// A URL kept out of the command line, where others on the machine see it.
pub fn from_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// What the `place` command was asked for.
pub struct Options {
    place: String,
    listen: Option<String>,
    host: Option<String>,
    launched: bool,
    /// Whether what scripts write is marked for the launcher: see [`marked`].
    marked: bool,
    ticket_key: Option<TicketKey>,
    max_players: Option<usize>,
    game: Option<GameId>,
    place_id: Option<PlaceId>,
    server: ServerId,
    job: Option<String>,
    private_server: String,
    save: Option<String>,
    data_url: Option<String>,
    redis_url: Option<String>,
    payments: Option<String>,
    outside: Settings,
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
    let mut marks = false;
    let mut ticket_key = None;
    let mut max_players = None;
    let mut game = None;
    let mut place_id = None;
    let mut server = 0;
    let mut job = None;
    let mut private_server = String::new();
    let mut save = None;
    let mut data_url = None;
    let mut redis_url = None;
    let mut payments = None;
    let mut outside = Settings::default();
    let mut server_scripts = Vec::new();
    let mut steps = None;
    let mut seconds = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |what: &str| flags::value(&mut rest, arg, what);
        match arg.as_str() {
            "--listen" => listen = Some(value("an address")?),
            "--host" => host = Some(value("a host")?),
            "--launched" => launched = true,
            marked::FLAG => marks = true,
            "--ticket-key" => {
                let text = value("a key")?;
                let key = hex::decode_array(&text)
                    .ok_or_else(|| format!("`--ticket-key` needs 64 hex digits, not `{text}`"))?;
                ticket_key = Some(TicketKey(key));
            }
            "--max-players" => max_players = Some(flags::number(arg, &value("a number")?)?),
            "--game-id" => game = Some(flags::number(arg, &value("a number")?)?),
            "--place-id" => place_id = Some(flags::number(arg, &value("a number")?)?),
            "--server-id" => server = flags::number(arg, &value("a number")?)?,
            "--job-id" => job = Some(value("an id")?),
            "--private-server-id" => private_server = value("an id")?,
            "--save" => save = Some(value("a folder")?),
            "--data-url" => data_url = Some(value("a URL")?),
            "--redis-url" => redis_url = Some(value("a URL")?),
            "--payments" => payments = Some(value("a file")?),
            "--server-script" => server_scripts.push(value("a file")?),
            "--steps" => {
                let n: u64 = flags::number(arg, &value("a number")?)?;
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
            other if outside.take(other, &mut value)? => {}
            other => flags::place(&mut place, other)?,
        }
    }
    Ok(Options {
        place: place.ok_or("`place` needs a place file or a server pack")?,
        listen,
        host,
        launched,
        marked: marks,
        ticket_key,
        max_players,
        game: game.map(GameId),
        place_id: place_id.map(PlaceId),
        server: ServerId(server),
        job,
        private_server,
        save,
        data_url: data_url.or_else(|| from_env(DATA_URL_VAR)),
        redis_url: redis_url.or_else(|| from_env(REDIS_URL_VAR)),
        payments: payments.or_else(|| from_env(PAYMENTS_VAR)),
        outside: outside.or_from(from_env),
        server_scripts,
        steps,
        seconds,
    })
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
/// launched server whose address another program holds says so to its launcher. It takes
/// the connections of `max_players`, and of a few more.
fn listen(
    address: &str,
    host: Option<&str>,
    launched: bool,
    max_players: Option<usize>,
) -> Result<Listening, String> {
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
    let listener = QuicListener::bind(address, &identity, QuicConfig::for_players(max_players))
        .map_err(|error| {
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

/// The server's stores: `data`, and the memory store and messaging, which are a
/// Redis server every game server of the game shares, or, without one, hubs of this
/// process's own, which reach this server alone, with what `outside` says its scripts may
/// reach besides. The URL is never written out.
fn stores(
    game: GameId,
    data: Box<dyn DataStore>,
    redis_url: Option<&str>,
    outside: &Settings,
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
    let outside = outside.open(|file| files::read_text(file))?;
    Ok(Stores {
        game,
        data,
        messaging,
        memory,
        unix_ms: Box::new(unix_ms),
        outside: Outside {
            web: Some(outside.web),
            secrets: outside.secrets,
            filter: outside.filter,
        },
    })
}

/// Starts the game server and gives it turns until a limit is reached, or for ever.
pub fn run(options: &Options) -> Result<(), String> {
    // Read every file before anything runs, so a bad path fails cleanly.
    let mut scripts = Vec::new();
    for path in &options.server_scripts {
        scripts.push((path.clone(), files::read_text(path)?));
    }
    let till = options.payments.as_deref().map(read_till).transpose()?;
    let path = &options.place;
    let classes = Rc::new(placewright_classdata::class_db());
    // A server pack gives its start place, or the one asked for, and the game's build, which the server
    // says and compares from now on; a place file is for development.
    let packed = pack::take_build(path.as_ref())?;
    let places = pack::places(Some(path.as_ref()), options.game, options.place_id)?;
    let (model, loader): (_, Box<dyn Fn() -> Loader>) = if packed {
        let model = pack::place(path.as_ref(), places.start, &classes)?;
        let folder: &Path = path.as_ref();
        (model, Box::new(move || pack::loader(folder)))
    } else {
        let alone = placewright_project::alone(path.as_ref());
        let opened = alone.open(&classes).map_err(|why| why.to_string())?;
        for warning in &opened.warnings {
            eprintln!("placewright-server: warning: {warning}");
        }
        let mut model = opened.model;
        let unions = loose::mesh_unions(&mut model, &alone.assets);
        for (name, why) in &unions.boxes {
            eprintln!("placewright-server: warning: {name} collides as its box: {why}");
        }
        let around = loose::Around {
            name: alone.name,
            assets: alone.assets,
            game: alone.game,
        };
        let beside = loose::beside(&around, &unions, BUILD_ID)?;
        (model, Box::new(move || beside.loader()))
    };

    let save = match &options.save {
        Some(folder) => PathBuf::from(folder),
        None => place_save_folder(&placewright_project::name_of(path.as_ref()))?,
    };
    // A database shared by game servers on many machines, or the save folder's file.
    let data: Box<dyn DataStore> = match &options.data_url {
        Some(url) => Box::new(PostgresDataStore::connect(url).map_err(|error| error.to_string())?),
        None => Box::new(SqliteDataStore::open_in(&save).map_err(|error| error.to_string())?),
    };
    let stores = stores(
        places.game,
        data,
        options.redis_url.as_deref(),
        &options.outside,
    )?;
    // With no key from a coordinator, the server checks tickets against a key whose
    // private half is thrown away, so it admits none.
    let key = match &options.ticket_key {
        Some(key) => *key,
        None => TicketSigner::generate(wall_clock())?.key(),
    };
    let gate = TicketGate::new(
        &key,
        places.game,
        places.start,
        options.server,
        wall_clock(),
    )?;
    let known = places.all.iter().find(|(id, _)| *id == places.start);
    // A launched server tells its launcher; one run by hand writes the word out.
    let launched = options.launched;
    let (answers, replies) = mpsc::channel();
    let door = Door {
        gate,
        max_players: options.max_players.or(known.and_then(|(_, most)| *most)),
        player_list: places.player_list,
        notices: Box::new(
            move |notice: &ServerNotice| match control::notice_line(notice) {
                Some(line) if launched => println!("{line}"),
                _ => eprintln!("placewright-server: for the coordinator: {notice:?}"),
            },
        ),
        job: options.job.clone().unwrap_or_else(host::new_job_id),
        private_server: options.private_server.clone(),
        // Only a launched server has a coordinator that answers.
        replies: launched.then_some(replies),
    };
    let address = options
        .listen
        .clone()
        .unwrap_or_else(|| format!("local:{}", options.server));
    let Listening {
        listener,
        address,
        mut moves,
    } = listen(
        &address,
        options.host.as_deref(),
        launched,
        options.max_players,
    )?;
    let (order, orders) = mpsc::channel();
    let stop = Stop::listen_with(launched, move |line| {
        // A server that is gone waits for no answer, and does nothing more.
        if let Some(given) = control::parse_order(line).filter(|_| launched) {
            return order.send(given).is_ok();
        }
        let answer = control::parse_answer(line);
        answer.is_some_and(|answer| answers.send(answer).is_ok())
    })?;

    let failed = Rc::new(Cell::new(false));
    let marks = options.marked;
    let errors = Rc::new(RefCell::new(ScriptErrors::default()));
    let sink = {
        let failed = Rc::clone(&failed);
        let output = terminal_output(move || failed.set(true));
        let errors = Rc::clone(&errors);
        // A launched server's standard output is its launcher's to read, so what
        // scripts print goes to standard error.
        let write = move |level: OutputLevel, text: &str| match level {
            level if marks => {
                // A launcher that is gone reads it no more.
                let _ = std::io::stderr().write_all(&marked::line(level, text));
            }
            OutputLevel::Print if launched => eprintln!("{}", text.replace('\n', "\n    ")),
            level if launched => output(level, &text.replace('\n', "\n    ")),
            level => output(level, text),
        };
        move |level: OutputLevel, text: &str| {
            // It may hold what a player typed, or what their client made up.
            let text = clean(text);
            if level != OutputLevel::Error {
                write(level, &text);
            } else if let Some(text) = errors.borrow_mut().may(&text) {
                write(level, text);
            }
        }
    };
    let began = Instant::now();
    let clock = GameClock::default();
    let mut served = Served::start(
        model,
        listener,
        door,
        stores,
        sink,
        &scripts,
        &clock,
        |_| {},
        || failed.set(true),
    )?;
    if let Some(till) = till {
        let cashier = till.open(|_| Box::<placewright_payments::Internet>::default())?;
        served.server.runtime().set_checkout(Box::new(cashier));
    }
    let cuts = placewright_native::work::runner("collision hulls");
    (served.server).set_meshes(MeshFeed::new(loader()).with_runner(cuts));
    served.server.set_animations(AnimationFeed::new(loader()));
    served.server.set_sounds(SoundLengths::new(loader()));
    served.server.set_models(ModelFeed::new(loader()));
    served.server.set_details(DetailFeed::new(loader()));
    eprintln!("placewright-server: serving `{path}` at `{address}`");
    if launched {
        println!("{} {address}", control::ADDRESS);
    }

    if launched {
        let mut processor = machine::OwnProcessor::watch();
        served.server.set_hosted(Hosted {
            orders,
            memory: Box::new(machine::own_memory),
            processor: Box::new(move || processor.look()),
        });
    }
    served.most_steps = options.steps;
    let limit = options.seconds.map(Duration::from_secs_f64);
    host::serve(&mut served, |served| {
        errors.borrow_mut().tell();
        // A new certificate is a new address, which new clients must be given.
        if let Some(moved) = moves.as_mut().and_then(|moves| moves()) {
            eprintln!("placewright-server: now serving `{path}` at `{moved}`");
            if launched {
                println!("{} {moved}", control::ADDRESS);
            }
        }
        // A launcher that is gone asks by its going, and nothing reads what is written to it
        // from then on: that must not keep the server from closing as it should.
        if stop.asked() && marks && std::io::stderr().write_all(marked::NOTHING).is_err() {
            stderr::to_nowhere();
        }
        let steps = served.server.runtime().step_count();
        stop.asked()
            || options.steps.is_some_and(|most| steps >= most)
            || limit.is_some_and(|limit| began.elapsed() >= limit)
    });
    let steps = served.server.runtime().step_count();
    // Dropping the server closes its stores, carrying out what they were asked.
    drop(served);
    eprintln!("placewright-server: stopped after {steps} steps");
    // To its launcher an exit that is no success is a crash, which a script's error is not.
    if failed.get() && !launched {
        return Err("a script on the server wrote an error".to_owned());
    }
    Ok(())
}
