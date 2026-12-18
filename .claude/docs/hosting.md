# Hosting a server on another machine

How to run `placewright-server run` on a Linux machine and join it from players on other machines. The commands are those of [the `run` command](design/server-executable.md#the-run-command) and [the player](design/rendering.md#the-player); this page is how they fit together across a network.

## Building on Linux

`placewright-server` builds with the workspace's toolchain and a C compiler (`ring` and the bundled SQLite compile C): `cargo build --release -p placewright-server`. It links no renderer and needs no graphics libraries. On a machine with no network, run `cargo vendor` on one that has it, copy the vendored folder and the source across, point `[source.crates-io]` at the folder in `.cargo/config.toml`, and build with `--offline --locked`. Build on the machine's own disk, not a shared Windows folder, which is much slower.

## Starting the server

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

## Getting the game key to players

The first `run` on a save folder makes the game key there: `game-key.pem`, the private half, and `game-key.pub`, the public half. Only `game-key.pub` goes to players; `game-key.pem` never leaves the server machine. Until the packager builds the key into the client, a player is given the file or its hex with `--game-key`:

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
