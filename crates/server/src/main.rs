//! `placewright-server <command>`: the headless server executable.
//!
//! It takes its role from a command. `place` runs one game server for one place
//! file, with no window and no renderer, until it is stopped or a limit given for
//! checks is reached. `run` is a coordinator and a launcher in one process, which
//! starts each game server as a child process running `place`. `coordinator` is the
//! coordinator alone, and `agent` a launcher alone on a host machine that joins one
//! and starts the game servers it is told to.
//!
//! Arguments are parsed by hand, as the other executables' are.

mod commands;
mod launcher;

use commands::{place, run, start};

use std::process::ExitCode;

const USAGE: &str = "usage: placewright-server <command> [arguments]

commands:
  place <place> [--listen <address>] [--host <host>] [--ticket-key <hex>]
        [--game-id N] [--place-id N] [--server-id N] [--job-id <id>]
        [--private-server-id <id>] [--max-players N] [--save <folder>]
        [--data-url <url>] [--redis-url <url>] [--secrets <file>]
        [--text-filter <url | file>] [--http-allow-private]
        [--server-script <file.luau>]... [--steps N] [--seconds S] [--launched]
                       run one game server for a place file, with no client
                       needed, until stopped (Ctrl+C, or a line `stop` on its
                       input) or a limit is reached
  run [<place>] [--config <file>] [--game-key <folder>] [--listen <ip:port>] [--plain-http [--allow-plain-http-on-network]]
        [--certificate <file.pem> --private-key <file.pem>] [--game-id N]
        [--place-id N] [--max-players N] [--keep-empty-servers] [--ready-server]
        [--allow-origin <origin>]...
        [--server-bind <ip>] [--server-ports <first>-<last>]
        [--server-host <host>] [--save <folder>] [--server-script <file.luau>]...
        [--data-url <url>] [--redis-url <url>] [--users-url <url>]
        [--secrets <file>] [--text-filter <url | file>] [--http-allow-private]
        [--web-root <folder>]
                       a coordinator that clients join, starting a game server
                       process for them, until stopped (Ctrl+C, or a line `stop`
                       on its input)
  coordinator [<place>] [--config <file>] [--agent-secret <file>]
        [--agent-timeout <seconds>]
        [--game-key <folder>] [--listen <ip:port>] [--plain-http
        [--allow-plain-http-on-network]] [--certificate <file.pem> --private-key
        <file.pem>] [--game-id N] [--place-id N] [--max-players N]
        [--keep-empty-servers] [--ready-server] [--allow-origin <origin>]...
        [--save <folder>] [--users-url <url>] [--web-root <folder>]
                       the coordinator alone: clients join it, and their game
                       servers run on the agents that join it, until stopped
                       (Ctrl+C, or a line `stop` on its input)
  agent [<place>] [--config <file>] --coordinator <url> [--game-key <key>]
        --agent-secret <file> [--max-servers N] [--server-bind <ip>]
        [--server-ports <first>-<last>] [--server-host <host>] [--save <folder>]
        [--data-url <url>] [--redis-url <url>] [--secrets <file>]
        [--text-filter <url | file>] [--http-allow-private]
        [--server-script <file.luau>]...
                       join a coordinator from a host machine and start the
                       game servers it asks for as processes, until stopped
  help                 print this text

  With no command, as a double-click starts it: the command server.toml beside it
  names in `command` (run without one), with its settings; without server.toml,
  this text.

place:
  <place>              a place file, .rbxl or .rbxlx, or a server pack's folder,
                       whose start place is served
  --listen <address>   where clients connect: an IP address and a port for QUIC,
                       such as 127.0.0.1:0 for a port the system chooses, or a
                       local: name reachable from this process alone (default
                       local:<server id>)
  --host <host>        the host clients reach this server by, if not the address
                       it listens on
  --ticket-key <hex>   the coordinator's public key for join tickets, 64 hex
                       digits. Without one no ticket is admitted
  --game-id N, --place-id N, --server-id N
                       the ids the coordinator gave this server. A server pack
                       gives its game's id and its start place's; for a place
                       file each is 0 by default
  --job-id <id>, --private-server-id <id>
                       what scripts read as game.JobId (default: one made at
                       random) and, for a reserved server, game.PrivateServerId
  --max-players N      the most players this server takes, which scripts read as
                       Players.MaxPlayers. Without it, what the pack says of the
                       place, or all who hold a ticket
  --save <folder>      keep the game's saved data in this folder instead of the
                       user's own application data folder
  --data-url <url>     keep the game's saved data in a Postgres database shared
                       with other machines, postgres://user:password@host/db,
                       instead of the save folder. PLACEWRIGHT_DATA_URL in the
                       environment does the same and keeps the password out of
                       the list of processes
  --redis-url <url>    reach the game's other servers through this Redis server,
                       redis://[:password@]host:port, for MessagingService and
                       MemoryStoreService. Without one they reach this server
                       alone. PLACEWRIGHT_REDIS_URL in the environment does the
                       same and keeps the password out of the list of processes
  --secrets <file>     a TOML file of what HttpService:GetSecret gives scripts to
                       send: a table for each, with its value and the domain it
                       may be sent to; or PLACEWRIGHT_SECRETS
  --text-filter <url | file>
                       filter what players write through this web service of
                       yours, or by this file of words to hide, one a line; or
                       PLACEWRIGHT_TEXT_FILTER. Without it text is shown as it
                       is written
  --http-allow-private let HttpService reach this machine and its network, and
                       every port, for a service of yours that is not on the
                       internet; or PLACEWRIGHT_HTTP_ALLOW_PRIVATE=1
  --server-script <file>
                       run this script on the server once the place's own
                       scripts have started
  --steps N            stop after N simulation steps, 60 to a second
  --seconds S          stop after S seconds on the machine's clock
  --launched           started by a launcher: say where it listens and what it
                       has for the coordinator on standard output, print to
                       standard error, and stop when its input ends

run:
  <place>              a place file, .rbxl or .rbxlx, or a server pack's folder.
                       Without one, the config file gives it and every setting
                       not given as a flag
  --config <file>      the config file (default: server.toml beside this
                       program), each field a flag below without its --, and
                       pack, the server pack
  --game-key <folder>  where the game key is kept (default: the save folder)
  --listen <ip:port>   where the coordinator serves (default 127.0.0.1:0, a port
                       the system chooses). Its address is the one line written
                       on standard output
  --plain-http         serve plain HTTP, for a proxy on this machine that holds
                       the certificate. Refused on an address other than this
                       machine's unless --allow-plain-http-on-network is given
  --certificate <file>, --private-key <file>
                       serve HTTPS with this certificate chain and key, in PEM,
                       instead of the game key's
  --game-id N, --place-id N
                       the ids of the game and of the place players start in. A
                       server pack gives them; for a place file each is 0 by
                       default
  --max-players N      the most players one server takes, of every place (default:
                       what the pack says of each, or 50)
  --keep-empty-servers keep a server running when its last player leaves
  --ready-server       start a game server for the place at startup, and keep the
                       last one running when it empties, so a player waits for
                       none to start
  --allow-origin <origin>
                       let pages served from this origin, such as
                       https://games.example.com, use the API (repeatable; none
                       by default)
  --server-bind <ip>   the address game servers listen on (default 127.0.0.1)
  --server-ports <first>-<last>
                       the UDP ports game servers listen on, one each, lowest
                       free first (a single port is N). A join when every port
                       is in use is refused. Without it the system chooses
  --server-host <host> the host clients reach game servers by, if not that
  --save <folder>      keep the game's key and saved data in this folder instead
                       of the user's own application data folder
  --data-url <url>     the game servers keep saved data in this Postgres
                       database, handed to them in the environment; or
                       PLACEWRIGHT_DATA_URL
  --redis-url <url>    the game servers share MessagingService and
                       MemoryStoreService through this Redis server, handed to
                       them in the environment; or PLACEWRIGHT_REDIS_URL.
                       Without it each game server reaches only itself
  --users-url <url>    keep guests' user records in this Postgres database,
                       shared with coordinators on other machines, instead of
                       the save folder; or PLACEWRIGHT_USERS_URL
  --secrets <file>, --text-filter <url | file>, --http-allow-private
                       as for place, for every game server, handed to them in
                       the environment
  --server-script <file>
                       run this script on every game server

coordinator:
  <place>              a place file or a server pack's folder, for the game's
                       build; the config file is read without one if there is
                       one, and none is needed
  --agent-secret <file>
                       the agents' secret, made there if there is none (default:
                       agent-secret in the save folder). Each agent is given a
                       copy; it is never sent over the network
  --agent-timeout <seconds>
                       drop an agent, and its game servers, not heard from in
                       this long, from 1 to 10 (default: 10)

agent:
  <place>              the place file or server pack its game servers serve.
                       Without one, the config file gives it and every setting
                       not given as a flag
  --coordinator <url>  the coordinator's address, https://<host>:<port>
  --game-key <key>     the game key's public half: its folder, its file or its
                       hex. The coordinator is trusted only if it holds it
  --agent-secret <file>
                       a copy of the coordinator's agents' secret
  --max-servers N      the most game servers it runs at once (default: the
                       number of --server-ports, or 20)
  --server-bind, --server-ports, --server-host, --save, --data-url,
  --redis-url, --secrets, --text-filter, --http-allow-private, --server-script
                       as for run, for the game servers it starts";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        // Double-clicked, or run with nothing: what server.toml beside it says.
        return start::start(USAGE);
    };
    let misused = |error: String| {
        eprintln!("placewright-server: {error}\n\n{USAGE}");
        ExitCode::from(2)
    };
    let result = match command.as_str() {
        "place" => match place::parse(rest) {
            Ok(options) => place::run(&options),
            Err(error) => return misused(error),
        },
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        "--version" | "-V" => {
            println!(
                "placewright-server {}, build {}",
                env!("CARGO_PKG_VERSION"),
                placewright_roles::BUILD_ID
            );
            Ok(())
        }
        other => match run::Command::named(other).map(|command| run::parse(command, rest)) {
            Some(Ok(options)) => run::start(&options),
            Some(Err(error)) => return misused(error),
            None => return misused(format!("unknown command `{other}`")),
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("placewright-server: {error}");
            ExitCode::from(1)
        }
    }
}
