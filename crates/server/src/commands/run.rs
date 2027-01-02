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

use std::cell::{Cell, RefCell};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::Duration;

mod restart;
mod settings;

use placewright_admin::Panel;
use placewright_http::agent::{self as agent_wire, AgentClient, AgentSecret};
use placewright_http::{trust, CoordinatorUrl, GameKey, GamePublicKey, HttpsClient, KeyPin};
use placewright_identity::{AccountIdentity, Https};
use placewright_login::Desk;
use placewright_native::files::{make_folder, read_text};
use placewright_native::machine;
use placewright_netstore::PostgresUserRecords;
use placewright_payments::{Internet, Till};
use placewright_roles::{
    Coordinator, DataStore, GameId, HostSettings, InProcessCoordinator, InProcessLauncher, Logins,
    PlaceId, ServerAddress, ServerId, ServerNotice, UserRecords, WhenEmpty,
};
use placewright_server::account::{AccountPage, DELETE_ACCOUNT};
use placewright_server::agents::{Agents, Machine};
use placewright_server::erasing::{Elsewhere, Erasing, HostEraser, Opens, Stores};
use placewright_server::hearing::Hearing;
use placewright_server::relays::Relays;
use placewright_server::routes::Host;
use placewright_store::{place_save_folder, SqliteUserRecords};
use placewright_ticket::{wall_clock, TicketSigner};
use placewright_transport::routes::Route;
use placewright_transport::QuicAddress;
use placewright_web::Settings;

use crate::commands::agent::Capacity;
use crate::commands::log::{self, Capture};
use crate::commands::pack::Places;
use crate::commands::panel::Answering;
use crate::commands::panel_data::{self, Sources};
use crate::commands::panel_seen::Seen;
use crate::commands::place::{from_env, read_till, DATA_URL_VAR, PAYMENTS_VAR, REDIS_URL_VAR};
use crate::commands::start::{self, AdminPanel, Serving};
use crate::commands::stop::Stop;
use crate::commands::version::version;
use crate::commands::{flags, pack};
use crate::launcher::child::{self, ChildSetup};
use crate::launcher::ports::{PortPool, PortRange};
use placewright_server::face::{Asked, Face, Files, PRIVACY_POLICY};
use placewright_server::renewing::{self, Renewing};
use restart::{Before, End};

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
            | "--page-origin"
            | "--no-quic-warning"
            | "--login"
            | "--chat"
            | "--google-client"
            | "--google-client-secret"
            | "--google-web-client"
            | "--no-admin-panel"
            | "--admin-listen"
            | "--admin-origin"
            | "--privacy-policy"
            | "--web-root" => self != Command::Agent,
            // The game servers' side.
            "--server-bind"
            | "--server-ports"
            | "--server-host"
            | "--redis-url"
            | "--payments"
            | "--server-script"
            | "--secrets"
            | "--text-filter"
            | "--http-allow-private" => self != Command::Coordinator,
            "--agent-secret" => self != Command::Run,
            "--agent-timeout" => self == Command::Coordinator,
            "--coordinator" | "--max-servers" | "--locked-down" => self == Command::Agent,
            // A coordinator's admin panel reads it.
            "--config" | "--save" | "--game-key" | "--data-url" => true,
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

/// The environment variable Google's client secret may be given in instead of
/// `--google-client-secret`.
const GOOGLE_SECRET_VAR: &str = "PLACEWRIGHT_GOOGLE_CLIENT_SECRET";

/// The flag that `admin-panel = false` stands for.
const NO_ADMIN_PANEL: &str = "--no-admin-panel";

/// Where the admin panel listens unless `--admin-listen` says otherwise: where this
/// machine alone reaches it.
const ADMIN_LISTEN: &str = "127.0.0.1:50443";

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
    /// Whether the host is not to be warned that players do not come over QUIC.
    no_quic_warning: bool,
    allowed_origins: Vec<String>,
    /// Where the browser client's page is, when a proxy or another site serves it.
    page_origins: Vec<String>,
    /// The ways players log in, by name with commas between; without it, the pack's.
    login: Option<String>,
    /// Whether the game has the engine's chat, if not as it was built.
    chat: Option<bool>,
    google_client: Option<String>,
    google_secret: Option<String>,
    google_web_client: Option<String>,
    server_bind: IpAddr,
    server_ports: Option<PortRange>,
    server_host: Option<String>,
    save: Option<String>,
    data_url: Option<String>,
    redis_url: Option<String>,
    /// The file of how players pay.
    payments: Option<String>,
    outside: Settings,
    users_url: Option<String>,
    server_scripts: Vec<String>,
    web_root: Option<String>,
    /// The game's privacy policy, a web page.
    privacy_policy: Option<String>,
    /// Whether the admin panel is never served, whatever password it has.
    no_admin_panel: bool,
    /// Where the admin panel listens, if not at [`ADMIN_LISTEN`].
    admin_listen: Option<SocketAddr>,
    /// The origin the admin panel is opened at, when a proxy serves it.
    admin_origin: Option<String>,
    agent_secret: Option<String>,
    /// How long the coordinator waits to hear from an agent.
    agent_timeout: Duration,
    coordinator: Option<String>,
    max_servers: Option<usize>,
    /// Whether an agent trusts its coordinator by the game key alone.
    locked_down: bool,
    /// The command line these came from, and the config file with it if one was read: what
    /// a restart reads again.
    given: Vec<String>,
    config: Option<ConfigText>,
}

/// A config file and its text.
#[derive(Clone)]
struct ConfigText {
    path: PathBuf,
    text: String,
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
            let text = read_text(&config)?;
            parse_with(command, args, ConfigText { path: config, text })
        }
    }
}

/// The options that a config file's text and the command line give together.
fn parse_with(command: Command, args: &[String], config: ConfigText) -> Result<Options, String> {
    let mut all = config_args(command, &config)?;
    all.extend(args.iter().cloned());
    let options = match parse_flags(command, &all)? {
        Parsed::Done(options) => *options,
        Parsed::NoPlace(_, options) if command == Command::Coordinator => *options,
        Parsed::NoPlace(..) => {
            return Err(format!(
                "`{}` names no pack: add pack = \"server-pack\"",
                config.path.display()
            ))
        }
    };
    Ok(Options {
        given: args.to_vec(),
        config: Some(config),
        ..options
    })
}

/// A config file's text, read as TOML.
pub fn read_config(path: &Path) -> Result<toml_edit::DocumentMut, String> {
    read_as_config(path, &read_text(path)?)
}

fn read_as_config(path: &Path, text: &str) -> Result<toml_edit::DocumentMut, String> {
    let shown = path.display();
    text.parse().map_err(|error: toml_edit::TomlError| {
        format!("`{shown}` is not TOML: {}", error.message())
    })
}

/// The arguments a config file stands for, each path in it read from its folder.
/// A field that is another command's is left out; one that is no command's is an
/// error.
fn config_args(command: Command, config: &ConfigText) -> Result<Vec<String>, String> {
    let path = &config.path;
    let shown = path.display();
    let document = read_as_config(path, &config.text)?;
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
        let flag = match field {
            "admin-panel" => NO_ADMIN_PANEL.to_owned(),
            _ => format!("--{field}"),
        };
        let known = field == "pack" || Command::any_takes(&flag);
        if known && field != "pack" && !command.takes(&flag) {
            continue;
        }
        match field {
            "pack" => args.push(file()?),
            "game-key" | "save" | "certificate" | "private-key" | "web-root" | "privacy-policy"
            | "agent-secret" | "secrets" | "payments" => {
                args.extend([flag, file()?]);
            }
            "listen"
            | "server-bind"
            | "server-ports"
            | "server-host"
            | "coordinator"
            | "data-url"
            | "users-url"
            | "redis-url"
            | "google-client"
            | "google-client-secret"
            | "google-web-client"
            | "admin-listen"
            | "admin-origin" => {
                args.extend([flag, text()?]);
            }
            // A service's address, a file of words, or none.
            "text-filter" => {
                let given = text()?;
                let is_file = !given.contains("://") && given != placewright_web::NO_FILTER;
                args.extend([flag, if is_file { file()? } else { given }]);
            }
            "max-players" | "game-id" | "place-id" | "max-servers" | "agent-timeout" => {
                let n = item.as_integer().ok_or_else(|| wrong("a whole number"))?;
                args.extend([flag, n.to_string()]);
            }
            // On unless it says otherwise, so its flag is the one that turns it off.
            "admin-panel" => {
                if !item.as_bool().ok_or_else(|| wrong("true or false"))? {
                    args.push(NO_ADMIN_PANEL.to_owned());
                }
            }
            "chat" => {
                let chat = item.as_bool().ok_or_else(|| wrong("true or false"))?;
                args.extend([flag, if chat { "on" } else { "off" }.to_owned()]);
            }
            "login" => {
                let ways = texts(item).ok_or_else(|| wrong("a list, such as [\"guest\"]"))?;
                args.extend([flag, ways.join(",")]);
            }
            "allow-origin" | "page-origin" => {
                for origin in texts(item).ok_or_else(|| wrong("an origin, or a list of them"))? {
                    args.extend([flag.clone(), origin]);
                }
            }
            "plain-http"
            | "allow-plain-http-on-network"
            | "keep-empty-servers"
            | "ready-server"
            | "no-quic-warning"
            | "locked-down"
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

/// A field that is one text, or a list of them.
fn texts(item: &toml_edit::Item) -> Option<Vec<String>> {
    match (item.as_str(), item.as_array()) {
        (Some(one), _) => Some(vec![one.to_owned()]),
        (_, Some(list)) => list.iter().map(|o| o.as_str().map(str::to_owned)).collect(),
        _ => None,
    }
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
    let mut no_quic_warning = false;
    let mut locked_down = false;
    let mut allowed_origins = Vec::new();
    let mut page_origins = Vec::new();
    let mut login = None;
    let mut chat = None;
    let mut google_client = None;
    let mut google_secret = None;
    let mut google_web_client = None;
    let mut server_bind = "127.0.0.1".to_owned();
    let mut server_ports = None;
    let mut server_host = None;
    let mut save = None;
    let mut data_url = None;
    let mut redis_url = None;
    let mut payments = None;
    let mut outside = Settings::default();
    let mut users_url = None;
    let mut server_scripts = Vec::new();
    let mut web_root = None;
    let mut privacy_policy = None;
    let mut no_admin_panel = false;
    let mut admin_listen = None;
    let mut admin_origin = None;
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
            "--no-quic-warning" => no_quic_warning = true,
            "--locked-down" => locked_down = true,
            "--allow-origin" => {
                allowed_origins.push(placewright_http::cors::origin(&value("an origin")?)?);
            }
            "--page-origin" => {
                page_origins.push(placewright_http::cors::origin(&value("an origin")?)?);
            }
            "--login" => login = Some(value("ways to log in")?),
            "--chat" => {
                chat = Some(match value("on or off")?.as_str() {
                    "on" => true,
                    "off" => false,
                    other => return Err(format!("`--chat` is on or off, not `{other}`")),
                });
            }
            "--google-client" => google_client = Some(value("a client id")?),
            "--google-client-secret" => google_secret = Some(value("a secret")?),
            "--google-web-client" => google_web_client = Some(value("a client id")?),
            "--server-bind" => server_bind = value("an address")?,
            "--server-ports" => server_ports = Some(PortRange::parse(&value("ports")?)?),
            "--server-host" => server_host = Some(value("a host")?),
            "--save" => save = Some(value("a folder")?),
            "--data-url" => data_url = Some(value("a URL")?),
            "--redis-url" => redis_url = Some(value("a URL")?),
            "--payments" => payments = Some(value("a file")?),
            "--users-url" => users_url = Some(value("a URL")?),
            "--server-script" => server_scripts.push(value("a file")?),
            "--web-root" => web_root = Some(value("a folder")?),
            "--privacy-policy" => privacy_policy = Some(value("a file")?),
            NO_ADMIN_PANEL => no_admin_panel = true,
            "--admin-listen" => {
                let given = value("an address")?;
                admin_listen = Some(given.parse().map_err(|_| {
                    format!("`--admin-listen` needs an IP address and a port, not `{given}`")
                })?);
            }
            "--admin-origin" => {
                admin_origin = Some(placewright_admin::own_origin(&value("an origin")?)?);
            }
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
        no_quic_warning,
        allowed_origins,
        page_origins,
        login,
        chat,
        google_client,
        google_secret: google_secret.or_else(|| from_env(GOOGLE_SECRET_VAR)),
        google_web_client,
        server_bind,
        server_ports,
        server_host,
        save,
        // URLs may come from the environment instead, out of the list of processes.
        data_url: data_url.or_else(|| from_env(DATA_URL_VAR)),
        redis_url: redis_url.or_else(|| from_env(REDIS_URL_VAR)),
        payments: payments.or_else(|| from_env(PAYMENTS_VAR)),
        outside: outside.or_from(from_env),
        users_url: users_url.or_else(|| from_env(USERS_URL_VAR)),
        server_scripts,
        web_root,
        privacy_policy,
        no_admin_panel,
        admin_listen,
        admin_origin,
        agent_secret,
        agent_timeout,
        coordinator,
        max_servers,
        locked_down,
        given: args.to_vec(),
        config: None,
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
        (None, Some(place)) => place_save_folder(&placewright_project::name_of(place.as_ref()))?,
        (None, None) => place_save_folder(options.command.name())?,
    };
    make_folder(&save)?;
    // The servers are given whole paths, whatever folder they start in.
    Ok(std::path::absolute(&save).unwrap_or(save))
}

/// Where the `admin` command finds the admin panel's file.
pub struct AdminFile {
    pub save: PathBuf,
    /// The config file that turns the panel off, if one does.
    pub off_in: Option<PathBuf>,
}

/// Finds it as `run` and `coordinator` find the save folder: `--save`, or the config file,
/// which is `--config` or [`CONFIG_FILE`] beside this executable.
pub fn admin_file(config: Option<&str>, save: Option<&str>) -> Result<AdminFile, String> {
    let config = match config {
        Some(file) => PathBuf::from(file),
        None => std::env::current_exe()
            .map_err(|error| format!("cannot find this program's own file: {error}"))?
            .with_file_name(CONFIG_FILE),
    };
    if !config.is_file() {
        let Some(save) = save else {
            return Err(format!(
                "there is no `{}`, so give the game's save folder with `--save <folder>`, or \
                 its config file with `--config <file>`",
                config.display()
            ));
        };
        return Ok(AdminFile {
            save: PathBuf::from(save),
            off_in: None,
        });
    }
    let named = read_config(&config)?;
    let named = named.get("command").and_then(|item| item.as_str());
    let command = named.and_then(Command::named).unwrap_or(Command::Run);
    if command == Command::Agent {
        return Err(format!(
            "`{}` is an agent's, which has no admin panel: its coordinator's machine has it",
            config.display()
        ));
    }
    let mut args = vec!["--config".to_owned(), config.display().to_string()];
    args.extend(
        save.into_iter()
            .flat_map(|save| ["--save".to_owned(), save.to_owned()]),
    );
    let options = parse(command, &args)?;
    Ok(AdminFile {
        save: save_of(&options)?,
        off_in: options.no_admin_panel.then_some(config),
    })
}

/// What a game sells and has sold, for the `subscriptions` command.
pub struct Sold {
    pub id: GameId,
    pub till: Till,
    pub data: Opens<dyn DataStore>,
    /// Where that data is, in words.
    pub kept_in: String,
}

/// Finds them as `run` or `agent` does, whichever the config file is for. `args` are flags of
/// both, `config` among them.
pub fn sold(config: Option<&str>, args: &[String]) -> Result<Sold, String> {
    let config = match config {
        Some(file) => Some(PathBuf::from(file)),
        None => std::env::current_exe()
            .ok()
            .map(|program| program.with_file_name(CONFIG_FILE)),
    };
    let named = match config.filter(|config| config.is_file()) {
        Some(config) => {
            let document = read_config(&config)?;
            let named = document.get("command").and_then(|item| item.as_str());
            named.and_then(Command::named)
        }
        None => None,
    };
    let options = parse(Command::Run, args)?;
    // Given a place, the config file is not read.
    let command = named.filter(|_| options.config.is_some());
    let options = match command.unwrap_or(Command::Run) {
        Command::Run => options,
        Command::Agent => parse(Command::Agent, args)?,
        Command::Coordinator => {
            return Err(
                "this is the coordinator's machine, which has no payment settings: give this \
                 command on a machine that runs the game's servers"
                    .to_owned(),
            )
        }
    };
    if options.command == Command::Agent && options.data_url.is_none() {
        return Err(
            "the game's servers run on many machines, so they sell subscriptions only with a \
             database that all of them share: give it with `--data-url` or in \
             PLACEWRIGHT_DATA_URL, as the servers have it"
                .to_owned(),
        );
    }
    let Some(payments) = &options.payments else {
        return Err(
            "there are no payment settings to ask the provider with: give the game's \
             payments.toml with `--payments <file>`"
                .to_owned(),
        );
    };
    let place = options.place.as_deref().map(Path::new);
    let save = save_of(&options)?;
    let kept_in = match options.data_url {
        Some(_) => "the game's database".to_owned(),
        None => {
            let file = save.join(placewright_store::FILE_NAME);
            if !file.is_file() {
                return Err(format!(
                    "there is no `{}`, so the game has saved nothing here. Give its save folder \
                     with `--save <folder>`, or its database with `--data-url <url>`",
                    file.display()
                ));
            }
            format!("`{}`", file.display())
        }
    };
    Ok(Sold {
        id: pack::places(place, options.game, options.place_id)?.game,
        till: read_till(payments)?,
        data: panel_data::data(options.data_url, &save),
        kept_in,
    })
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
/// players' identity, as `run` and `coordinator` share them.
struct CoordinatorSide {
    /// The ways players log in.
    ways: String,
    listener: std::net::TcpListener,
    url: String,
    tls: Option<std::sync::Arc<rustls::ServerConfig>>,
    files: Files,
    identity: AccountIdentity,
    places: Places,
    /// What carries the players whom QUIC does not reach.
    relays: Arc<Relays>,
    /// The admin panel, unless it is turned off.
    admin: Option<placewright_admin::Options>,
    /// What happens in the game, for the panel, and how long each player plays.
    seen: Seen,
    /// What is kept of players who are deleted, and where.
    stores: Stores,
    /// Whether the host is not to be warned that players do not come over QUIC, which the
    /// panel may change.
    no_quic_warning: Rc<Cell<bool>>,
}

/// Where the coordinator is to listen.
fn listen_at(options: &Options) -> Result<SocketAddr, String> {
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
    Ok(listen)
}

/// The folder of the browser client's files, if it is one, and the privacy policy, if it is
/// a file.
fn files(options: &Options) -> Result<Files, String> {
    let web_root = options.web_root.as_ref().map(PathBuf::from);
    if let Some(folder) = web_root.as_ref().filter(|folder| !folder.is_dir()) {
        let folder = folder.display();
        return Err(format!("`--web-root` needs a folder, not `{folder}`"));
    }
    let privacy_policy = options.privacy_policy.as_ref().map(PathBuf::from);
    if let Some(file) = privacy_policy.as_ref().filter(|file| !file.is_file()) {
        let file = file.display();
        return Err(format!("`--privacy-policy` needs a file, not `{file}`"));
    }
    Ok(Files {
        web_root,
        privacy_policy,
        account: None,
    })
}

/// The API's side, and a coordinator that knows the game's places and signs tickets
/// with a key made now, with no launcher yet.
fn coordinator_side(
    options: &Options,
    save: &Path,
    before: &mut Before,
    log: Option<&Capture>,
) -> Result<(CoordinatorSide, InProcessCoordinator), String> {
    let listen = listen_at(options)?;
    let tls = if options.plain_http {
        None
    } else if let Some((certificate, key)) = &options.certificate {
        let (chain, key) = trust::read_certificate_files(certificate, key)?;
        Some(trust::server_config(chain, key)?)
    } else {
        let folder = game_key_folder(options, save);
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
    let watched = machine::watch(save);
    coordinator.watch_machine(Box::new(move || watched.last()));
    let path = options.place.as_deref().map(Path::new);
    let places = pack::places(path, options.game, options.place_id)?;
    add_places(&mut coordinator, &places, options.max_players);
    for (place, _) in &places.all {
        if options.keep_empty {
            coordinator.set_when_empty(places.game, *place, WhenEmpty::Keep);
        } else if options.ready_server && *place == places.start {
            coordinator.set_when_empty(places.game, *place, WhenEmpty::KeepOne);
        }
    }
    // Players log in beside the coordinator, their records in the save folder,
    // or in a database shared with coordinators on other machines.
    let records = user_records(options, save)?;
    // A handle of its own, so that no login waits for how long somebody played.
    let seen = Seen::new(user_records(options, save)?);
    let mut files = files(options)?;
    let listener = before
        .listen(listen)
        .map_err(|error| format!("cannot listen on {listen}: {error}"))?;
    let bound = listener
        .local_addr()
        .map_err(|error| format!("cannot listen on {listen}: {error}"))?;
    let scheme = if tls.is_some() { "https" } else { "http" };
    let url = format!("{scheme}://{bound}");
    // The pages a player may come back to from a provider's: ours, by either name of
    // this machine, and those told of.
    let mut pages = [
        options.page_origins.clone(),
        options.allowed_origins.clone(),
    ]
    .concat();
    pages.push(url.clone());
    if bound.ip().is_loopback() {
        pages.push(format!("{scheme}://localhost:{}", bound.port()));
    }
    let logins = logins(options, &places.logins)?;
    if logins.google && logins.google_secret.is_none() {
        eprintln!(
            "warning: Google Login has no `google-client-secret`, which Google asks for when a \
             player logs in from the game's own window"
        );
    }
    files.account = Some(AccountPage {
        game: places.game,
        name: name_of(path, &places),
        logins: logins.told(),
        contact: path.and_then(pack::contact_of),
        menu: path.is_none_or(pack::has_menu),
    });
    let ways = logins.words().join(", ");
    say(format_args!("players log in by: {ways}"));
    if let Some(why) = steam_refuses(options, &logins, &url) {
        eprintln!("warning: {why}");
    }
    let outside = Arc::new(Https::default());
    let relays = Relays::new(pages.clone());
    let identity = AccountIdentity::new(logins, pages, records, wall_clock(), outside);
    let admin = match options.no_admin_panel {
        true => None,
        false => {
            let config = settings::config(options, &places, before.restarted())?;
            Some(placewright_admin::Options {
                log: log.and_then(Capture::log),
                ..admin_panel(options, save, &places, bound, &tls, config)?
            })
        }
    };
    let here = options.data_url.is_some() || options.command == Command::Run;
    let stores = Stores {
        game: places.game,
        people: panel_data::people(options.users_url.clone(), save),
        data: here.then(|| panel_data::data(options.data_url.clone(), save)),
        keys: places.player_keys.clone(),
    };
    let side = CoordinatorSide {
        ways,
        listener,
        url,
        tls,
        files,
        identity,
        places,
        relays,
        admin,
        seen,
        stores,
        no_quic_warning: Rc::new(Cell::new(options.no_quic_warning)),
    };
    Ok((side, coordinator))
}

/// The user records the options name, opened anew.
fn user_records(options: &Options, save: &Path) -> Result<Box<dyn UserRecords>, String> {
    Ok(match &options.users_url {
        Some(url) => Box::new(PostgresUserRecords::connect(url)?),
        None => Box::new(SqliteUserRecords::open_in(save)?),
    })
}

/// Tells the coordinator of the game's places and the most players a server of each takes:
/// `most`, or else what the pack says. Servers that run keep what they were started with.
fn add_places(coordinator: &mut InProcessCoordinator, places: &Places, most: Option<usize>) {
    for (place, packs) in &places.all {
        let most = most.or(*packs).unwrap_or(MAX_PLAYERS);
        coordinator.add_place(places.game, *place, most);
    }
}

/// The folder the game key is kept in.
fn game_key_folder(options: &Options, save: &Path) -> PathBuf {
    options
        .game_key
        .as_ref()
        .map_or(save.to_path_buf(), PathBuf::from)
}

/// How the admin panel is started, for a coordinator at `bound` that serves with `tls`. On
/// an address that other machines reach it serves the coordinator's certificate, or the
/// game key's own where the coordinator leaves HTTPS to a proxy.
fn admin_panel(
    options: &Options,
    save: &Path,
    places: &Places,
    bound: SocketAddr,
    tls: &Option<Arc<rustls::ServerConfig>>,
    config: placewright_admin::Config,
) -> Result<placewright_admin::Options, String> {
    let listen = match options.admin_listen {
        Some(given) => given,
        None => ADMIN_LISTEN
            .parse()
            .map_err(|_| format!("`{ADMIN_LISTEN}` is no address"))?,
    };
    let tls = match tls {
        Some(tls) => Some(Arc::clone(tls)),
        None if listen.ip().is_loopback() => None,
        None => {
            let (key, _) = GameKey::load_or_make(&game_key_folder(options, save))?;
            let (certificate, private) = key.certificate()?;
            Some(trust::server_config(vec![certificate], private)?)
        }
    };
    let pack = options.place.as_deref().map(Path::new);
    // Where players find the game, as its host names it.
    let page = options.page_origins.first();
    let page = page.and_then(|page| page.split_once("://"));
    let address = match (page, &options.server_host) {
        (Some((_, host)), _) => host.to_owned(),
        (None, Some(host)) => format!("{host}:{}", bound.port()),
        (None, None) => bound.to_string(),
    };
    Ok(placewright_admin::Options {
        folder: save.to_path_buf(),
        listen,
        listen_given: options.admin_listen.is_some(),
        origin: options.admin_origin.clone(),
        tls,
        front: placewright_admin::Front {
            name: name_of(pack, places),
            address,
            icon: pack.and_then(pack::icon_of),
        },
        log: None,
        quiet: start::has_banner(),
        config,
        kept: panel_data::kept(Sources {
            game: places.game,
            place: pack,
            save,
            users_url: options.users_url.clone(),
            data_url: options.data_url.clone(),
            servers_save_here: options.command == Command::Run,
        }),
    })
}

/// The game's name: what its pack says, or the place's.
fn name_of(pack: Option<&Path>, places: &Places) -> String {
    let named = pack.and_then(|pack| {
        let place = || Some(placewright_project::name_of(pack)).filter(|name| !name.is_empty());
        pack::game_of(pack).or_else(place)
    });
    named.unwrap_or_else(|| format!("Game {}", places.game))
}

/// Why players could not log in with Steam from the page, with what to change. The page is
/// opened where the options say, or else where the coordinator listens, at `url`.
fn steam_refuses(options: &Options, logins: &Logins, url: &str) -> Option<String> {
    options.web_root.as_ref()?;
    let own = [url.to_owned()];
    let pages = match &options.page_origins[..] {
        [] => &own[..],
        told => told,
    };
    let why = pages.iter().find_map(|page| logins.steam_refuses(page))?;
    Some(format!(
        "{why}: change `listen` and `page-origin` here, and `coordinator` in the client's \
         join.toml"
    ))
}

/// The ways players log in: those the options name, or the `pack`'s, and what Google knows
/// the game by. An error is a choice by which some player could not log in at all.
fn logins(options: &Options, pack: &Logins) -> Result<Logins, String> {
    let mut logins = pack.clone();
    if let Some(ways) = &options.login {
        let words = ways.split(',').map(str::trim);
        logins
            .set_ways(words.filter(|word| !word.is_empty()))
            .map_err(|word| {
                format!(
                    "`login` has `{word}`, which is no way to log in: they are guest, steam, \
                     google and email"
                )
            })?;
    }
    let or_pack = |given: &Option<String>, pack: Option<String>| {
        given.clone().filter(|id| !id.is_empty()).or(pack)
    };
    logins.google_client = or_pack(&options.google_client, logins.google_client);
    logins.google_web_client = or_pack(&options.google_web_client, logins.google_web_client);
    logins.google_secret.clone_from(&options.google_secret);
    if logins.words().is_empty() {
        return Err(
            "players need a way to log in: `login` must name guest, steam, google or email"
                .to_owned(),
        );
    }
    if logins.google && logins.google_client.is_none() {
        return Err(
            "Google Login needs the game's OAuth client id from Google Cloud, of the type \
             Desktop app: give it as `google-client`"
                .to_owned(),
        );
    }
    if options.web_root.is_some() && logins.on_a_page().words().is_empty() {
        return Err(
            "players in a browser would have no way to log in: Google knows a page by a client \
             id of its own. Give it as `google-web-client`, or add another way to `login`"
                .to_owned(),
        );
    }
    Ok(logins)
}

/// The file of how players pay, read once here so that what is wrong in it is said before
/// any player comes; none where they may not. On many machines they may only with a data
/// store that all of them share, as a player may next be on another.
fn payments(options: &Options) -> Result<Option<String>, String> {
    let Some(file) = &options.payments else {
        return Ok(None);
    };
    let shares = options.command == Command::Run || options.data_url.is_some();
    if !shares {
        eprintln!(
            "warning: payments are off: a player may go from this machine to another, so each \
             needs `--data-url`, a database that keeps what players ordered and own"
        );
        return Ok(None);
    }
    let title = read_till(file)?.titles();
    eprintln!("placewright-server: players pay through {title}");
    Ok(Some(file.clone()))
}

/// Says which PlaceWright this is and which build of the game it serves: the first line of each start,
/// once the log is kept, so that the log has it too.
fn say_version() {
    eprintln!("placewright-server: {}", version());
}

/// Writes a line of the start, unless the banner says it.
fn say(line: std::fmt::Arguments) {
    if !start::has_banner() {
        eprintln!("placewright-server: {line}");
    }
}

/// Serves the API, says where, and answers each request until asked to stop or to restart, doing
/// `each_turn` once before the first and after each; then does `stopping` and stops
/// taking requests, letting those under way finish. The API is given back, to be dropped
/// once the game servers have stopped: until then it carries their players.
fn answer_until_stopped(
    options: &Options,
    side: CoordinatorSide,
    agents: Option<std::sync::Arc<Agents>>,
    coordinator: &mut Hearing<InProcessCoordinator>,
    stop: &Stop,
    mut each_turn: impl FnMut(&mut Hearing<InProcessCoordinator>),
    stopping: impl FnOnce(),
) -> Result<(Face, End), String> {
    let CoordinatorSide {
        ways,
        listener,
        url,
        tls,
        files,
        mut identity,
        places,
        relays,
        admin,
        seen,
        stores,
        no_quic_warning,
    } = side;
    let elsewhere = agents.as_ref().map(|agents| {
        let (agents, game) = (Arc::clone(agents), places.game);
        Box::new(move |user| agents.erase(game, user)) as Elsewhere
    });
    // Those of a shared database are erased from here.
    let elsewhere = elsewhere.filter(|_| stores.data.is_none());
    let mut erasing = Erasing::start(stores, elsewhere)?;
    let admin = admin.map(Panel::start).transpose()?.flatten();
    let panel = match &admin {
        _ if options.no_admin_panel => AdminPanel::Off,
        None => AdminPanel::Taken,
        Some(panel) => AdminPanel::At {
            listen: panel.listen(),
            origin: options.admin_origin.clone(),
            is_open: panel.is_open(),
        },
    };
    let mut admin = Answering::new(admin, &places, seen.clone());
    let (ask, asks) = mpsc::channel();
    let (telling, agents_telling) = (Arc::clone(&relays), agents.clone());
    let mut face = Face::serve(
        listener,
        tls,
        ask,
        files.clone(),
        options.allowed_origins.clone(),
        agents,
        Some(relays),
    )?;
    // The one line on standard output: where the coordinator is.
    println!("coordinator {url}");
    let what = options
        .place
        .as_ref()
        .map_or_else(String::new, |place| format!(", for `{place}`"));
    say(format_args!("coordinator at {url}{what}"));
    if let Some(root) = &files.web_root {
        say(format_args!(
            "the browser client's files are served from `{}`",
            root.display()
        ));
    }
    if files.privacy_policy.is_some() {
        say(format_args!(
            "the game's privacy policy is at {url}{PRIVACY_POLICY}"
        ));
    }
    say(format_args!(
        "players delete their accounts in the game's menu, or at {url}{DELETE_ACCOUNT}"
    ));
    for origin in &options.allowed_origins {
        eprintln!("placewright-server: pages from {origin} may use the API");
    }
    start::serving(&Serving {
        url: &url,
        pages: &options.page_origins,
        logins: &ways,
        ports: options.server_ports.map(|range| range.to_string()),
        admin: panel,
    });
    let mut desk = Desk::telling(HostSettings { chat: options.chat });
    each_turn(coordinator);
    while !stop.asked() && !admin.restarts_now() {
        match asks.recv_timeout(POLL_EVERY) {
            Ok(Asked::Client(request, from, answer)) => {
                coordinator.set_from(from);
                // A sign-in is answered on a later turn.
                let answered = desk.take(&mut identity, coordinator, &request, from, answer);
                if let Some((answer, bytes)) = answered {
                    let _ = answer.send(bytes);
                }
            }
            Ok(Asked::Servers(answer)) => {
                coordinator.poll();
                let _ = answer.send(coordinator.servers(places.game));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        for (answer, bytes) in desk.answered(&mut identity) {
            let _ = answer.send(bytes);
        }
        each_turn(coordinator);
        coordinator.poll();
        telling.tell();
        if let Some(agents) = &agents_telling {
            agents.tell();
        }
        erasing.turn(Some(coordinator.inner()));
        admin.answer(coordinator, |coordinator, live| {
            add_places(coordinator, &places, live.max_players);
            no_quic_warning.set(live.no_quic_warning);
        });
    }
    let end = match stop.asked() {
        true => End::Stopped,
        false => End::Restart,
    };
    eprintln!("placewright-server: stopping{}", end.words());
    drop(admin);
    seen.all_ended();
    stopping();
    // No more requests.
    face.stop();
    drop(asks);
    Ok((face, end))
}

/// Where a relay on this machine finds a game server started on it, which listens at
/// `bind`: not by the host players reach it by, which may lead to a proxy or not work
/// from inside the network.
fn local_host(bind: IpAddr) -> String {
    let here = match bind {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        given => given,
    };
    here.to_string()
}

/// Where a relay looks for a game server on an agent's machine: by the host players
/// reach it by, and where the agent itself was seen. One of them is often right, and
/// only the server itself holds the certificate its address names.
fn agent_hosts(address: &ServerAddress, machine: Option<&Machine>) -> Vec<String> {
    let known = QuicAddress::parse(&address.0).map(|address| address.host);
    let seen = machine.map(|machine| machine.seen_at.to_string());
    let mut hosts: Vec<String> = known.into_iter().chain(seen).collect();
    hosts.dedup();
    hosts
}

/// Gives every player a pass for a relay with the address of their game server, found at
/// `hosts` of the server and its address.
fn offer_relays(
    coordinator: &mut InProcessCoordinator,
    relays: &Arc<Relays>,
    hosts: impl Fn(ServerId, &ServerAddress) -> Vec<String> + 'static,
) {
    let relays = Arc::clone(relays);
    coordinator.set_way_in(Box::new(move |record, user| {
        let hosts = hosts(record.server, &record.address);
        relays.offer(
            record.game,
            record.server,
            user.user,
            &record.address,
            &hosts,
        )
    }));
}

/// Has `seen` told of each player who comes and goes. Says which way each came, and warns
/// when hardly any come over QUIC to a machine, unless `no_quic_warning`; `host` is the
/// machine of a game server.
fn watch_routes(
    seen: &Seen,
    no_quic_warning: Rc<Cell<bool>>,
    coordinator: &mut Hearing<InProcessCoordinator>,
    relays: &Arc<Relays>,
    host: impl Fn(ServerId) -> Host + 'static,
) {
    let relays = Arc::clone(relays);
    let left = seen.clone();
    coordinator.on_left(move |_, server, user| left.left(server, user));
    let seen = seen.clone();
    coordinator.on_joined(move |game, server, user, is_said| {
        let (route, by) = match relays.carried(game, server, user) {
            true => (Route::WebSocket, "WebSocket"),
            false => (Route::Quic, "QUIC"),
        };
        if is_said {
            eprintln!("placewright-server: user {user} joined game server {server} over {by}");
        }
        let why = seen.joined(server, &host(server), user, route);
        if let Some(why) = why.filter(|_| !no_quic_warning.get()) {
            eprintln!("warning: {why}");
        }
    });
}

/// What a launcher starts each game server with.
fn child_setup(
    options: &Options,
    place: String,
    save: PathBuf,
    log: Option<&Capture>,
) -> Result<ChildSetup, String> {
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
        payments: payments(options)?,
        outside: options.outside.clone(),
        tap: log.map(Capture::tap),
    })
}

/// How often it is looked which subscriptions are due.
const RENEWS_EVERY: Duration = Duration::from_secs(60);

/// Looks after the game's subscriptions while this runs, if players can pay for any.
fn renewing(
    setup: &ChildSetup,
    game: GameId,
    data: Opens<dyn DataStore>,
) -> Result<Option<Renewing>, String> {
    match &setup.payments {
        Some(file) => {
            let till = read_till(file)?;
            let open = move || till.renewers(|_| Box::<Internet>::default());
            renewing::start(open, RENEWS_EVERY, game, data)
        }
        None => Ok(None),
    }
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
        say(format_args!("game servers listen on UDP ports {range}"));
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
    let starts = |start| child::starter(setup.clone(), bind, pool.clone(), tell.clone(), start);
    InProcessLauncher::new(starts(child::start)).with_begin(starts(child::begin))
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

/// Runs the command the options are for until asked to stop. A coordinator whose panel asks
/// for it stops as that does and starts again, here in the same process.
pub fn start(options: Options) -> Result<(), String> {
    match options.command {
        Command::Run => restart::until_stopped(options, run),
        Command::Coordinator => restart::until_stopped(options, coordinator),
        Command::Agent => agent(&options),
    }
}

/// Runs the coordinator and its launcher until asked to stop or to restart.
fn run(options: &Options, before: &mut Before) -> Result<End, String> {
    let place = take_place(options.place.as_deref().unwrap_or_default())?;
    let save = save_of(options)?;
    let log = before.log(options, &save);
    say_version();
    let (side, mut coordinator) = coordinator_side(options, &save, before, log.as_deref())?;
    let places = side.places.clone();
    let stop = Stop::listen(false)?;
    let (tell, notices) = mpsc::channel();
    let data = panel_data::data(options.data_url.clone(), &save);
    let setup = child_setup(options, place, save, log.as_deref())?;
    let _renewing = renewing(&setup, places.game, data)?;
    coordinator.add_launcher(Box::new(child_launcher(options, setup, tell)));
    let relays = Arc::clone(&side.relays);
    let here = local_host(options.server_bind);
    offer_relays(&mut coordinator, &relays, move |_, _| vec![here.clone()]);
    let mut coordinator = Hearing::new(coordinator, notices);
    let host = Host {
        ports: options.server_ports.map(|range| range.to_string()),
        ..Host::default()
    };
    let range = options.server_ports;
    let room = range.map(|range| usize::from(range.last - range.first) + 1);
    side.seen.hosts_here(host.ports.clone(), room);
    let quiet = Rc::clone(&side.no_quic_warning);
    watch_routes(&side.seen, quiet, &mut coordinator, &relays, move |_| {
        host.clone()
    });
    let mut first = true;
    let ready = |coordinator: &mut Hearing<InProcessCoordinator>| {
        // Started once the API listens; joins asked meanwhile wait on the channel.
        if std::mem::take(&mut first) && options.ready_server {
            make_ready(&places, coordinator.inner());
        }
    };
    let (face, end) =
        answer_until_stopped(options, side, None, &mut coordinator, &stop, ready, || {})?;
    // Every server is asked to stop and waited for.
    drop(coordinator);
    drop(face);
    eprintln!("placewright-server: stopped");
    Ok(end)
}

/// Runs the coordinator alone until asked to stop or to restart: its launchers are the agents that
/// join it, each proving it holds the agents' secret.
fn coordinator(options: &Options, before: &mut Before) -> Result<End, String> {
    if let Some(place) = &options.place {
        take_place(place)?;
    }
    let save = save_of(options)?;
    let log = before.log(options, &save);
    say_version();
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
    let (side, mut coordinator) = coordinator_side(options, &save, before, log.as_deref())?;
    let places = side.places.clone();
    let stop = Stop::listen(false)?;
    let (tell, notices) = mpsc::channel();
    let agents = Agents::new(secret_key, tell, options.agent_timeout);
    if let Some(log) = log.as_deref().and_then(Capture::log) {
        agents.on_written(log::from_agents(log));
    }
    let relays = Arc::clone(&side.relays);
    let on = Arc::clone(&agents);
    offer_relays(&mut coordinator, &relays, move |server, address| {
        agent_hosts(address, on.machine_of(server).as_ref())
    });
    let mut coordinator = Hearing::new(coordinator, notices);
    let on = Arc::clone(&agents);
    let quiet = Rc::clone(&side.no_quic_warning);
    watch_routes(
        &side.seen,
        quiet,
        &mut coordinator,
        &relays,
        move |server| match on.machine_of(server) {
            Some(machine) => Host {
                agent: Some(machine.agent),
                ports: machine.ports,
                name: machine.host,
            },
            None => Host::default(),
        },
    );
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
    let (face, end) = answer_until_stopped(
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
    drop(face);
    eprintln!("placewright-server: stopped");
    Ok(end)
}

/// Runs an agent until asked to stop: it joins the coordinator and starts the game
/// servers it is told to as child processes.
fn agent(options: &Options) -> Result<(), String> {
    host_named(options)?;
    let place = take_place(options.place.as_deref().unwrap_or_default())?;
    let save = save_of(options)?;
    let log = Capture::for_news();
    say_version();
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
    let pack = options.place.as_deref().map(Path::new);
    let packed = pack::places(pack, options.game, options.place_id)?;
    let client = AgentClient::new(match options.locked_down {
        true => HttpsClient::pinned(url, key.map(KeyPin::Key))?,
        false => HttpsClient::new(url, key)?,
    });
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
    let data = panel_data::data(options.data_url.clone(), &save);
    let setup = child_setup(options, place, save.clone(), log.as_ref())?;
    let _renewing = renewing(&setup, packed.game, Arc::clone(&data))?;
    let launcher = child_launcher(options, setup, tell);
    let ports = options
        .server_ports
        .map(|range| usize::from(range.last - range.first) + 1);
    let capacity = Capacity {
        max_servers: options.max_servers.or(ports).unwrap_or(MAX_SERVERS),
        ports: options.server_ports.map(|range| range.to_string()),
        host: options.server_host.clone(),
        eraser: HostEraser::start(data, packed.player_keys)?,
        save,
    };
    let written = log.as_ref().and_then(Capture::news);
    crate::commands::agent::serve(
        Box::new(launcher),
        notices,
        client,
        secret,
        capacity,
        written,
        &stop,
    )?;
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
    fn the_admin_panel_is_on_unless_turned_off_and_an_agent_has_none() {
        let dir =
            std::env::temp_dir().join(format!("placewright-run-admin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join(CONFIG_FILE);
        let read = |command: Command, text: &str, more: &[&str]| {
            std::fs::write(&config, format!("pack = \"pack\"\n{text}")).unwrap();
            let mut args = vec!["--config".to_owned(), config.display().to_string()];
            args.extend(more.iter().map(|arg| (*arg).to_owned()));
            parse(command, &args)
        };
        let on = "admin-panel = true\nadmin-listen = \"127.0.0.1:7\"\n\
                  admin-origin = \"https://play.example.com\"\n";
        for command in [Command::Run, Command::Coordinator] {
            assert!(!read(command, "", &[]).unwrap().no_admin_panel);
            let options = read(command, on, &[]).unwrap();
            assert!(!options.no_admin_panel);
            assert_eq!(options.admin_listen, Some("127.0.0.1:7".parse().unwrap()));
            assert_eq!(
                options.admin_origin.as_deref(),
                Some("https://play.example.com")
            );
            assert!(
                read(command, on, &["--no-admin-panel"])
                    .unwrap()
                    .no_admin_panel
            );
            assert!(
                read(command, "admin-panel = false\n", &[])
                    .unwrap()
                    .no_admin_panel
            );
            assert!(read(command, "admin-panel = \"no\"\n", &[]).is_err());
            assert!(read(command, "admin-listen = \"7\"\n", &[]).is_err());
        }
        assert!(
            read(Command::Agent, on, &[]).is_ok(),
            "a file all may share"
        );
        assert!(read(Command::Agent, "", &["--no-admin-panel"]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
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
             ready-server = true\nallow-origin = [\"https://a.example\"]\n\
             page-origin = \"https://b.example\"\ngoogle-client-secret = \"s\"\n\
             login = [\"steam\", \"google\"]\ngoogle-client = \"id\"\n",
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
        assert_eq!(options.page_origins, ["https://b.example"]);
        assert_eq!(options.google_secret.as_deref(), Some("s"));
        assert_eq!(given("--listen 127.0.0.1:9").unwrap().listen, "127.0.0.1:9");
        let pack = Logins::default();
        let chosen = |more: &str| logins(&given(more).unwrap(), &pack);
        let from_file = chosen("").unwrap();
        assert_eq!(from_file.words(), ["steam", "google"]);
        assert_eq!(from_file.google_client.as_deref(), Some("id"));
        assert_eq!(
            chosen("--login guest,email").unwrap().words(),
            ["guest", "email"]
        );
        std::fs::write(&config, "pack = \"server-pack\"\nlistn = \"x\"\n").unwrap();
        assert!(given("")
            .err()
            .unwrap()
            .contains("`listn` is not a setting"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_page_steam_sends_nobody_back_to_is_warned_of() {
        let warned = |args: &str, url: &str| {
            let args: Vec<_> = args.split(' ').map(str::to_owned).collect();
            let options = parse(Command::Run, &args).unwrap();
            let logins = logins(&options, &Logins::default()).unwrap();
            steam_refuses(&options, &logins, url)
        };
        let here = "http://127.0.0.1:80";
        let page = "pack --web-root web --login guest,steam";
        let why = warned(page, here).unwrap();
        assert!(
            why.contains("port 80") && why.contains("`page-origin`"),
            "{why}"
        );
        let told = format!("{page} --page-origin http://localhost");
        assert!(warned(&told, "http://127.0.0.1:9").is_some());
        // Behind a proxy it is the proxy's address the page is opened at.
        let proxied = format!("{page} --page-origin https://play.example.com");
        assert_eq!(warned(&proxied, here), None);
        assert_eq!(warned(page, "http://127.0.0.1:8080"), None);
        assert_eq!(warned("pack --login steam", here), None);
        assert_eq!(warned("pack --web-root web", here), None);
    }

    #[test]
    fn the_ways_to_log_in_are_the_packs_until_others_are_chosen() {
        let pack = Logins {
            guest: false,
            email: true,
            ..Logins::default()
        };
        let chosen = |args: &str| {
            let args: Vec<_> = args.split(' ').map(str::to_owned).collect();
            logins(&parse(Command::Run, &args).unwrap(), &pack)
        };
        assert_eq!(chosen("pack").unwrap(), pack);
        assert_eq!(chosen("pack --login guest").unwrap().words(), ["guest"]);
        let why = |args: &str| chosen(args).unwrap_err();
        assert!(why("pack --login facebook").contains("`facebook`"));
        assert!(why("pack --login ,").contains("need a way to log in"));
        assert!(why("pack --login google").contains("`google-client`"));
        let page = "pack --web-root web --login google --google-client a";
        assert!(why(page).contains("`google-web-client`"));
        assert!(chosen(&format!("{page} --google-web-client b")).is_ok());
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
        assert_eq!(run.chat, None);
        let text = std::fs::read_to_string(&config).unwrap();
        let text = text.replace("words.txt", "none") + "chat = false\n";
        std::fs::write(&config, text).unwrap();
        let unfiltered = given(Command::Run).unwrap();
        assert_eq!(unfiltered.outside.filter.as_deref(), Some("none"));
        assert_eq!(unfiltered.chat, Some(false));
        let flag = |chat: &str| {
            let args = ["pack", "--chat", chat].map(str::to_owned);
            parse(Command::Run, &args).map(|options| options.chat)
        };
        assert_eq!(flag("on"), Ok(Some(true)));
        assert!(flag("maybe").is_err());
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
