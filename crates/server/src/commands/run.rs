//! The `run`, `coordinator` and `agent` commands. `run` is a coordinator and a launcher
//! in one process, starting each game server as a child process; `coordinator` is the
//! coordinator alone, whose launchers are the agents that join it; `agent` is a
//! launcher alone, on a host machine, that joins a coordinator. This is their startup,
//! the one place each chooses what stands behind each role: an in-process coordinator
//! that hears its servers on a channel, an in-process launcher whose servers are child
//! processes, or agents as launchers; tickets signed with a key made at startup; and
//! the API served over HTTPS from the game key.
//!
//! A coordinator's main thread holds it. The API runs on a thread of its own and hands
//! each request over on a channel; between requests the main thread polls the
//! coordinator, which hears its servers and has its launchers look at them.

use std::cell::RefCell;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use placewright_http::agent::{self as agent_wire, AgentClient, AgentSecret};
use placewright_http::{trust, CoordinatorUrl, GameKey, GamePublicKey, HttpsClient};
use placewright_identity::GuestIdentity;
use placewright_native::files::{make_folder, read_text};
use placewright_netstore::PostgresUserRecords;
use placewright_roles::{
    Coordinator, GameId, InProcessCoordinator, InProcessLauncher, LaunchError, PlaceId,
    RunningServer, ServerNotice, UserRecords, WhenEmpty,
};
use placewright_server::agents::Agents;
use placewright_server::hearing::Hearing;
use placewright_store::{place_save_folder, SqliteUserRecords};
use placewright_ticket::{wall_clock, TicketSigner};
use placewright_web::Settings;

use crate::commands::agent::Capacity;
use crate::commands::pack::Places;
use crate::commands::place::{from_env, DATA_URL_VAR, REDIS_URL_VAR};
use crate::commands::stop::Stop;
use crate::commands::{flags, pack};
use crate::launcher::child::{self, ChildSetup};
use crate::launcher::ports::{self, OnPort, PortPool, PortRange};
use placewright_server::face::{Asked, Face};

/// The most players one server takes unless `--max-players` or the pack says otherwise.
const MAX_PLAYERS: usize = 50;

/// The most game servers an agent runs at once unless `--max-servers` or the size of
/// `--server-ports` says otherwise.
const MAX_SERVERS: usize = 20;

/// How long a coordinator waits to hear from an agent unless `--agent-timeout` says
/// less. An agent stops its own servers after as long without its coordinator.
const AGENT_TIMEOUT: Duration = Duration::from_millis(agent_wire::TIME_LIMIT_MS);

/// The command whose options are read: each takes the flags that apply to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Run,
    Coordinator,
    Agent,
}

impl Command {
    /// The command of that name.
    pub fn named(name: &str) -> Option<Command> {
        [Command::Run, Command::Coordinator, Command::Agent]
            .into_iter()
            .find(|command| command.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Command::Run => "run",
            Command::Coordinator => "coordinator",
            Command::Agent => "agent",
        }
    }

    /// Whether a flag, or the config file's field of the same name, is this
    /// command's.
    fn takes(self, flag: &str) -> bool {
        match flag {
            // The coordinator's side.
            "--listen"
            | "--plain-http"
            | "--allow-plain-http-on-network"
            | "--certificate"
            | "--private-key"
            | "--game-id"
            | "--place-id"
            | "--max-players"
            | "--keep-empty-servers"
            | "--ready-server"
            | "--allow-origin"
            | "--users-url"
            | "--web-root" => self != Command::Agent,
            // The game servers' side.
            "--server-bind"
            | "--server-ports"
            | "--server-host"
            | "--data-url"
            | "--redis-url"
            | "--server-script"
            | "--secrets"
            | "--text-filter"
            | "--http-allow-private" => self != Command::Coordinator,
            "--agent-secret" => self != Command::Run,
            "--agent-timeout" => self == Command::Coordinator,
            "--coordinator" | "--max-servers" => self == Command::Agent,
            "--config" | "--save" | "--game-key" => true,
            _ => false,
        }
    }

    /// Whether a flag is any command's.
    fn any_takes(flag: &str) -> bool {
        [Command::Run, Command::Coordinator, Command::Agent]
            .into_iter()
            .any(|command| command.takes(flag))
    }
}

/// How often the coordinator looks at its servers when nobody asks anything.
const POLL_EVERY: Duration = Duration::from_millis(20);

/// The environment variable the user records' URL may be given in instead of
/// `--users-url`.
const USERS_URL_VAR: &str = "PLACEWRIGHT_USERS_URL";

/// The server output's config file, beside the executable, which `run` reads when
/// it is given no place.
pub const CONFIG_FILE: &str = "server.toml";

/// What the `run` command was asked for.
pub struct Options {
    command: Command,
    /// The place or server pack; the coordinator alone may have none.
    place: Option<String>,
    game_key: Option<String>,
    listen: String,
    plain_http: bool,
    plain_http_on_network: bool,
    certificate: Option<(String, String)>,
    game: Option<GameId>,
    place_id: Option<PlaceId>,
    max_players: Option<usize>,
    keep_empty: bool,
    ready_server: bool,
    allowed_origins: Vec<String>,
    server_bind: IpAddr,
    server_ports: Option<PortRange>,
    server_host: Option<String>,
    save: Option<String>,
    data_url: Option<String>,
    redis_url: Option<String>,
    outside: Settings,
    users_url: Option<String>,
    server_scripts: Vec<String>,
    web_root: Option<String>,
    agent_secret: Option<String>,
    /// How long the coordinator waits to hear from an agent.
    agent_timeout: Duration,
    coordinator: Option<String>,
    max_servers: Option<usize>,
}

/// Turns a command's arguments into options. With no place or server pack among
/// them, the config file gives one and the defaults of the rest: `--config`, or
/// [`CONFIG_FILE`] beside this executable. The coordinator alone needs none.
pub fn parse(command: Command, args: &[String]) -> Result<Options, String> {
    let name = command.name();
    match parse_flags(command, args)? {
        Parsed::Done(options) => Ok(*options),
        Parsed::NoPlace(config, options) => {
            let config = match config {
                Some(file) => PathBuf::from(file),
                None => std::env::current_exe()
                    .map_err(|error| format!("cannot find this program's own file: {error}"))?
                    .with_file_name(CONFIG_FILE),
            };
            if !config.is_file() {
                if command == Command::Coordinator {
                    return Ok(*options);
                }
                return Err(format!(
                    "`{name}` needs a place file, a server pack or a config file, and there \
                     is no `{}`",
                    config.display()
                ));
            }
            let mut all = config_args(command, &config)?;
            all.extend(args.iter().cloned());
            match parse_flags(command, &all)? {
                Parsed::Done(options) => Ok(*options),
                Parsed::NoPlace(_, options) if command == Command::Coordinator => Ok(*options),
                Parsed::NoPlace(..) => Err(format!(
                    "`{}` names no pack: add pack = \"server-pack\"",
                    config.display()
                )),
            }
        }
    }
}

/// A config file's text, read as TOML.
pub fn read_config(path: &Path) -> Result<toml_edit::DocumentMut, String> {
    let shown = path.display();
    read_text(path)?
        .parse()
        .map_err(|error: toml_edit::TomlError| {
            format!("`{shown}` is not TOML: {}", error.message())
        })
}

/// The arguments a config file stands for, each path in it read from its folder.
/// A field that is another command's is left out; one that is no command's is an
/// error.
fn config_args(command: Command, path: &Path) -> Result<Vec<String>, String> {
    let shown = path.display();
    let document = read_config(path)?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let mut args = Vec::new();
    for (field, item) in document.iter() {
        let wrong = |what: &str| format!("`{shown}`: `{field}` must be {what}");
        let text = || {
            item.as_str()
                .map(str::to_owned)
                .ok_or_else(|| wrong("text in quotes"))
        };
        let file = || text().map(|text| folder.join(text).display().to_string());
        let flag = format!("--{field}");
        let known = field == "pack" || Command::any_takes(&flag);
        if known && field != "pack" && !command.takes(&flag) {
            continue;
        }
        match field {
            "pack" => args.push(file()?),
            "game-key" | "save" | "certificate" | "private-key" | "web-root" | "agent-secret"
            | "secrets" => {
                args.extend([flag, file()?]);
            }
            "listen" | "server-bind" | "server-ports" | "server-host" | "coordinator"
            | "data-url" | "users-url" | "redis-url" => {
                args.extend([flag, text()?]);
            }
            // A service's address, or a file of words.
            "text-filter" => {
                let given = text()?;
                let is_url = given.contains("://");
                args.extend([flag, if is_url { given } else { file()? }]);
            }
            "max-players" | "game-id" | "place-id" | "max-servers" | "agent-timeout" => {
                let n = item.as_integer().ok_or_else(|| wrong("a whole number"))?;
                args.extend([flag, n.to_string()]);
            }
            "allow-origin" => {
                // One origin, or a list of them.
                let origins: Option<Vec<String>> = match (item.as_str(), item.as_array()) {
                    (Some(one), _) => Some(vec![one.to_owned()]),
                    (_, Some(list)) => list.iter().map(|o| o.as_str().map(str::to_owned)).collect(),
                    _ => None,
                };
                for origin in origins.ok_or_else(|| wrong("an origin, or a list of them"))? {
                    args.extend([flag.clone(), origin]);
                }
            }
            "plain-http"
            | "allow-plain-http-on-network"
            | "keep-empty-servers"
            | "ready-server"
            | "http-allow-private" => {
                if item.as_bool().ok_or_else(|| wrong("true or false"))? {
                    args.push(flag);
                }
            }
            // What the program does started with no command; see `start`.
            "command" => {}
            other => {
                return Err(format!(
                    "`{shown}`: `{other}` is not a setting of `run`, `coordinator` or \
                     `agent`; check its spelling"
                ))
            }
        }
    }
    Ok(args)
}

/// A command's flags, read; or, with no place among them, the config file named and
/// the options without a place.
enum Parsed {
    Done(Box<Options>),
    NoPlace(Option<String>, Box<Options>),
}

fn parse_flags(command: Command, args: &[String]) -> Result<Parsed, String> {
    let mut place = None;
    let mut config = None;
    let mut game_key = None;
    let mut listen = "127.0.0.1:0".to_owned();
    let mut plain_http = false;
    let mut plain_http_on_network = false;
    let mut certificate = None;
    let mut private_key = None;
    let mut game = None;
    let mut place_id = None;
    let mut max_players = None;
    let mut keep_empty = false;
    let mut ready_server = false;
    let mut allowed_origins = Vec::new();
    let mut server_bind = "127.0.0.1".to_owned();
    let mut server_ports = None;
    let mut server_host = None;
    let mut save = None;
    let mut data_url = None;
    let mut redis_url = None;
    let mut outside = Settings::default();
    let mut users_url = None;
    let mut server_scripts = Vec::new();
    let mut web_root = None;
    let mut agent_secret = None;
    let mut agent_timeout = AGENT_TIMEOUT;
    let mut coordinator = None;
    let mut max_servers = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |what: &str| flags::value(&mut rest, arg, what);
        if arg.starts_with('-') && !command.takes(arg) {
            let whose = if Command::any_takes(arg) {
                format!("`{arg}` is not an option of `{}`", command.name())
            } else {
                format!("unknown option `{arg}`")
            };
            return Err(whose);
        }
        if outside.take(arg, &mut value)? {
            continue;
        }
        match arg.as_str() {
            "--listen" => listen = value("an address")?,
            "--config" => config = Some(value("a file")?),
            "--game-key" => game_key = Some(value("a folder")?),
            "--plain-http" => plain_http = true,
            "--allow-plain-http-on-network" => plain_http_on_network = true,
            "--certificate" => certificate = Some(value("a file")?),
            "--private-key" => private_key = Some(value("a file")?),
            "--game-id" => game = Some(flags::number(arg, &value("a number")?)?),
            "--place-id" => place_id = Some(flags::number(arg, &value("a number")?)?),
            "--max-players" => {
                let most = flags::number(arg, &value("a number")?)?;
                if most == 0 {
                    return Err("`--max-players` needs at least one".to_owned());
                }
                max_players = Some(most);
            }
            "--keep-empty-servers" => keep_empty = true,
            "--ready-server" => ready_server = true,
            "--allow-origin" => {
                allowed_origins.push(placewright_http::cors::origin(&value("an origin")?)?);
            }
            "--server-bind" => server_bind = value("an address")?,
            "--server-ports" => server_ports = Some(PortRange::parse(&value("ports")?)?),
            "--server-host" => server_host = Some(value("a host")?),
            "--save" => save = Some(value("a folder")?),
            "--data-url" => data_url = Some(value("a URL")?),
            "--redis-url" => redis_url = Some(value("a URL")?),
            "--users-url" => users_url = Some(value("a URL")?),
            "--server-script" => server_scripts.push(value("a file")?),
            "--web-root" => web_root = Some(value("a folder")?),
            "--agent-secret" => agent_secret = Some(value("a file")?),
            "--agent-timeout" => {
                let most = AGENT_TIMEOUT.as_secs();
                let seconds: u64 = flags::number(arg, &value("a number")?)?;
                if !(1..=most).contains(&seconds) {
                    return Err(format!("`--agent-timeout` is from 1 to {most} seconds"));
                }
                agent_timeout = Duration::from_secs(seconds);
            }
            "--coordinator" => coordinator = Some(value("an address")?),
            "--max-servers" => {
                let most: usize = flags::number(arg, &value("a number")?)?;
                if most == 0 {
                    return Err("`--max-servers` needs at least one".to_owned());
                }
                max_servers = Some(most);
            }
            other => flags::place(&mut place, other)?,
        }
    }
    let certificate = match (certificate, private_key) {
        (Some(certificate), Some(key)) => Some((certificate, key)),
        (None, None) => None,
        _ => return Err("`--certificate` and `--private-key` go together".to_owned()),
    };
    if plain_http && certificate.is_some() {
        return Err("`--plain-http` serves no certificate".to_owned());
    }
    if plain_http_on_network && !plain_http {
        return Err("`--allow-plain-http-on-network` goes with `--plain-http`".to_owned());
    }
    let server_bind = server_bind
        .parse::<IpAddr>()
        .map_err(|_| format!("`--server-bind` needs an IP address, not `{server_bind}`"))?;
    let options = Box::new(Options {
        command,
        place,
        game_key,
        listen,
        plain_http,
        plain_http_on_network,
        certificate,
        game: game.map(GameId),
        place_id: place_id.map(PlaceId),
        max_players,
        keep_empty,
        ready_server,
        allowed_origins,
        server_bind,
        server_ports,
        server_host,
        save,
        // URLs may come from the environment instead, out of the list of processes.
        data_url: data_url.or_else(|| from_env(DATA_URL_VAR)),
        redis_url: redis_url.or_else(|| from_env(REDIS_URL_VAR)),
        outside: outside.or_from(from_env),
        users_url: users_url.or_else(|| from_env(USERS_URL_VAR)),
        server_scripts,
        web_root,
        agent_secret,
        agent_timeout,
        coordinator,
        max_servers,
    });
    if options.place.is_none() {
        return Ok(Parsed::NoPlace(config, options));
    }
    Ok(Parsed::Done(options))
}

/// The save folder, made, as a whole path: the one given, or where the player keeps
/// the place's.
fn save_of(options: &Options) -> Result<PathBuf, String> {
    let save = match (&options.save, &options.place) {
        (Some(folder), _) => PathBuf::from(folder),
        (None, Some(place)) => place_save_folder(place)?,
        (None, None) => place_save_folder(options.command.name())?,
    };
    make_folder(&save)?;
    // The servers are given whole paths, whatever folder they start in.
    Ok(std::path::absolute(&save).unwrap_or(save))
}

/// Checks the place or pack can be read, and makes a pack's build this process's:
/// it says and compares it from now on, as its game servers do. Returns the place as
/// a whole path.
fn take_place(place: &str) -> Result<String, String> {
    std::fs::metadata(place).map_err(|error| format!("cannot read `{place}`: {error}"))?;
    pack::take_build(Path::new(place))?;
    Ok(std::path::absolute(place).map_or_else(|_| place.to_owned(), |p| p.display().to_string()))
}

/// The coordinator's side of the options: where its API listens and how, and its
/// guests' identity, as `run` and `coordinator` share them.
struct CoordinatorSide {
    listener: std::net::TcpListener,
    url: String,
    tls: Option<std::sync::Arc<rustls::ServerConfig>>,
    web_root: Option<PathBuf>,
    identity: GuestIdentity,
    places: Places,
}

/// The API's side, and a coordinator that knows the game's places and signs tickets
/// with a key made now, with no launcher yet.
fn coordinator_side(
    options: &Options,
    save: &Path,
) -> Result<(CoordinatorSide, InProcessCoordinator), String> {
    let listen: SocketAddr = options.listen.parse().map_err(|_| {
        format!(
            "`--listen` needs an IP address and a port, not `{}`",
            options.listen
        )
    })?;
    // Plain HTTP is for a proxy on this machine, which holds the certificate.
    if options.plain_http && !listen.ip().is_loopback() && !options.plain_http_on_network {
        return Err(format!(
            "plain HTTP is served only on this machine (such as 127.0.0.1), not on `{listen}`: \
             serve HTTPS, or put a proxy on this machine in front, or give \
             `--allow-plain-http-on-network` if the network itself is trusted"
        ));
    }
    let tls = if options.plain_http {
        None
    } else if let Some((certificate, key)) = &options.certificate {
        let (chain, key) = trust::read_certificate_files(certificate, key)?;
        Some(trust::server_config(chain, key)?)
    } else {
        let folder = options
            .game_key
            .as_ref()
            .map_or(save.to_path_buf(), PathBuf::from);
        let (key, made) = GameKey::load_or_make(&folder)?;
        let public = folder.join(placewright_http::PUBLIC_FILE);
        let how = if made { "made" } else { "kept" };
        eprintln!(
            "placewright-server: the game key is {how} in `{}`; clients are given `{}`",
            folder.display(),
            public.display()
        );
        let (certificate, private) = key.certificate()?;
        Some(trust::server_config(vec![certificate], private)?)
    };

    let signer = TicketSigner::generate(wall_clock())?;
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    let path = options.place.as_deref().map(Path::new);
    let places = pack::places(path, options.game, options.place_id)?;
    for (place, most) in &places.all {
        let most = options.max_players.or(*most).unwrap_or(MAX_PLAYERS);
        coordinator.add_place(places.game, *place, most);
        if options.keep_empty {
            coordinator.set_when_empty(places.game, *place, WhenEmpty::Keep);
        } else if options.ready_server && *place == places.start {
            coordinator.set_when_empty(places.game, *place, WhenEmpty::KeepOne);
        }
    }
    // Guests log in beside the coordinator, their records in the save folder,
    // or in a database shared with coordinators on other machines.
    let records: Box<dyn UserRecords> = match &options.users_url {
        Some(url) => Box::new(PostgresUserRecords::connect(url)?),
        None => Box::new(SqliteUserRecords::open_in(save)?),
    };
    let identity = GuestIdentity::new(records, wall_clock());

    let web_root = match &options.web_root {
        Some(folder) if Path::new(folder).is_dir() => Some(PathBuf::from(folder)),
        Some(folder) => return Err(format!("`--web-root` needs a folder, not `{folder}`")),
        None => None,
    };
    let listener = std::net::TcpListener::bind(listen)
        .map_err(|error| format!("cannot listen on {listen}: {error}"))?;
    let bound = listener
        .local_addr()
        .map_err(|error| format!("cannot listen on {listen}: {error}"))?;
    let scheme = if tls.is_some() { "https" } else { "http" };
    let side = CoordinatorSide {
        listener,
        url: format!("{scheme}://{bound}"),
        tls,
        web_root,
        identity,
        places,
    };
    Ok((side, coordinator))
}

/// Serves the API, says where, and answers each request until asked to stop, doing
/// `each_turn` once before the first and after each; then does `stopping` and stops
/// taking requests, letting those under way finish.
fn answer_until_stopped<C: Coordinator>(
    options: &Options,
    side: CoordinatorSide,
    agents: Option<std::sync::Arc<Agents>>,
    coordinator: &mut Hearing<C>,
    stop: &Stop,
    mut each_turn: impl FnMut(&mut Hearing<C>),
    stopping: impl FnOnce(),
) -> Result<(), String> {
    let CoordinatorSide {
        listener,
        url,
        tls,
        web_root,
        mut identity,
        places,
    } = side;
    let (ask, asks) = mpsc::channel();
    let mut face = Face::serve(
        listener,
        tls,
        ask,
        web_root.clone(),
        options.allowed_origins.clone(),
        agents,
    )?;
    // The one line on standard output: where the coordinator is.
    println!("coordinator {url}");
    let what = options
        .place
        .as_ref()
        .map_or_else(String::new, |place| format!(", for `{place}`"));
    eprintln!("placewright-server: coordinator at {url}{what}");
    if let Some(root) = &web_root {
        eprintln!(
            "placewright-server: the browser client's files are served from `{}`",
            root.display()
        );
    }
    for origin in &options.allowed_origins {
        eprintln!("placewright-server: pages from {origin} may use the API");
    }
    crate::commands::start::serving(&url);
    each_turn(coordinator);
    while !stop.asked() {
        match asks.recv_timeout(POLL_EVERY) {
            Ok(Asked::Client(request, answer)) => {
                let bytes = placewright_login::wire::serve(&mut identity, coordinator, &request);
                let _ = answer.send(bytes);
            }
            Ok(Asked::Servers(answer)) => {
                coordinator.poll();
                let _ = answer.send(coordinator.servers(places.game));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        each_turn(coordinator);
        coordinator.poll();
    }
    eprintln!("placewright-server: stopping");
    stopping();
    // No more requests.
    face.stop();
    drop(asks);
    Ok(())
}

/// What a launcher starts each game server with.
fn child_setup(options: &Options, place: String, save: PathBuf) -> Result<ChildSetup, String> {
    // Read now, so that a file that is wrong is told of before a player waits.
    options.outside.open(|file| read_text(file))?;
    let program = std::env::current_exe()
        .map_err(|error| format!("cannot find this executable to start servers with: {error}"))?;
    Ok(ChildSetup {
        program,
        place,
        save,
        bind: bracketed(options.server_bind),
        host: options.server_host.clone(),
        server_scripts: options.server_scripts.clone(),
        data_url: options.data_url.clone(),
        redis_url: options.redis_url.clone(),
        outside: options.outside.clone(),
    })
}

/// A launcher whose servers are child processes, each given a port of the range if
/// there is one, and whose word for the coordinator goes on `tell`.
fn child_launcher(
    options: &Options,
    setup: ChildSetup,
    tell: mpsc::Sender<ServerNotice>,
) -> InProcessLauncher {
    // With a range each server is given a port of it, and the port is taken back
    // when the server exits; without one the system chooses.
    let pool = options.server_ports.map(|range| {
        eprintln!("placewright-server: game servers listen on UDP ports {range}");
        Rc::new(RefCell::new(PortPool::new(range)))
    });
    // Each game server is a process of its own, so without Redis none shares its
    // memory store or messaging with another.
    if options.redis_url.is_none() {
        eprintln!(
            "warning: no --redis-url: each game server's MessagingService and \
             MemoryStoreService reach that server alone"
        );
    }
    let bind = options.server_bind;
    InProcessLauncher::new(move |spec| {
        let Some(pool) = &pool else {
            let server = child::start(&setup, spec, 0, tell.clone())
                .map_err(|attempt| LaunchError::Failed(attempt.why()))?;
            return Ok(Box::new(server) as Box<dyn RunningServer>);
        };
        let (server, lease) = ports::start_on_a_port(pool, Instant::now, |port| {
            ports::probe(bind, port)?;
            child::start(&setup, spec, port, tell.clone())
        })?;
        Ok(Box::new(OnPort::new(Box::new(server), lease)) as Box<dyn RunningServer>)
    })
}

/// Makes a game server ready for the start place, so that the first player waits for
/// none. Returns `false`, having warned why, if none could be.
fn make_ready(places: &Places, coordinator: &mut InProcessCoordinator) -> bool {
    match coordinator.start_ready(places.game, places.start) {
        Ok(Some(server)) => eprintln!("placewright-server: game server {server} is ready"),
        Ok(None) => {}
        Err(why) => {
            eprintln!("warning: no game server could be made ready: {why}");
            return false;
        }
    }
    true
}

/// Runs the command the options are for until asked to stop.
pub fn start(options: &Options) -> Result<(), String> {
    match options.command {
        Command::Run => run(options),
        Command::Coordinator => coordinator(options),
        Command::Agent => agent(options),
    }
}

/// Runs the coordinator and its launcher until asked to stop.
fn run(options: &Options) -> Result<(), String> {
    let place = take_place(options.place.as_deref().unwrap_or_default())?;
    let save = save_of(options)?;
    let (side, mut coordinator) = coordinator_side(options, &save)?;
    let places = side.places.clone();
    let stop = Stop::listen(false)?;
    let (tell, notices) = mpsc::channel();
    let setup = child_setup(options, place, save)?;
    coordinator.add_launcher(Box::new(child_launcher(options, setup, tell)));
    let mut coordinator = Hearing::new(coordinator, notices);
    let mut first = true;
    let ready = |coordinator: &mut Hearing<InProcessCoordinator>| {
        // Started once the API listens; joins asked meanwhile wait on the channel.
        if std::mem::take(&mut first) && options.ready_server {
            make_ready(&places, coordinator.inner());
        }
    };
    answer_until_stopped(options, side, None, &mut coordinator, &stop, ready, || {})?;
    // Every server is asked to stop and waited for.
    drop(coordinator);
    eprintln!("placewright-server: stopped");
    Ok(())
}

/// Runs the coordinator alone until asked to stop: its launchers are the agents that
/// join it, each proving it holds the agents' secret.
fn coordinator(options: &Options) -> Result<(), String> {
    if let Some(place) = &options.place {
        take_place(place)?;
    }
    let save = save_of(options)?;
    let secret = options
        .agent_secret
        .as_ref()
        .map_or_else(|| save.join(agent_wire::SECRET_FILE), PathBuf::from);
    let (secret_key, made) = AgentSecret::load_or_make(&secret)?;
    let how = if made { "made" } else { "kept" };
    eprintln!(
        "placewright-server: the agents' secret is {how} in `{}`; each agent is given a copy",
        secret.display()
    );
    let (side, coordinator) = coordinator_side(options, &save)?;
    let places = side.places.clone();
    let stop = Stop::listen(false)?;
    let (tell, notices) = mpsc::channel();
    let agents = Agents::new(secret_key, tell, options.agent_timeout);
    let mut coordinator = Hearing::new(coordinator, notices);
    // Whether a server is still to be made ready, once a machine can host it.
    let mut to_ready = options.ready_server;
    let each_turn = |coordinator: &mut Hearing<InProcessCoordinator>| {
        let joined = agents.joined();
        let came = !joined.is_empty();
        for launcher in joined {
            coordinator.inner().add_launcher(launcher);
        }
        if came && to_ready {
            to_ready = !make_ready(&places, coordinator.inner());
        }
    };
    let held = Arc::clone(&agents);
    answer_until_stopped(
        options,
        side,
        Some(Arc::clone(&agents)),
        &mut coordinator,
        &stop,
        each_turn,
        // Each agent hears at once that it is no longer known, and stops its servers.
        move || held.forget_all(),
    )?;
    drop(coordinator);
    eprintln!("placewright-server: stopped");
    Ok(())
}

/// Runs an agent until asked to stop: it joins the coordinator and starts the game
/// servers it is told to as child processes.
fn agent(options: &Options) -> Result<(), String> {
    host_named(options)?;
    let place = take_place(options.place.as_deref().unwrap_or_default())?;
    let save = save_of(options)?;
    let address = options.coordinator.as_ref().ok_or_else(|| {
        "`agent` needs the coordinator's address: `--coordinator https://<host>:<port>`".to_owned()
    })?;
    let url = CoordinatorUrl::parse(address)?;
    // The game key's public half: its folder, its file or its hex.
    let key = match &options.game_key {
        Some(given) if Path::new(given).is_dir() => {
            let file = Path::new(given).join(placewright_http::PUBLIC_FILE);
            Some(GamePublicKey::from_argument(&file.display().to_string())?)
        }
        Some(given) => Some(GamePublicKey::from_argument(given)?),
        None => None,
    };
    let client = AgentClient::new(HttpsClient::new(url, key)?);
    let secret = options.agent_secret.as_ref().ok_or_else(|| {
        format!(
            "`agent` needs the agents' secret: `--agent-secret <file>`, a copy of `{}` in \
             the coordinator's save folder",
            agent_wire::SECRET_FILE
        )
    })?;
    let secret = AgentSecret::read(Path::new(secret))?;
    let stop = Stop::listen(false)?;
    let (tell, notices) = mpsc::channel();
    let setup = child_setup(options, place, save)?;
    let launcher = child_launcher(options, setup, tell);
    let ports = options
        .server_ports
        .map(|range| usize::from(range.last - range.first) + 1);
    let capacity = Capacity {
        max_servers: options.max_servers.or(ports).unwrap_or(MAX_SERVERS),
        ports: options.server_ports.map(|range| range.to_string()),
        host: options.server_host.clone(),
    };
    crate::commands::agent::serve(Box::new(launcher), notices, client, secret, capacity, &stop)?;
    eprintln!("placewright-server: stopped");
    Ok(())
}

/// An agent's game servers bound to every interface must be given the host players
/// reach the machine by: the bound address in theirs would reach nobody, and each
/// host machine has a host of its own, which its config is left to be filled in with.
fn host_named(options: &Options) -> Result<(), String> {
    if options.server_bind.is_unspecified() && options.server_host.is_none() {
        return Err(format!(
            "the game servers listen on every interface (`--server-bind {}`), so `agent` \
             needs the host or address players reach this machine by: give `--server-host \
             <host>`, or server-host in server.toml",
            options.server_bind
        ));
    }
    Ok(())
}

/// An IP address as it is written before a port.
fn bracketed(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_on_every_interface_needs_the_host_players_reach_it_by() {
        let args = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let every = parse(Command::Agent, &args("pack --server-bind 0.0.0.0")).unwrap();
        let why = host_named(&every).unwrap_err();
        assert!(
            why.contains("needs the host or address players reach"),
            "{why}"
        );
        let named = parse(
            Command::Agent,
            &args("pack --server-bind 0.0.0.0 --server-host play.example.com"),
        )
        .unwrap();
        assert!(host_named(&named).is_ok());
        let here = parse(Command::Agent, &args("pack")).unwrap();
        assert!(host_named(&here).is_ok());
    }

    #[test]
    fn a_config_file_gives_the_flags_and_a_flag_given_replaces_its_field() {
        let dir =
            std::env::temp_dir().join(format!("placewright-run-config-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("server-pack")).unwrap();
        let config = dir.join(CONFIG_FILE);
        std::fs::write(
            &config,
            "pack = \"server-pack\"\ngame-key = \"game-key\"\nlisten = \"0.0.0.0:50000\"\n\
             max-players = 8\nkeep-empty-servers = true\nplain-http = false\n\
             ready-server = true\nallow-origin = [\"https://a.example\"]\n",
        )
        .unwrap();
        let given = |more: &str| {
            let mut all = vec!["--config".to_owned(), config.display().to_string()];
            all.extend(more.split(' ').filter(|a| !a.is_empty()).map(str::to_owned));
            parse(Command::Run, &all)
        };
        let options = given("").unwrap();
        assert_eq!(
            options.place,
            Some(dir.join("server-pack").display().to_string())
        );
        assert_eq!(
            options.game_key,
            Some(dir.join("game-key").display().to_string())
        );
        assert_eq!(options.listen, "0.0.0.0:50000");
        assert_eq!(options.max_players, Some(8));
        assert!(options.keep_empty && !options.plain_http && options.ready_server);
        assert_eq!(options.allowed_origins.len(), 1);
        assert_eq!(given("--listen 127.0.0.1:9").unwrap().listen, "127.0.0.1:9");
        std::fs::write(&config, "pack = \"server-pack\"\nlistn = \"x\"\n").unwrap();
        assert!(given("")
            .err()
            .unwrap()
            .contains("`listn` is not a setting"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_command_takes_its_own_flags_and_fields() {
        let dir =
            std::env::temp_dir().join(format!("placewright-agent-config-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("server-pack")).unwrap();
        let config = dir.join(CONFIG_FILE);
        std::fs::write(
            &config,
            "pack = \"server-pack\"\nlisten = \"0.0.0.0:50000\"\n\
             server-ports = \"50001-50004\"\ncoordinator = \"https://a.example:50000\"\n\
             agent-secret = \"agent-secret\"\nagent-timeout = 4\nmax-servers = 3\nmax-players = 8\n\
             redis-url = \"redis://shared:6379\"\nsecrets = \"secrets.toml\"\n\
             text-filter = \"words.txt\"\nhttp-allow-private = true\n",
        )
        .unwrap();
        let given = |command| {
            parse(
                command,
                &["--config".to_owned(), config.display().to_string()],
            )
        };
        let run = given(Command::Run).unwrap();
        assert_eq!(run.redis_url.as_deref(), Some("redis://shared:6379"));
        let beside = |file: &str| Some(dir.join(file).display().to_string());
        assert_eq!(run.outside.secrets, beside("secrets.toml"));
        assert_eq!(run.outside.filter, beside("words.txt"));
        assert!(run.outside.private);
        assert_eq!(
            (run.listen.as_str(), run.coordinator),
            ("0.0.0.0:50000", None)
        );
        assert!(run.agent_secret.is_none() && run.max_servers.is_none());
        let coordinator = given(Command::Coordinator).unwrap();
        assert_eq!(coordinator.max_players, Some(8));
        assert_eq!(coordinator.agent_timeout, Duration::from_secs(4));
        assert!(coordinator.redis_url.is_none() && coordinator.outside.secrets.is_none());
        assert!(coordinator.server_ports.is_none());
        assert_eq!(
            coordinator.agent_secret,
            Some(dir.join("agent-secret").display().to_string())
        );
        let agent = given(Command::Agent).unwrap();
        assert_eq!(
            agent.coordinator.as_deref(),
            Some("https://a.example:50000")
        );
        assert_eq!(agent.max_servers, Some(3));
        assert_eq!(agent.max_players, None);
        assert_eq!(agent.listen, "127.0.0.1:0");
        // A flag of another command is refused by name; the coordinator needs no place.
        let why = parse(Command::Run, &args("a.rbxl --coordinator https://x")).err();
        assert!(why.unwrap().contains("not an option of `run`"));
        for wrong in ["0", "11", "x"] {
            let given = args(&format!("--agent-timeout {wrong}"));
            assert!(parse(Command::Coordinator, &given).is_err(), "{wrong}");
        }
        let why = parse(Command::Agent, &args("a.rbxl --listen 0.0.0.0:1")).err();
        assert!(why.unwrap().contains("not an option of `agent`"));
        let alone = parse(Command::Coordinator, &args("--config nowhere.toml")).unwrap();
        assert!(alone.place.is_none());
        assert!(parse(Command::Agent, &args("--config nowhere.toml")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn options_that_do_not_go_together_are_refused() {
        assert!(parse(Command::Run, &args("a.rbxl")).is_ok());
        assert!(parse(Command::Run, &args("a.rbxl --certificate c.pem")).is_err());
        assert!(parse(
            Command::Run,
            &args("a.rbxl --plain-http --certificate c --private-key k")
        )
        .is_err());
        assert!(parse(Command::Run, &args("a.rbxl --allow-plain-http-on-network")).is_err());
        assert!(parse(Command::Run, &args("a.rbxl --max-players 0")).is_err());
        assert!(parse(Command::Run, &args("a.rbxl --server-bind somewhere")).is_err());
        assert!(parse(Command::Run, &args("--plain-http --config nowhere.toml")).is_err());
        assert!(parse(Command::Run, &args("a.rbxl --server-ports 50000-50009")).is_ok());
        for wrong in ["x", "0", "0-5", "9-5", "5-", "70000"] {
            let why = parse(
                Command::Run,
                &args(&format!("a.rbxl --server-ports {wrong}")),
            )
            .err();
            assert!(why.unwrap().contains("`--server-ports`"), "{wrong}");
        }
    }
}
