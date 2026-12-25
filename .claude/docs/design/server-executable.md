# The server executable and `run`

Part of the [headless core design](../core-design.md): the headless `placewright-server` and its `run` command.

## The server executable

`placewright-server <command>` is the headless build: the `placewright-server` crate's binary, which links no renderer and no window and builds for Linux and Windows. It takes its role from a command, as the [output modes](../project-overview.md#output-modes) list them; `place`, `run`, `coordinator` and `agent` are built.

`placewright-server place <place | server pack> [--listen <address>] [--host <host>] [--ticket-key <hex>] [--game-id N] [--place-id N] [--server-id N] [--job-id <id>] [--private-server-id <id>] [--max-players N] [--save <folder>] [--data-url <url>] [--redis-url <url>] [--secrets <file>] [--text-filter <url or file>] [--http-allow-private] [--server-script <file.luau>]... [--steps N] [--seconds S] [--launched]` runs one game server in the main thread. `crates/server/src/commands/place.rs` is its startup and the one place it chooses implementations. It reads the place file into a tree, or, given a server pack's folder (one holding `index`), the place `--place-id` names, or its start place, checked as any pack is, after making the pack's build the one it compares ([the build id](../packager.md#the-build-id)); opens a `SqliteDataStore` in the save folder, or a [`PostgresDataStore`](data-store.md#the-postgres-store) with `--data-url` or `PLACEWRIGHT_DATA_URL`; connects a `RedisMessaging` and a `RedisMemoryStore` with `--redis-url` or `PLACEWRIGHT_REDIS_URL`, or else makes in-process hubs of its own, which reach this server alone; hands the three to the server as its [stores](store-services.md); makes a `TicketGate`, starts the `GameServer`, runs the `--server-script` files, and then gives it turns with `host::serve` as the player's server thread does, with no client needed.

- `--listen` is where clients connect, by default `local:` and the server id. `listen` in `place.rs` is the seam where the transport is chosen: a `local:` address is a loopback network of the process's own, which nothing outside it reaches; an IP address and a port, such as `127.0.0.1:0` for a port the system chooses, is a `QuicListener` with a [certificate made now](quic-and-webtransport.md#certificates-and-addresses), and the address clients are given is `quic://` with its hash. `--host` names the host clients reach it by, for a server bound to every interface (`address_for`).
- `--ticket-key` is the coordinator's public key for tickets, as 64 hex digits. With none the server checks against a key it makes and throws the private half of away, so it admits nobody.
- `--game-id`, `--place-id` and `--server-id` are the ids the coordinator gave the server, 0 by default, or a server pack's own; an id the pack does not hold is an error. A ticket for others is refused. `--job-id` is what scripts read as `game.JobId`, one made up by default, and `--private-server-id` marks a [reserved server](teleports.md#which-server).
- `--max-players` is what scripts read as `Players.MaxPlayers`, and the server refuses one more. With none it takes whoever holds a ticket.
- `--save` is the folder of the game's SQLite file; by default the player's, `PlaceWright/<place file name>` in the user's application data.
- A server's word for the coordinator, `ServerNotice`, is written to standard error when it was started by hand.
- It runs until it is asked to stop, or once `--steps` steps have run or `--seconds` have passed on the machine's clock. It says on standard error where it serves and how many steps ran. `print` goes to standard output, warnings and errors to standard error, and the command fails if anything was written as an error.
- **Stopping.** Ctrl+C (on Unix also the signals that ask a process to end, through `ctrlc`) or a line `stop` on standard input asks it to stop; it finishes its turn, runs what the game [bound to its close](instance-tree.md#the-end-of-a-game) for up to 30 seconds, and dropping the server closes its stores; the data store carries out every write already asked for. Standard input that ends asks nothing, so a server run with no input runs on.
- **Launched.** With `--launched` it is a launcher's child and speaks the [control lines](#the-launchers-control-lines): it writes where it listens and each `ServerNotice` on standard output, sends what scripts print to standard error instead, and stops too when its standard input ends, so a launcher that dies takes its servers with it.

**Proposed:** the flags, and a pack's start place as the place served. `--redis-url`, `PLACEWRIGHT_REDIS_URL`, and hubs of the server's own process without them.

## The `run` command

`placewright-server run [<place | server pack>] [--config <file>] [--game-key <folder>] [--listen <ip:port>] [--plain-http [--allow-plain-http-on-network]] [--certificate <file> --private-key <file>] [--game-id N] [--place-id N] [--max-players N] [--keep-empty-servers] [--ready-server] [--allow-origin <origin>]... [--server-bind <ip>] [--server-ports <first>-<last>] [--server-host <host>] [--save <folder>] [--data-url <url>] [--redis-url <url>] [--users-url <url>] [--secrets <file>] [--text-filter <url or file>] [--http-allow-private] [--server-script <file.luau>]... [--web-root <folder>]` is a coordinator and a launcher in one process, which starts each game server as a child process. `crates/server/src/commands/run.rs` is its startup and the one place it chooses implementations:

- An `InProcessCoordinator` that knows the place, or every place of a pack with the most players each takes, 50 for a place file; `--max-players` overrides them all. It has `WhenEmpty::Keep` with `--keep-empty-servers`, signing tickets with a `TicketSigner` made at startup, wrapped in `Hearing` so it hears its servers' notices.
- **A server kept ready**, with `--ready-server`: once the API listens, `InProcessCoordinator::start_ready` starts a game server for the place, the start place of a game of several, with no players, so the first player is given it and waits for none to start; joins asked meanwhile wait on the channel. The place's servers are then `WhenEmpty::KeepOne`: a server that empties stops unless it is the place's last that takes players, which is kept ready for the next. A ready server that exits is not started again; the next join starts one, as without the flag. `--keep-empty-servers`, which keeps every server, wins over it. **Proposed:** the flag, keeping one, and not starting one again.
- With `--allow-origin`, pages from those origins may use the API; see [pages from another origin](http-api.md#pages-from-another-origin).
- A `GuestIdentity` beside it, its records a `SqliteUserRecords` in the save folder, `users.sqlite`, or a `PostgresUserRecords` with `--users-url` or `PLACEWRIGHT_USERS_URL`. A `--data-url` is handed to each game server it starts in `PLACEWRIGHT_DATA_URL`, and a `--redis-url` in `PLACEWRIGHT_REDIS_URL`, never on a command line. Without `--redis-url` it warns at startup that each game server's `MessagingService` and `MemoryStoreService` reach that server alone, since each is a process of its own.
- An `InProcessLauncher` whose `RunningServer` is a `child::ChildServer`: this same executable started as `place <place> --launched --listen <server-bind>:<port> --ticket-key <hex> --game-id --place-id --server-id --job-id [--private-server-id] --max-players --save <folder>`, with `--host` from `--server-host` and the `--server-script` files. It reads the server's standard output on a thread of its own and waits up to 60 seconds for its address; the server's standard error is the coordinator's. `exited` is the child's exit status: success is `Ok`, anything else, a kill among them, `Err`, which the launcher reports as `Exit::Failed`. Dropping it asks the server to stop and waits up to 40 seconds, the 30 its scripts have for [what they bound to its end](client-and-server.md) and 10 more, then kills it.
- The port is 0, for one the system chooses, unless `--server-ports` gives a range, which is how the machine's firewall can be opened for the game servers. Then `ports::PortPool`, plain data, holds which ports of the range are given to a live server and which were found held by another program. `ports::start_on_a_port` gives a new server the lowest free port: it first binds a UDP socket there and closes it (`probe`); a port that is in use or refused is set aside and the next tried, as is one a child reports `taken`. A port set aside is tried after every other for 60 seconds, and still tried when it is all that is left. The server is held as an `OnPort`, whose `Lease` gives the port back when the launcher drops it, once it has been seen to exit; a closed UDP port binds again at once, on Windows and Linux alike. With no free port, or every free port held by another program, `start` is `LaunchError::Full`, which the player is shown as `the game is full for now: try again in a moment`; nothing else changes, and the next join after a server exits is answered. Without the flag, the default for development, nothing is pooled.
- The [API](http-api.md), served by `face::Face` on a thread of its own with a current-thread `tokio` runtime, and with `--web-root` the browser client's files beside it.

The main thread holds the coordinator and the identity role. Each request reaches it as an `Asked` on a channel, with a `tokio` oneshot for the answer: a client's frame goes to `placewright_login::wire::serve`, which may wait on the user records' file, here and not on the runtime. Between requests it polls the coordinator every 20 milliseconds, which takes in the servers' notices and has the launcher look at its children. A join that starts a server holds the requests behind it until the server says where it listens.

Given a server pack, `run` makes the pack's build its own before it starts, and passes the pack to its servers in place of the place file. `--game-key` names the folder of the game key, by default the save folder.

### The config file

Given no place and no pack, `run` reads a config file: `--config <file>`, or `server.toml` beside the executable, which is what the packager's [server output](../packager.md#the-outputs) holds, so `placewright-server run` in that folder serves the game. Each field is a flag of `run` without its dashes, and `pack` is the server pack; every path is read from the file's folder:

```toml
command = "run"
pack = "server-pack"
game-key = "game-key"
save = "save"
listen = "0.0.0.0:50000"
server-bind = "0.0.0.0"
server-ports = "50001-50020"
server-host = "play.example.com"
max-players = 50
keep-empty-servers = false
ready-server = false
allow-origin = ["https://play.example.com"]
plain-http = false
allow-plain-http-on-network = false
certificate = "cert.pem"
private-key = "key.pem"
web-root = "web"
data-url = "postgres://..."
redis-url = "redis://..."
users-url = "postgres://..."
secrets = "secrets.toml"
text-filter = "https://..."
http-allow-private = false
```

The last three are what a game server's scripts may [reach outside the game](web-services.md#what-is-outside-the-game); `run` and `agent` hand them to each game server they start in its environment.

`allow-origin` is one origin or a list, each given as its own `--allow-origin`. The same file serves [`coordinator`](#the-coordinator-command) and [`agent`](#the-agent-command), which add `agent-secret` (a path), `agent-timeout`, `coordinator` (an address) and `max-servers`: each command takes the fields that are its flags and leaves out the others', so one file can sit beside the server executable on every machine. A flag given on the command line replaces its field; a field that is no command's is an error naming it, and a flag that is another command's is refused by name. A place file or pack given on the command line skips the file. `command` is read only by the [start with no command](#started-with-no-command); every command leaves it out. **Proposed:** the file, its name and fields, and flags over fields.

### Started with no command

Started with no arguments, as a double-click on it starts it, the executable looks for `server.toml` beside itself. With none it prints its usage and exits with code 2. With one it runs the command the file's `command` names, `run`, `coordinator` or `agent` (`run` without the field; another value is an error naming the three), with no arguments, so the file gives every setting; the packager writes `command` in each server folder's file. This start is in `start.rs`, which the [tier check guard](tier-guard.md) counts as startup.

- **Once it serves**, after the one line on standard output and the startup log, it writes a banner on standard error: the game's name from the server pack's index, where players join, and `Close this window or press Ctrl+C to stop.` On a loopback `listen` it gives the address, says only this machine can reach it, and names the fields to change to host for others: `listen`, and for `run` `server-bind` and `server-host`. Otherwise it gives the scheme, `server-host` (or a placeholder on every interface) and the port, as the client's `join.toml` does, and the ports the firewall must let in. An agent's banner says which coordinator it runs game servers for.
- **If it cannot start**, it writes the error and the path of `server.toml` and exits with code 1. When standard input is a terminal (`std::io::IsTerminal`), a person is at its window, so it first writes `Press Enter to close this window.` and waits; piped or empty input, as tests, launchers and services give, is never waited on. Once the stop's thread reads standard input, the wait hears Enter through it.

Started with any argument it is unchanged. **Proposed:** the `command` field and `run` without it, the banner's words, and the wait for Enter.

It writes one line on standard output, `coordinator <url>`, once it listens, and the rest on standard error, such as `started game server <id> (process <pid>) at <address>`, `game server <id> is now at <address>`, `user <id> given a ticket to game server <id>` and `user <id> left game server <id>`. [Hosting](../hosting.md) is how to run it for players on other machines. Its save folder, `--save` or `PlaceWright/<place file name>` in the user's application data, holds the game's SQLite file, which every server it starts opens, the user records and the [game key](http-api.md#the-game-key).

**Stopping.** Ctrl+C or a line `stop` on standard input stops it: the API stops taking requests and lets those under way finish, then each server is asked to stop and waited for, and each finishes its queued store writes as it stops. Its children are started in a process group of their own, so a Ctrl+C at the console reaches the coordinator alone, which stops them in order.

**Proposed:** the flags; `--listen` defaulting to `127.0.0.1:0` with the address written out; 50 players to a server; the 60-second start limit and the 40-second stop limit, which is the 30 seconds a game has for its close and 10 more; `--server-ports` written `<first>-<last>` or `N`, the lowest free port first, a port held elsewhere set aside for 60 seconds, and the words of a full game.

### The launcher's control lines

A launcher and a server it started speak over the child's standard input and output, one line each. The child writes `address <address>` when it listens and again whenever that changes, with each new certificate, or `taken <address>` and exits when another program holds the address it was told to listen on; and `left <game> <server> <user>` for each `ServerNotice::Left`, and `asked <game> <server> <number> <word>` for what it asks of the coordinator, such as a [teleport](teleports.md); nothing else goes on its standard output. The launcher waits for the first `address` and takes each later one as where the server is now. The launcher writes `answer <number> <word>` with the coordinator's answer, and `stop`, and the child also stops when its input ends. A line the launcher does not know is warned of and skipped.

The pipes belong to the two processes, so nothing else can speak on them and no key is needed. An HTTP call back to the coordinator would have needed a secret for each child and a port open to the machine, and would not end the children of a launcher that dies. Across machines an [agent](#the-agent-command) is the children's launcher and reaches its coordinator through the API, with a secret of its own.

**Proposed:** the lines, and pipes over a call back to the coordinator.

## The `coordinator` command

`placewright-server coordinator [<place | server pack>] [--config <file>] [--agent-secret <file>] [--agent-timeout <seconds>]` and the coordinator's flags of `run` (`--game-key`, `--listen`, `--plain-http`, `--allow-plain-http-on-network`, `--certificate`, `--private-key`, `--game-id`, `--place-id`, `--max-players`, `--keep-empty-servers`, `--ready-server`, `--allow-origin`, `--save`, `--users-url`, `--web-root`) is the coordinator of `run` with no launcher of its own: its launchers are the [agents](#the-agent-command) that join it. Its startup is `coordinator` in `crates/server/src/commands/run.rs`, which shares `run`'s coordinator, identity, API and loop.

- A pack, given or named by the config file, gives the game's build, its id and its places; a place file gives nothing but the default save folder's name, and with neither the build is the runtime's and the save folder `PlaceWright/coordinator`. With no place and no config file it runs as it is.
- **The agents' secret** is 32 random bytes as 64 hex digits, in `--agent-secret`'s file or `agent-secret` in the save folder, made there the first time (written so that two starts at once cannot keep two, and readable by its owner alone on Unix). The log names the file and never its contents. Each agent is given a copy, as a file; it never crosses the network.
- The API serves the [agents' paths](http-api.md#agents) beside the clients', answered on the API's own thread by `placewright_server::agents::Agents`, so an agent is heard while the main thread waits on another to start a server. Between requests the main thread takes each agent that has joined and gives it to the coordinator as a launcher.
- An agent not heard from in 10 seconds is dropped with its game servers. `--agent-timeout` makes that shorter, from 1 second.
- With no agent a join is refused with `no machine can host a server of the game yet: try again later`, after the guest has logged in. With `--ready-server`, a server is made ready once a machine can host one.
- **Stopping**, it forgets every agent, which each hears at once and stops its servers, then stops as `run` does.

**Proposed:** the command, `--agent-timeout`, the secret's form and file, and that an agent's servers stop when the coordinator stops.

## The `agent` command

`placewright-server agent [<place | server pack>] [--config <file>] --coordinator <url> [--game-key <key>] --agent-secret <file> [--max-servers N] [--server-bind <ip>] [--server-ports <first>-<last>] [--server-host <host>] [--save <folder>] [--data-url <url>] [--redis-url <url>] [--secrets <file>] [--text-filter <url or file>] [--http-allow-private] [--server-script <file.luau>]...` runs on a host machine: it joins the coordinator at `--coordinator`, proves it holds the agents' secret, and starts and stops game servers when told. Its startup is `agent` in `crates/server/src/commands/run.rs`; its loop is `crates/server/src/commands/agent.rs`, which is handed the launcher.

- Its launcher is `run`'s: an `InProcessLauncher` whose servers are `child::ChildServer`s of its place or pack, on `--server-bind`, with ports of `--server-ports` from a `ports::PortPool`, and `--server-host` in their addresses. Each server checks tickets with the key in the order that started it, which is the coordinator's, as `run` hands its children the key.
- Game servers on every interface (`--server-bind` `0.0.0.0` or `::`) with no `--server-host` would hand players an address that reaches nobody, so the agent refuses to start and asks for the host players reach the machine by.
- `--game-key` is the game key's public half: its folder (`game-key.pub` in it), its file or its hex. It trusts the coordinator as a [native client does](http-api.md#the-game-key); an `http://` coordinator on this machine needs none.
- It says what it can host when it joins: `--max-servers`, by default the number of ports in `--server-ports`, or 20 without them; the range; and the host. The coordinator gives it no more servers than that, and its own pool answers `Full` when a port runs out first.
- The main thread holds the launcher and carries out each order: a start answered with where the server listens, or why not; a stop. It tells the coordinator, through a thread that sends news, every server it runs, with its address now, and each player who leaves and each server that exits. A second thread asks for orders, again and again, which is also how the coordinator hears from it while a server starts.
- A wrong secret or another build is refused in words, and the agent ends with them. A coordinator that no longer knows the agent, or that it has not reached in 10 seconds, has forgotten its servers: the agent stops them and joins again, trying every second.
- It writes nothing on standard output; its log is on standard error: `joined the coordinator as agent <n>`, each server started and stopped, each user who leaves. Ctrl+C or a line `stop` stops each server, waits for it and tells the coordinator.
- Each machine's servers keep the game's data in their own save folder unless `--data-url` names a Postgres database they share, and reach each other's messages and memory store only through the Redis server `--redis-url` names; it warns at startup without one.

**Proposed:** the flags, 20 servers by default, stopping the servers of a lost coordinator after 10 seconds, and refusing every interface without `--server-host`.
