//! The `run` command: a coordinator and a launcher in one process, starting each game
//! server as a child process. This is its startup, the one place it chooses what
//! stands behind each role: an in-process coordinator that hears its servers on a
//! channel, an in-process launcher whose servers are child processes, tickets signed
//! with a key made at startup, and the API served over HTTPS from the game key.
//!
//! The main thread holds the coordinator. The API runs on a thread of its own and
//! hands each request over on a channel; between requests the main thread polls the
//! coordinator, which hears its servers and has its launcher look at them.

use std::cell::RefCell;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use placewright_http::{trust, GameKey};
use placewright_identity::GuestIdentity;
use placewright_netstore::PostgresUserRecords;
use placewright_roles::{
    Coordinator, GameId, InProcessCoordinator, InProcessLauncher, LaunchError, PlaceId,
    RunningServer, UserRecords, WhenEmpty,
};
use placewright_server::hearing::Hearing;
use placewright_store::SqliteUserRecords;
use placewright_ticket::{Clock, TicketSigner};

use crate::child::{self, ChildSetup};
use crate::ports::{self, OnPort, PortPool, PortRange};
use crate::stop::Stop;
use placewright_server::face::{Asked, Face};

/// The most players one server takes unless `--max-players` says otherwise.
const MAX_PLAYERS: usize = 50;

/// How often the coordinator looks at its servers when nobody asks anything.
const POLL_EVERY: Duration = Duration::from_millis(20);

/// The environment variable the user records' URL may be given in instead of
/// `--users-url`.
const USERS_URL_VAR: &str = "PLACEWRIGHT_USERS_URL";

fn from_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The server output's config file, beside the executable, which `run` reads when
/// it is given no place.
pub const CONFIG_FILE: &str = "server.toml";

/// What the `run` command was asked for.
pub struct Options {
    place: String,
    game_key: Option<String>,
    listen: String,
    plain_http: bool,
    plain_http_on_network: bool,
    certificate: Option<(String, String)>,
    game: GameId,
    place_id: PlaceId,
    max_players: usize,
    keep_empty: bool,
    ready_server: bool,
    allowed_origins: Vec<String>,
    server_bind: IpAddr,
    server_ports: Option<PortRange>,
    server_host: Option<String>,
    save: Option<String>,
    data_url: Option<String>,
    users_url: Option<String>,
    server_scripts: Vec<String>,
    web_root: Option<String>,
}

/// Turns the `run` command's arguments into options. With no place or server pack
/// among them, the config file gives one and the defaults of the rest: `--config`,
/// or [`CONFIG_FILE`] beside this executable.
pub fn parse(args: &[String]) -> Result<Options, String> {
    match parse_flags(args)? {
        Parsed::Done(options) => Ok(*options),
        Parsed::NoPlace(config) => {
            let config = match config {
                Some(file) => PathBuf::from(file),
                None => std::env::current_exe()
                    .map_err(|error| format!("cannot find this program's own file: {error}"))?
                    .with_file_name(CONFIG_FILE),
            };
            if !config.is_file() {
                return Err(format!(
                    "`run` needs a place file, a server pack or a config file, and there is no \
                     `{}`",
                    config.display()
                ));
            }
            let mut all = config_args(&config)?;
            all.extend(args.iter().cloned());
            match parse_flags(&all)? {
                Parsed::Done(options) => Ok(*options),
                Parsed::NoPlace(_) => Err(format!(
                    "`{}` names no pack: add pack = \"server-pack\"",
                    config.display()
                )),
            }
        }
    }
}

/// The arguments a config file stands for, each path in it read from its folder.
fn config_args(path: &Path) -> Result<Vec<String>, String> {
    let shown = path.display();
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("cannot read `{shown}`: {error}"))?;
    let document: toml_edit::DocumentMut =
        text.parse().map_err(|error: toml_edit::TomlError| {
            format!("`{shown}` is not TOML: {}", error.message())
        })?;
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
        match field {
            "pack" => args.push(file()?),
            "game-key" | "save" | "certificate" | "private-key" | "web-root" => {
                args.extend([flag, file()?]);
            }
            "listen" | "server-bind" | "server-ports" | "server-host" => {
                args.extend([flag, text()?]);
            }
            "max-players" | "game-id" | "place-id" => {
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
            | "ready-server" => {
                if item.as_bool().ok_or_else(|| wrong("true or false"))? {
                    args.push(flag);
                }
            }
            other => {
                return Err(format!(
                    "`{shown}`: `{other}` is not a setting of `run`; check its spelling"
                ))
            }
        }
    }
    Ok(args)
}

/// The flags of `run`, read; or, with no place among them, the config file named.
enum Parsed {
    Done(Box<Options>),
    NoPlace(Option<String>),
}

fn parse_flags(args: &[String]) -> Result<Parsed, String> {
    let mut place = None;
    let mut config = None;
    let mut game_key = None;
    let mut listen = "127.0.0.1:0".to_owned();
    let mut plain_http = false;
    let mut plain_http_on_network = false;
    let mut certificate = None;
    let mut private_key = None;
    let mut game = 0;
    let mut place_id = 0;
    let mut max_players = MAX_PLAYERS;
    let mut keep_empty = false;
    let mut ready_server = false;
    let mut allowed_origins = Vec::new();
    let mut server_bind = "127.0.0.1".to_owned();
    let mut server_ports = None;
    let mut server_host = None;
    let mut save = None;
    let mut data_url = None;
    let mut users_url = None;
    let mut server_scripts = Vec::new();
    let mut web_root = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |what: &str| {
            rest.next()
                .cloned()
                .ok_or_else(|| format!("`{arg}` needs {what}"))
        };
        match arg.as_str() {
            "--listen" => listen = value("an address")?,
            "--config" => config = Some(value("a file")?),
            "--game-key" => game_key = Some(value("a folder")?),
            "--plain-http" => plain_http = true,
            "--allow-plain-http-on-network" => plain_http_on_network = true,
            "--certificate" => certificate = Some(value("a file")?),
            "--private-key" => private_key = Some(value("a file")?),
            "--game-id" => game = number(arg, &value("a number")?)?,
            "--place-id" => place_id = number(arg, &value("a number")?)?,
            "--max-players" => {
                max_players = number(arg, &value("a number")?)?;
                if max_players == 0 {
                    return Err("`--max-players` needs at least one".to_owned());
                }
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
            "--users-url" => users_url = Some(value("a URL")?),
            "--server-script" => server_scripts.push(value("a file")?),
            "--web-root" => web_root = Some(value("a folder")?),
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            path if place.is_none() => place = Some(path.to_owned()),
            extra => return Err(format!("unexpected argument `{extra}`")),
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
    let Some(place) = place else {
        return Ok(Parsed::NoPlace(config));
    };
    Ok(Parsed::Done(Box::new(Options {
        place,
        game_key,
        listen,
        plain_http,
        plain_http_on_network,
        certificate,
        game: GameId(game),
        place_id: PlaceId(place_id),
        max_players,
        keep_empty,
        ready_server,
        allowed_origins,
        server_bind,
        server_ports,
        server_host,
        save,
        // URLs may come from the environment instead, out of the list of processes.
        data_url: data_url.or_else(|| from_env(crate::place::DATA_URL_VAR)),
        users_url: users_url.or_else(|| from_env(USERS_URL_VAR)),
        server_scripts,
        web_root,
    })))
}

fn number<T: std::str::FromStr>(flag: &str, text: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("`{flag}` needs a whole number, not `{text}`"))
}

/// The machine's clock, as tickets read it: milliseconds since the Unix epoch.
fn wall_clock() -> Clock {
    Box::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64)
    })
}

/// Where the game's saved data and its key go when no folder is given, as the
/// player keeps a place's.
fn save_folder(place: &str) -> Result<PathBuf, String> {
    let name = Path::new(place).file_stem().unwrap_or_default();
    placewright_store::save_folder(Path::new("PlaceWright").join(name))
        .ok_or_else(|| "there is no folder to save in: give one with `--save`".to_owned())
}

/// Runs the coordinator and its launcher until asked to stop.
pub fn run(options: &Options) -> Result<(), String> {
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
    std::fs::metadata(&options.place)
        .map_err(|error| format!("cannot read `{}`: {error}", options.place))?;
    // A server pack gives the game's build, which the coordinator says and compares
    // from now on, as its game servers do.
    if crate::pack::is_pack(Path::new(&options.place)) {
        placewright_roles::build::set_game(&crate::pack::build_of(Path::new(&options.place))?)?;
    }
    let save = match &options.save {
        Some(folder) => PathBuf::from(folder),
        None => save_folder(&options.place)?,
    };
    std::fs::create_dir_all(&save)
        .map_err(|error| format!("cannot make `{}`: {error}", save.display()))?;
    // The servers are given whole paths, whatever folder they start in.
    let save = std::path::absolute(&save).unwrap_or(save);
    let place = std::path::absolute(&options.place)
        .map_or_else(|_| options.place.clone(), |path| path.display().to_string());

    let tls = if options.plain_http {
        None
    } else if let Some((certificate, key)) = &options.certificate {
        let (chain, key) = trust::read_certificate_files(certificate, key)?;
        Some(trust::server_config(chain, key)?)
    } else {
        let folder = options
            .game_key
            .as_ref()
            .map_or(save.clone(), PathBuf::from);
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

    let stop = Stop::listen(false)?;
    let program = std::env::current_exe()
        .map_err(|error| format!("cannot find this executable to start servers with: {error}"))?;
    let save_records = save.clone();
    let setup = ChildSetup {
        program,
        place,
        save,
        bind: bracketed(options.server_bind),
        host: options.server_host.clone(),
        server_scripts: options.server_scripts.clone(),
        data_url: options.data_url.clone(),
    };
    let (tell, notices) = mpsc::channel();
    // With a range each server is given a port of it, and the port is taken back
    // when the server exits; without one the system chooses.
    let pool = options.server_ports.map(|range| {
        eprintln!("placewright-server: game servers listen on UDP ports {range}");
        Rc::new(RefCell::new(PortPool::new(range)))
    });
    let bind = options.server_bind;
    let launcher = InProcessLauncher::new(move |spec| {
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
    });
    let signer = TicketSigner::generate(wall_clock())?;
    let mut coordinator = InProcessCoordinator::new(Box::new(signer));
    coordinator.add_launcher(Box::new(launcher));
    coordinator.add_place(options.game, options.place_id, options.max_players);
    if options.keep_empty {
        coordinator.set_when_empty(options.game, options.place_id, WhenEmpty::Keep);
    } else if options.ready_server {
        coordinator.set_when_empty(options.game, options.place_id, WhenEmpty::KeepOne);
    }
    // Guests log in beside the coordinator, their records in the save folder.
    // or in a database shared with coordinators and agents on other machines.
    let records: Box<dyn UserRecords> = match &options.users_url {
        Some(url) => Box::new(PostgresUserRecords::connect(url)?),
        None => Box::new(SqliteUserRecords::open_in(&save_records)?),
    };
    let mut identity = GuestIdentity::new(records, wall_clock());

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
    let (ask, asks) = mpsc::channel();
    let mut face = Face::serve(
        listener,
        tls.clone(),
        ask,
        web_root.clone(),
        options.allowed_origins.clone(),
    )?;
    let scheme = if tls.is_some() { "https" } else { "http" };
    let url = format!("{scheme}://{bound}");
    // The one line on standard output: where the coordinator is.
    println!("coordinator {url}");
    eprintln!(
        "placewright-server: coordinator at {url}, for `{}`",
        options.place
    );
    if let Some(root) = &web_root {
        eprintln!(
            "placewright-server: the browser client's files are served from `{}`",
            root.display()
        );
    }
    for origin in &options.allowed_origins {
        eprintln!("placewright-server: pages from {origin} may use the API");
    }
    // A server for the start place, started now so the first player waits for none;
    // joins asked meanwhile wait on the channel.
    if options.ready_server {
        match coordinator.start_ready(options.game, options.place_id) {
            Ok(Some(server)) => eprintln!("placewright-server: game server {server} is ready"),
            Ok(None) => {}
            Err(why) => eprintln!("warning: no game server could be made ready: {why}"),
        }
    }
    let mut coordinator = Hearing::new(Box::new(coordinator), notices);

    while !stop.asked() {
        match asks.recv_timeout(POLL_EVERY) {
            Ok(Asked::Client(request, answer)) => {
                let bytes =
                    placewright_login::wire::serve(&mut identity, &mut coordinator, &request);
                let _ = answer.send(bytes);
            }
            Ok(Asked::Servers(answer)) => {
                coordinator.poll();
                let _ = answer.send(coordinator.servers(options.game));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        coordinator.poll();
    }
    eprintln!("placewright-server: stopping");
    // No more requests; then every server is asked to stop and waited for.
    face.stop();
    drop(asks);
    drop(coordinator);
    eprintln!("placewright-server: stopped");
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
            parse(&all)
        };
        let options = given("").unwrap();
        assert_eq!(options.place, dir.join("server-pack").display().to_string());
        assert_eq!(
            options.game_key,
            Some(dir.join("game-key").display().to_string())
        );
        assert_eq!(options.listen, "0.0.0.0:50000");
        assert_eq!(options.max_players, 8);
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

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn options_that_do_not_go_together_are_refused() {
        assert!(parse(&args("a.rbxl")).is_ok());
        assert!(parse(&args("a.rbxl --certificate c.pem")).is_err());
        assert!(parse(&args("a.rbxl --plain-http --certificate c --private-key k")).is_err());
        assert!(parse(&args("a.rbxl --allow-plain-http-on-network")).is_err());
        assert!(parse(&args("a.rbxl --max-players 0")).is_err());
        assert!(parse(&args("a.rbxl --server-bind somewhere")).is_err());
        assert!(parse(&args("--plain-http --config nowhere.toml")).is_err());
        assert!(parse(&args("a.rbxl --server-ports 50000-50009")).is_ok());
        for wrong in ["x", "0", "0-5", "9-5", "5-", "70000"] {
            let why = parse(&args(&format!("a.rbxl --server-ports {wrong}"))).err();
            assert!(why.unwrap().contains("`--server-ports`"), "{wrong}");
        }
    }
}
