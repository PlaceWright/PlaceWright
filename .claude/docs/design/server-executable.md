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
- It runs until it is asked to stop, or once `--steps` steps have run or `--seconds` have passed on the machine's clock. It says on standard error where it serves and how many steps ran. `print` goes to standard output, warnings and errors to standard error, and the command fails if anything was written as an error. A launched server asked to stop does not fail for that, so its launcher counts it as stopped and not as crashed.
- **Stopping.** Ctrl+C (on Unix also the signals that ask a process to end, through `ctrlc`) or a line `stop` on standard input asks it to stop; it finishes its turn, runs what the game [bound to its close](instance-tree.md#the-end-of-a-game) for up to 30 seconds, and dropping the server closes its stores; the data store carries out every write already asked for. Standard input that ends asks nothing, so a server run with no input runs on.
- **Launched.** With `--launched` it is a launcher's child and speaks the [control lines](#the-launchers-control-lines): it writes where it listens and each `ServerNotice` on standard output, sends what scripts print to standard error instead, with `--marked-output` marked there with its level and script for [the log](admin-panel.md#the-log), and stops too when its standard input ends, so a launcher that dies takes its servers with it.

**Proposed:** the flags, and a pack's start place as the place served. `--redis-url`, `PLACEWRIGHT_REDIS_URL`, and hubs of the server's own process without them.

## The `run` command

`placewright-server run [<place | server pack>] [--config <file>] [--game-key <folder>] [--listen <ip:port>] [--plain-http [--allow-plain-http-on-network]] [--certificate <file> --private-key <file>] [--game-id N] [--place-id N] [--max-players N] [--keep-empty-servers] [--ready-server] [--allow-origin <origin>]... [--server-bind <ip>] [--server-ports <first>-<last>] [--server-host <host>] [--save <folder>] [--data-url <url>] [--redis-url <url>] [--users-url <url>] [--secrets <file>] [--text-filter <url or file>] [--http-allow-private] [--server-script <file.luau>]... [--web-root <folder>] [--privacy-policy <file>] [--page-origin <origin>]... [--no-quic-warning] [--login <ways>] [--google-client <id>] [--google-client-secret <secret>] [--google-web-client <id>] [--no-admin-panel] [--admin-listen <ip:port>] [--admin-origin <origin>]` is a coordinator and a launcher in one process, which starts each game server as a child process. `crates/server/src/commands/run.rs` is its startup and the one place it chooses implementations:

- An `InProcessCoordinator` that knows the place, or every place of a pack with the most players each takes, 50 for a place file; `--max-players` overrides them all. It has `WhenEmpty::Keep` with `--keep-empty-servers`, signing tickets with a `TicketSigner` made at startup, wrapped in `Hearing` so it hears its servers' notices.
- **A server kept ready**, with `--ready-server`: once the API listens, `InProcessCoordinator::start_ready` starts a game server for the place, the start place of a game of several, with no players, so the first player is given it and waits for none to start; joins asked meanwhile wait on the channel. The place's servers are then `WhenEmpty::KeepOne`: a server that empties stops unless it is the place's last that takes players, which is kept ready for the next. A ready server that exits is not started again; the next join starts one, as without the flag. `--keep-empty-servers`, which keeps every server, wins over it. **Proposed:** the flag, keeping one, and not starting one again.
- With `--allow-origin`, pages from those origins may use the API; see [pages from another origin](http-api.md#pages-from-another-origin).
- An `AccountIdentity` beside it, which takes the [ways to log in](login-screen.md) that `--login` names, or without it the pack's index, or guests alone for a place file or no pack, its records a `SqliteUserRecords` in the save folder, `users.sqlite`, or a `PostgresUserRecords` with `--users-url` or `PLACEWRIGHT_USERS_URL`. A `--data-url` is handed to each game server it starts in `PLACEWRIGHT_DATA_URL`, and a `--redis-url` in `PLACEWRIGHT_REDIS_URL`, never on a command line. Without `--redis-url` it warns at startup that each game server's `MessagingService` and `MemoryStoreService` reach that server alone, since each is a process of its own.
- With Steam Login a player may come back from Steam to a port of their own machine, or to a page at the coordinator's own address, at an `--allow-origin` or at a `--page-origin`, which names where players open the page when a proxy serves it; a login made for any other page is refused. `--google-client-secret`, or `PLACEWRIGHT_GOOGLE_CLIENT_SECRET`, which keeps it out of the list of processes, is the secret of the game's desktop client id with Google. **Proposed:** the two flags.
- An `InProcessLauncher` whose `RunningServer` is a `child::ChildServer`: this same executable started as `place <place> --launched --listen <server-bind>:<port> --ticket-key <hex> --game-id --place-id --server-id --job-id [--private-server-id] --max-players --save <folder>`, with `--host` from `--server-host` and the `--server-script` files. It reads the server's standard output on a thread of its own and waits up to 60 seconds for its address; the server's standard error goes through the coordinator to its own, and to [the log](admin-panel.md#the-log), or with `--no-admin-panel` is the coordinator's. `exited` is the child's exit status: success is `Ok`, anything else, a kill among them, `Err`, which the launcher reports as `Exit::Failed`. Dropping it asks the server to stop and waits up to 40 seconds, the 30 its scripts have for [what they bound to its end](client-and-server.md) and 10 more, then kills it.
- The port is 0, for one the system chooses, unless `--server-ports` gives a range, which is how the machine's firewall can be opened for the game servers. Then `ports::PortPool`, plain data, holds which ports of the range are given to a live server and which were found held by another program. `ports::start_on_a_port` gives a new server the lowest free port: it first binds a UDP socket there and closes it (`probe`); a port that is in use or refused is set aside and the next tried, as is one a child reports `taken`. A port set aside is tried after every other for 60 seconds, and still tried when it is all that is left. The server is held as an `OnPort`, whose `Lease` gives the port back when the launcher drops it, once it has been seen to exit; a closed UDP port binds again at once, on Windows and Linux alike. With no free port, or every free port held by another program, `start` is `LaunchError::Full`, which the player is shown as `the game is full for now: try again in a moment`; nothing else changes, and the next join after a server exits is answered. Without the flag, the default for development, nothing is pooled.
- The [admin panel](admin-panel.md), once it has a password, on a thread and a port of its own, unless `--no-admin-panel` is given. Its questions are answered between requests by `panel::Answering`.
- The [API](http-api.md), served by `face::Face` on a thread of its own with a current-thread `tokio` runtime, and with `--web-root` the browser client's files beside it.

The main thread holds the coordinator and the identity role. Each request reaches it as an `Asked` on a channel, with a `tokio` oneshot for the answer: a client's frame goes to a `placewright_login::wire::Desk`, which may wait on the user records' file, here and not on the runtime. A sign-in's password is hashed, and a provider asked, on threads of the identity role's own, and answered on a later turn. Between requests it polls the coordinator every 20 milliseconds, which takes in the servers' notices and has the launcher look at its children. A join that starts a server holds the requests behind it until the server says where it listens.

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
no-quic-warning = false
web-root = "web"
privacy-policy = "privacy-policy.html"
page-origin = "https://play.example.com"
chat = true
login = ["guest", "google"]
google-client = "1-a.apps.googleusercontent.com"
google-client-secret = "..."
google-web-client = "1-b.apps.googleusercontent.com"
data-url = "postgres://..."
redis-url = "redis://..."
users-url = "postgres://..."
payments = "payments.toml"
secrets = "secrets.toml"
text-filter = "words.txt"
http-allow-private = false
admin-panel = true
admin-listen = "127.0.0.1:50443"
admin-origin = "https://play.example.com"
```

`payments` names the file of [how players pay](purchases.md): the providers and their settings. `run` and `agent` take it, as `--payments`, and hand it to each game server they start, in its environment (`PLACEWRIGHT_PAYMENTS`). A secret the file leaves out is read from the environment. An `agent` needs `--data-url` with it, the database the hosts share; without it, it says that payments are off. **Proposed.**

`text-filter`, `secrets` and `http-allow-private` are what a game server's scripts may [reach outside the game](web-services.md#what-is-outside-the-game); `run` and `agent` hand them to each game server they start in its environment.

`login` is the [ways to log in](login-screen.md#the-ways), any of `guest`, `steam`, `google` and `email`, as a list; as a flag they are one text with commas between, `--login guest,google`. It and the `google-` ids stand in place of the pack's. **Proposed.**

`chat` is whether the game has the engine's [chat](chat.md#a-game-without-a-chat), `true` or `false`; as a flag, `--chat on` or `--chat off`. Without it the game is as it was built. A client is told as it starts, with the ways to log in (`HostSettings`), so the host changes it with no new build. **Proposed:** its form.

`placewright-server subscriptions cancel-all [<place | server pack>] [--config <file>] [--save <folder>] [--data-url <url>] [--payments <file>] [--game-id N] [--yes]` [cancels every subscription](subscriptions.md#cancelling-every-one) of the game, with the settings this file gives `run` or `agent`.

The `admin-` fields are the [admin panel's](admin-panel.md#turning-it-on); `admin-panel = false` is the flag `--no-admin-panel`.

`allow-origin` and `page-origin` are each one origin or a list, each given as its own flag. The same file serves [`coordinator`](#the-coordinator-command) and [`agent`](#the-agent-command), which add `agent-secret` (a path), `agent-timeout`, `coordinator` (an address), `locked-down` and `max-servers`: each command takes the fields that are its flags and leaves out the others', so one file can sit beside the server executable on every machine. A flag given on the command line replaces its field; a field that is no command's is an error naming it, and a flag that is another command's is refused by name. A place file or pack given on the command line skips the file. `command` is read only by the [start with no command](#started-with-no-command); every command leaves it out. **Proposed:** the file, its name and fields, and flags over fields.

### Started with no command

Started with no arguments, as a double-click on it starts it, the executable looks for `server.toml` beside itself. With none it prints its usage and exits with code 2. With one it runs the command the file's `command` names, `run`, `coordinator` or `agent` (`run` without the field; another value is an error naming the three), with no arguments, so the file gives every setting; the packager writes `command` in each server folder's file. This start is in `start.rs`, which the [tier check guard](tier-guard.md) counts as startup.

- **As it starts**, `run`, `coordinator` and `agent` first write PlaceWright's version, the commit it was built from and the game's build on standard error, `placewright-server: PlaceWright 0.2.0, https://github.com/PlaceWright/PlaceWright/commit/<hash>, game build <12 hex digits>`, after the log is taken, so the log has it too. `--version` prints the same without the game's build. `scripts/commit.sh` gives the commit as `PLACEWRIGHT_COMMIT` to the scripts that build the programs, and `option_env!` reads it. Source that differs from the commit adds `with uncommitted changes`; a plain `cargo build` gives no commit, and the line says `commit unknown`. The commit is no part of the [build id](tickets-and-build-id.md#the-build-id), so it stops nobody from joining.
- **Once it serves**, after the one line on standard output and the startup log, it writes a banner on standard error: a title with the game's name from the server pack's index, a row each for where players join, how they log in, the game servers' UDP ports and the admin panel, and `Close this window or press Ctrl+C to stop.` On a loopback `listen` it says only this machine can reach it, and gives the lines to put in `server.toml` to host for others: `listen`, and for `run` `server-bind` and `server-host`; with a `page-origin` a proxy is in front, and that address is the one given. Otherwise it gives the scheme, `server-host` (or a placeholder on every interface) and the port, as the client's `join.toml` does, and the ports the firewall must let in. The panel's row gives its address, or what to do to have it: set a password, turn it on, or give it another port. The start's own lines that say the same are left out. An agent's banner says which coordinator it runs game servers for.
- **The banner's colours** make addresses and ports stand out, and what is to be typed. They are there when standard error is a terminal and `NO_COLOR` is not set, or when `CLICOLOR_FORCE` is, which suits a service whose log is read in a terminal. The log's files have none.
- **If it cannot start**, it writes the error and the path of `server.toml` and exits with code 1. When standard input is a terminal (`std::io::IsTerminal`), a person is at its window, so it first writes `Press Enter to close this window.` and waits; piped or empty input, as tests, launchers and services give, is never waited on. Once the stop's thread reads standard input, the wait hears Enter through it.

Started with any argument it is unchanged. **Proposed:** the `command` field and `run` without it, the banner's words, and the wait for Enter.

It writes one line on standard output, `coordinator <url>`, once it listens, and the rest on standard error, such as `started game server <id> (process <pid>) at <address>`, `game server <id> is now at <address>`, `user <id> given a ticket to game server <id>` `user <id> joined game server <id> over QUIC` or `over WebSocket`, and `user <id> left game server <id>`. When most players come by WebSocket it [warns](websocket.md#telling-the-host) that QUIC is not getting through, unless `--no-quic-warning` is given. [Hosting](../hosting.md) is how to run it for players on other machines. Its save folder, `--save` or `PlaceWright/<place file name>` in the user's application data, holds the game's SQLite file, which every server it starts opens, the user records, the [game key](http-api.md#the-game-key) and [the log](admin-panel.md#the-log).

**Stopping.** Ctrl+C or a line `stop` on standard input stops it: the API stops taking requests and lets those under way finish, then each server is asked to stop and waited for, then the [relays](websocket.md#the-relay) close, and each server finishes its queued store writes as it stops. Its children are started in a process group of their own, so a Ctrl+C at the console reaches the coordinator alone, which stops them in order.

#### Starting again

The [admin panel](admin-panel.md#a-restart) can have `run` and `coordinator` start again in the same process: `until_stopped` in `crates/server/src/commands/run/restart.rs` runs the command once for each start. The config file is read anew under the same flags, and the command stays what it was, whatever `command` says now.

- Everything of a start is made and dropped with it, but for two things a process has once: what listens for a stop, and the game's build id.
- The ports are waited for a few seconds, and a port the system chose is taken again. `coordinator <url>` is written on standard output once more.
- A start that fails does so before anyone is served, so the options of the start before are then used again.

**Proposed:** the flags; `--listen` defaulting to `127.0.0.1:0` with the address written out; 50 players to a server; the 60-second start limit and the 40-second stop limit, which is the 30 seconds a game has for its close and 10 more; `--server-ports` written `<first>-<last>` or `N`, the lowest free port first, a port held elsewhere set aside for 60 seconds, and the words of a full game.

### The launcher's control lines

A launcher and a server it started speak over the child's standard input and output, one line each. The child writes `address <address>` when it listens and again whenever that changes, with each new certificate, or `taken <address>` and exits when another program holds the address it was told to listen on; `joined <game> <server> <user>` for each `ServerNotice::Joined` and `left <game> <server> <user>` for each `ServerNotice::Left`, and `asked <game> <server> <number> <word>` for what it asks of the coordinator, such as a [teleport](teleports.md); nothing else goes on its standard output. The launcher waits for the first `address` and takes each later one as where the server is now. The launcher writes `answer <number> <word>` with the coordinator's answer, and `stop`, and the child also stops when its input ends. A line the launcher does not know is warned of and skipped.

For [whoever hosts the game](admin-panel.md#asking-a-game-server) the launcher writes `do <number> <word>`, a `ServerOrder`: kick a user with a message, show an announcement, take nobody more, or what to tell the players when it is stopped. The child answers each with `done <number> <word>`, done or why not, and writes `report <word>` every 2 seconds by the machine's clock, a `ServerLoad`: steps a second, the slowest step since the last report, its process's memory and share of the processor, the bytes it receives and sends a second, and each player's id, ping, whether they came over a relay, and how long they have been in. `GameServer` carries the orders out in `crates/server/src/game/hosting.rs`.

A line on a marked standard error may begin with its level and, when a script wrote it, the script's name; `crates/server/src/launcher/marked.rs` writes and reads them. What has no mark, a panic's words say, is the server's own.

A word is the hex of a message, as `placewright_login::servers` writes it, so no text in one can break a line. Text is cut at 250 characters, at both ends.

The pipes belong to the two processes, so nothing else can speak on them and no key is needed. An HTTP call back to the coordinator would have needed a secret for each child and a port open to the machine, and would not end the children of a launcher that dies. Across machines an [agent](#the-agent-command) is the children's launcher and reaches its coordinator through the API, with a secret of its own.

**Proposed:** the lines, and pipes over a call back to the coordinator.

## The `coordinator` command

`placewright-server coordinator [<place | server pack>] [--config <file>] [--agent-secret <file>] [--agent-timeout <seconds>]` and the coordinator's flags of `run` (`--game-key`, `--listen`, `--plain-http`, `--allow-plain-http-on-network`, `--certificate`, `--private-key`, `--game-id`, `--place-id`, `--max-players`, `--keep-empty-servers`, `--ready-server`, `--allow-origin`, `--save`, `--users-url`, `--data-url` (for the [admin panel](admin-panel.md#saved-data) alone), `--web-root`, `--page-origin`, `--no-quic-warning`, `--login`, `--google-client`, `--google-client-secret`, `--google-web-client`, `--no-admin-panel`, `--admin-listen`, `--admin-origin`) is the coordinator of `run` with no launcher of its own: its launchers are the [agents](#the-agent-command) that join it. Its startup is `coordinator` in `crates/server/src/commands/run.rs`, which shares `run`'s coordinator, identity, API and loop.

- A pack, given or named by the config file, gives the game's build, its id and its places; a place file gives nothing but the default save folder's name, and with neither the build is the runtime's, players log in as guests alone unless `--login` says more, and the save folder `PlaceWright/coordinator`. With no place and no config file it runs as it is.
- **The agents' secret** is 32 random bytes as 64 hex digits, in `--agent-secret`'s file or `agent-secret` in the save folder, made there the first time (written so that two starts at once cannot keep two, and readable by its owner alone on Unix). The log names the file and never its contents. Each agent is given a copy, as a file; it never crosses the network.
- The API serves the [agents' paths](http-api.md#agents) beside the clients', answered on the API's own thread by `placewright_server::agents::Agents`, so an agent is heard while the main thread waits on another to start a server. Between requests the main thread takes each agent that has joined and gives it to the coordinator as a launcher.
- An agent not heard from in 10 seconds is dropped with its game servers. `--agent-timeout` makes that shorter, from 1 second.
- With no agent a join is refused with `no machine can host a server of the game yet: try again later`, after the guest has logged in. With `--ready-server`, a server is made ready once a machine can host one.
- **Stopping**, it forgets every agent, which each hears at once and stops its servers, then stops as `run` does.

**Proposed:** the command, `--agent-timeout`, the secret's form and file, and that an agent's servers stop when the coordinator stops.

## The `agent` command

`placewright-server agent [<place | server pack>] [--config <file>] --coordinator <url> [--game-key <key>] --agent-secret <file> [--locked-down] [--max-servers N] [--server-bind <ip>] [--server-ports <first>-<last>] [--server-host <host>] [--save <folder>] [--data-url <url>] [--redis-url <url>] [--secrets <file>] [--text-filter <url or file>] [--http-allow-private] [--server-script <file.luau>]...` runs on a host machine: it joins the coordinator at `--coordinator`, proves it holds the agents' secret, and starts and stops game servers when told. Its startup is `agent` in `crates/server/src/commands/run.rs`; its loop is `crates/server/src/commands/agent.rs`, which is handed the launcher.

- Its launcher is `run`'s: an `InProcessLauncher` whose servers are `child::ChildServer`s of its place or pack, on `--server-bind`, with ports of `--server-ports` from a `ports::PortPool`, and `--server-host` in their addresses. Each server checks tickets with the key in the order that started it, which is the coordinator's, as `run` hands its children the key.
- Game servers on every interface (`--server-bind` `0.0.0.0` or `::`) with no `--server-host` would hand players an address that reaches nobody, so the agent refuses to start and asks for the host players reach the machine by.
- `--game-key` is the game key's public half: its folder (`game-key.pub` in it), its file or its hex. It trusts the coordinator as a [native client does](http-api.md#whom-a-client-trusts), and with `--locked-down` by the game key alone; an `http://` coordinator on this machine needs none.
- It says what it can host when it joins: `--max-servers`, by default the number of ports in `--server-ports`, or 20 without them; the range; and the host. The coordinator gives it no more servers than that, and its own pool answers `Full` when a port runs out first.
- The main thread holds the launcher and carries out each order, waiting for none: a start is begun (`Launcher::begin`) and answered later with where the server listens, or why not; an order to a server is handed on, and its answer told when it comes; a stop. It tells the coordinator, through a thread that sends news, every server it runs, with its address now, and each player who leaves, each server that exits, and at least once a second the newest report of each server and how busy the machine is, from `placewright_native::machine`. A second thread asks for orders, again and again, which is also how the coordinator hears from it while a server starts.
- A wrong secret or another build is refused in words, and the agent ends with them. A coordinator that no longer knows the agent, or that it has not reached in 10 seconds, has forgotten its servers: the agent stops them and joins again, trying every second.
- It writes nothing on standard output; its log is on standard error: `joined the coordinator as agent <n>`, each server started and stopped, each user who leaves. Its log and its servers' also go to the coordinator with its news, at most 20 KB with each, for [the admin panel](admin-panel.md#the-log). Ctrl+C or a line `stop` stops each server, waits for it and tells the coordinator.
- Each machine's servers keep the game's data in their own save folder unless `--data-url` names a Postgres database they share, and reach each other's messages and memory store only through the Redis server `--redis-url` names; it warns at startup without one.

**Proposed:** the flags, 20 servers by default, stopping the servers of a lost coordinator after 10 seconds, and refusing every interface without `--server-host`.
