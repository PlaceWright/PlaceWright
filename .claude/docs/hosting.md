# Hosting a server on another machine

How to run `placewright-server run` on a Linux machine and join it from players on other machines, and how to spread the game servers over several machines with `coordinator` and `agent`. The commands are those of [the `run` command](design/server-executable.md#the-run-command) and [the player](design/rendering.md#the-player); this page is how they fit together across a network.

## Building on Linux

`placewright-server` builds with the workspace's toolchain and a C compiler (`ring` and the bundled SQLite compile C): `cargo build --release -p placewright-server`. It links no renderer and needs no graphics libraries. On a machine with no network, run `cargo vendor` on one that has it, copy the vendored folder and the source across, point `[source.crates-io]` at the folder in `.cargo/config.toml`, and build with `--offline --locked`. Build on the machine's own disk, not a shared Windows folder, which is much slower.

`bash scripts/fill-runtimes.sh --linux` does this from Windows in WSL, where the toolchain, the vendored crates and the source sit on the distribution's disk, and puts the Linux server and player among the packager's [runtimes](packager.md#the-runtimes). The player also needs the ALSA and udev headers in WSL (`libasound2-dev`, `libudev-dev`); where it does not build, the script says why and keeps the server. The vendored crates must hold every crate of `Cargo.lock`: `cargo vendor --locked <folder>` on a machine with the network, copied over the old folder.

## The server output

The packager's [server output](packager.md#the-outputs) is a folder holding the server executables (`placewright-server.exe` for Windows, `placewright-server-linux` for Linux), the server pack, the game key, `server.toml` and `README.txt`; copy it to the server machine and, in it:

```sh
./placewright-server-linux
```

With no arguments it does what `server.toml`'s `command` says, here `run`, and says where players join once it serves; on Windows a double-click on `placewright-server.exe` does the same in a console window, which stays open on an error until Enter is pressed. `./placewright-server-linux run` is the same with flags allowed.

`server.toml` holds the settings below as fields, made from the project's `coordinator` address: the port, every interface, and the host players use. Fill in `server-ports` for a firewall, and `certificate` and `private-key` for browser players. A flag given to `run` replaces its field. The client output's `join.toml` names the same address and the game key's public half, so a player opens the client and joins with nothing typed. A client or a browser of another build of the game is refused with words that tell the player to get the current version.

## Starting the server by hand

```sh
placewright-server run <place.rbxl> \
  --listen 0.0.0.0:<coordinator port> \
  --server-bind 0.0.0.0 \
  --server-ports <first port>-<last port> \
  --server-host <host or address players reach the machine by> \
  --save <folder>
```

- `--listen` is the coordinator's HTTPS address. The default, `127.0.0.1:0`, is reachable from this machine only; `0.0.0.0` takes every interface, and a fixed port lets the firewall and the players know it. The line `coordinator https://0.0.0.0:<port>` it writes names the bound address, not the one players use.
- `--server-bind` is the address each game server's UDP socket is bound to, `127.0.0.1` by default; `0.0.0.0` takes every interface.
- `--server-ports` is the range of UDP ports game servers listen on, one port each; a single port is written `N`. Without it each server takes a port the system chooses, a different one each time, which is fine on one machine or a trusted network and is the default for development; behind a firewall or a router's port forwarding, give a range.
- `--server-host` is the host put in each game server's `quic://` address, which the coordinator hands to clients with their ticket. It must be the name or address players reach the machine by. Without it the address carries the bound address, which a client elsewhere cannot use.
- `--save` holds the game's SQLite file, the user records and the game key. Keep it between runs: the same folder keeps every guest the same user and the game key the same.

The log, on standard error, has a line for each game server started and stopped, each ticket given (`user <id> given a ticket to game server <id>`) and each user who leaves. Ctrl+C or a line `stop` on standard input stops it cleanly.

## Many machines

One machine runs the coordinator alone; each host machine runs an agent that joins it and starts the game servers it is told to. Players reach the coordinator as before, and are sent to a server on whichever machine runs it.

The packager makes both sides with `hosting = "agents"` in the project file: copy `server/coordinator` (or `<Game> coordinator.zip`) to the coordinator's machine and start `placewright-server` in it with no arguments (`./placewright-server-linux` on Linux, or a double-click on Windows), which runs `coordinator` as its `server.toml` says, then copy `server/host` (or `<Game> host.zip`) to each host machine, put the coordinator's `save/agent-secret` in it beside `server.toml`, set `server-host` there to that machine's own host, and start it the same way, which runs `agent`. Each folder's `README.txt` says the same. By hand:

On the coordinator's machine:

```sh
placewright-server coordinator <server pack> --listen 0.0.0.0:<coordinator port> --save <folder>
```

The first start makes the agents' secret, `agent-secret` in the save folder (or `--agent-secret <file>`). Copy that file to each host machine over a channel you trust, as you would a password; it is never sent over the network by the server, and the log never shows it.

On each host machine:

```sh
placewright-server agent <server pack> \
  --coordinator https://<coordinator host>:<coordinator port> \
  --game-key <game-key folder or game-key.pub> \
  --agent-secret <copy of agent-secret> \
  --server-bind 0.0.0.0 \
  --server-ports <first port>-<last port> \
  --server-host <host or address players reach this machine by> \
  --save <folder>
```

- The agent trusts the coordinator by the game key, as a player does, and proves it holds the secret by answering a challenge. One with the wrong secret, or of another build, is refused and ends.
- `--max-servers` is the most game servers it runs at once, by default the number of ports in `--server-ports`. A new server goes to the agent running the fewest that has room; a join when every agent is full is refused with `the game is full for now: try again in a moment`. Before any agent has joined, a join is refused with `no machine can host a server of the game yet: try again later`.
- An agent not heard from in 10 seconds, or the fewer that the coordinator's `--agent-timeout` says, is dropped with its servers; an agent that cannot reach its coordinator for as long stops its servers and keeps trying to join again. Stopping the coordinator stops every agent's servers.
- Each host's game servers keep the game's data in their own save folder. For players' data to follow them from one machine to another, give every agent the same `--data-url`, a Postgres database, and the coordinator `--users-url` if more than one coordinator shares the players.
- Every game server is a process of its own, on one machine as on many, so `MessagingService` and `MemoryStoreService` reach from one game server to another only through Redis: give `run`, or every agent, the same `--redis-url redis://:<password>@<host>:<port>`, or `PLACEWRIGHT_REDIS_URL`. Without it each game server hears only its own messages and reads only its own memory store, and `run` and `agent` warn so at startup. The URL reaches the game servers in their environment, never on a command line, and is never written to the log. The connection is plain, for a Redis server on a private network.
- An agent whose game servers listen on every interface (`--server-bind 0.0.0.0` or `::`) needs `--server-host`, and refuses to start without it.
- Each place of a game has game servers of its own, and players [teleport](design/teleports.md) between them, on whichever machine they run. Give `--server-ports` enough ports for them all, one more than that while a player is on the way to a new one.
- For scripts that make web requests, `--secrets <file>` names the keys they may send, and `--text-filter <address or file>` says how what players write is filtered: [both in full](design/web-services.md#what-is-outside-the-game). Without a filter every text is shown as it was written. A script reaches the internet but not the server's own machine or network, unless `--http-allow-private` says so. Give them to `run`, or to every agent.
- `server.toml` serves all three commands: each takes the fields that are its flags. An agent's fields are `coordinator`, `agent-secret` and `max-servers`, besides the game servers' `server-bind`, `server-ports`, `server-host`, `data-url`, `redis-url` and `save`.

The coordinator's machine lets in TCP to the coordinator's port; each host machine lets in UDP to its `--server-ports` range, and needs only to reach out to the coordinator.

## Getting the game key to players

The packager makes the game key once, keeps it with the project, puts both halves in the server output's `game-key` folder and the public half in the client's join file. Only `game-key.pub` goes to players; `game-key.pem` never leaves the server machine. Started by hand with no `--game-key` folder, the first `run` on a save folder makes a key there, and a player is given the file or its hex with `--game-key`:

```sh
placewright-player --join https://<host>:<coordinator port> --game-key <game-key.pub>
```

A client checks that the coordinator's certificate holds exactly that key, whatever host name or address it used, so no domain name and no bought certificate is needed. A client given another key is refused with `its certificate does not hold this game's key`, an `https://` address with no key is refused before anything is sent, and `http://` is refused for any host but this machine.

## Ports and protocols

| What | Protocol | Port |
|---|---|---|
| The coordinator's API | TCP, HTTPS (TLS 1.3) | The `--listen` port, fixed by the host |
| Each game server | UDP, QUIC for native clients and WebTransport (HTTP/3) for browsers, on the same port | One port of the `--server-ports` range; without the flag, one the system chooses |

A player's machine needs only to reach out; nothing comes in to it. The server machine must let in TCP to the coordinator's port and UDP to the whole `--server-ports` range. With `--listen 0.0.0.0:<coordinator port> --server-ports <first port>-<last port>`, open TCP `<coordinator port>` and UDP `<first port>` to `<last port>`, and forward the same on a router in front.

**Sizing.** Each running game server holds one port of the range, and takes up to `--max-players` players, so the range holds as many game servers as may run at once: a range of 20 ports with 50 players to a server serves up to 1000 players. A new server is given the lowest free port; a server's port is free again the moment it exits. A join that needs a new server when every port is in use is refused with `the game is full for now: try again in a moment`, and the coordinator goes on; the next join after a server exits is answered. A port another program holds is skipped, with a warning in the log, and tried only after the others for a minute.

QUIC needs a path that carries UDP packets of 1200 bytes, and a game datagram is at most 1100, so a path whose MTU is smaller than the usual 1500 still carries everything (a WSL2 network's 1360 does).

## Browser players

A browser player loads the browser client's page and joins through the same coordinator and the same game server ports as a native client; nothing else needs opening.

- **The page.** `--web-root <folder>` makes the coordinator serve the browser client's files beside its API, so the page and the API share one origin: the folder `scripts/build-web.sh` writes, `<target>/web`. Players open `https://<host>:<coordinator port>/?join`. The client pack goes in that folder as `pack`, where the page looks for images by default; `?pack=<url>` names another. A browser loads it only from a secure origin: over HTTPS with a certificate from a public authority for the host name players use, given with `--certificate` and `--private-key`, since the game key's own certificate is trusted only by native clients; or, for development on one machine, over `--plain-http` at `http://localhost:<port>/` or `http://127.0.0.1:<port>/`.
- **The game servers.** A browser reaches a game server at the same address a native client does, over WebTransport, and trusts it by the certificate hash in that address. Its certificate lives 10 days and is renewed every 7; the coordinator always hands out the current address, and players already in a game keep their connection.
- **UDP.** WebTransport runs over UDP. A network that lets no UDP out leaves a browser player unable to join, as it does a native one.

## Running the server under WSL2

On Windows, the server can run in a WSL2 distribution. With WSL2's default network, the distribution has its own address, which `hostname -I` gives inside it; the Windows machine itself reaches the coordinator and the game servers at that address, so it serves as `--server-host`. Other machines cannot reach that address: they need WSL's mirrored networking, or the Windows machine forwarding the ports to it. A process the WSL command started is stopped when that command ends, so run `run` in the foreground of a session that stays open.
