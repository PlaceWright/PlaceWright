# The coordinator's API

Part of the [headless core design](../core-design.md): the coordinator's HTTP API and the game key that secures it.

The coordinator speaks HTTP/1.1, served through `axum` 0.8. It serves HTTPS itself through `tokio-rustls` with the `ring` provider, TLS 1.3 only, from the [game key](#the-game-key) or from a certificate chain and key given as PEM files (`--certificate` and `--private-key`), such as a public authority's. With `--plain-http` it speaks plain HTTP for a proxy on the same machine that holds the certificate, and refuses to start on an address that is not the machine's own (`127.0.0.1`, `::1`) unless `--allow-plain-http-on-network` is given. Each TLS handshake runs on a task of its own and has 10 seconds to finish.

| Method and path | Body | Answer |
|---|---|---|
| `POST /v1/join` | A request of [the login wire](identity.md), `application/octet-stream`: a challenge request or a join with its proof | 200 and the coordinator's answer frame, a refusal among them |
| `GET /v1/health` | | 200 `{"servers": [{"game": 0, "place": 0, "server": 1, "players": 1, "max_players": 50, "closing": false}]}` |
| `POST /v1/agent/...` | JSON | The [agents' paths](#agents), served by the `coordinator` command alone |

- Every path starts with its version. A body over 64 KiB is refused with 413, a path that is not there with 404, and a request while stopping with 503, each with a line of text.
- A refusal of the login or the join, another build's included, is in the answer frame, as words for the player.
- There is no leave: the game server tells the coordinator itself, over the [control lines](server-executable.md#the-launchers-control-lines).
- `health` tells how many users each server holds, not who; it is JSON, through `serde_json`, and a field one side does not know is ignored.

**The browser client's files.** With `--web-root <folder>`, a `GET` or `HEAD` of any other path is a file under that folder, `/` and a path ending in `/` its `index.html`, so the page and the API share one origin and the page needs no cross-origin access. Each segment of the path must be a plain name (letters, digits, `-`, `_`, `.`, not starting with `.`), so nothing outside the folder can be named; a file that is not there is 404. It is sent with its type by extension, `application/wasm` among them so the browser compiles a module as it arrives, and `Cache-Control: no-cache`. A browser trusts the coordinator's HTTPS only with a public authority's certificate (`--certificate`), or over plain HTTP on `localhost` or `127.0.0.1` for development, which it counts as a secure origin; the game key's own certificate is for native clients. **Proposed:** `--web-root`, and serving the page from the coordinator.

### Pages from another origin

A page served elsewhere, such as from a static host or a store page, may use the API if its origin is given to `run` by `--allow-origin <origin>`, which may be given more than once; none is allowed by default, and `*` never. An origin is `https://` or `http://`, a host and a port if any, with no path; `placewright_http::cors::origin` checks it and puts it in lower case, as a browser sends it. A layer of the face answers, for a path under `/v1/` with an `Origin` header:

- a preflight `OPTIONS` from an allowed origin with 204, `Access-Control-Allow-Origin` its origin, `Access-Control-Allow-Methods: GET, POST`, `Access-Control-Allow-Headers: content-type` (a join's `application/octet-stream` is not one a browser sends without asking first, so every join is preceded by a preflight) and `Access-Control-Max-Age: 600`; from any other origin with 403 and none of them;
- any other request as it would be, with `Access-Control-Allow-Origin` its origin when the origin is allowed. Every answer carries `Vary: origin`.

No credentials are involved: the guest's proof is in the body. A refused origin's request is still answered, as any program may ask; only a browser withholds the answer from the page. **Proposed:** the flag and the origin's form.

The client's end, in `placewright-http`, is no HTTP library: `HttpsClient` speaks one request to a connection over `rustls`, through `placewright-http1`, with `Connection: close`, and reads an answer sized by `Content-Length`, sent in chunks, or ended by the close, with at most 16 KiB of head and 1 MiB of body. A connect waits 5 seconds and an answer 60. It reads a coordinator address as `https://<host>[:<port>]`, or `http://` only for a host on this machine (`localhost` or a loopback address). A general client (`ureq`, `reqwest`) would bring dozens of crates and a root store for one fixed exchange, and would hide the certificate check the game key needs.

**Proposed:** the paths, the limits, the frames of the login wire as the join's body and JSON for health; a client of our own over a library.

## Agents

The [`coordinator` command](server-executable.md#the-coordinator-command) serves four more paths, for the [agents](server-executable.md#the-agent-command) that host its game servers. `placewright_http::agent` holds their bodies, JSON through `serde_json`, and `AgentClient`, the agent's end over an `HttpsClient` that trusts the game key; `placewright_server::agents` answers them.

| Path | Body | Answer |
|---|---|---|
| `POST /v1/agent/challenge` | | 200 `{"challenge": "<64 hex>"}`: 32 random bytes, good once, for 30 seconds |
| `POST /v1/agent/join` | `{"build", "challenge", "proof", "max_servers", "ports", "host"}` | 200 `{"agent": <n>, "token": "<32 hex>"}`; 403 for a proof that is not the secret's or a challenge not given, used or expired; 409 for another build; each with words |
| `POST /v1/agent/orders` | `{"token", "taken_through"}` | 200 `{"orders": [{"number": 1, "order": {"start": {"game", "place", "server", "job", "private_server", "ticket_key"}}}, {"number": 2, "order": {"stop": {"game", "server"}}}]}`, and `{"tell": {"game", "server", "number", "reply"}}`: the orders after `taken_through`, held up to 2 seconds when there are none |
| `POST /v1/agent/news` | `{"token", "servers": [{"game", "place", "server", "address", "stopping"}], "events": [...]}` | 204 |

- **The proof** is the HMAC-SHA256, through `ring`, of `placewright agent join` and a line break followed by the challenge's bytes, keyed by the agents' secret, as hex. The coordinator checks it in constant time. So the secret never crosses the network, inside TLS or out, and a proof seen is good for nothing else. The token that follows is 16 random bytes, sent inside the coordinator's HTTPS.
- **Orders** are numbered. An agent says the last it has taken, so an answer that was lost is sent again and none is carried out twice. A coordinator that is given an order for an agent wakes the agent's held ask at once.
- **News** carries the agent's servers as they are now, which the coordinator takes as its launcher's `servers`, and what has happened: `{"started": {"server", "address"}}`, `{"not_started": {"server", "full", "why"}}`, `{"left": {"game", "server", "user"}}`, `{"asked": {"game", "server", "number", "ask"}}` and `{"exited": {"game", "server", "exit", "why"}}`, `exit` being `stopped`, `finished` or `failed`. A news that cannot be sent is kept and sent again with the next.
- **What a server asks** of the coordinator, such as a [teleport](teleports.md), and the answer, `tell`, are each a message frame in hexadecimal, written by `placewright_login::servers`, with the number the server gave it.
- **Heartbeat.** Every request of an agent is word that it is there; its ask for orders comes at least every 2 seconds. An agent not heard from in 10 seconds is gone: the coordinator's next `poll` of its launcher is `Unreachable`, and it forgets the agent and its servers. From then on the agent's token is answered with 410, and the agent stops its servers and joins again.
- To the coordinator each agent is a `Launcher`: `start` gives the order and waits up to 75 seconds for the agent's word, `Full` at once when the agent runs as many servers as it said it can and `Unreachable` when it goes quiet meanwhile or the wait ends, and then it orders the server stopped too, should it start after all; `stop` gives the order; `watch` and `poll` hand on the exits it told; the lefts go on the channel `Hearing` hears.

**Proposed:** the paths and bodies, HMAC-SHA256 of a challenge over a secret sent inside TLS, the 2-second hold and the 10-second limit, and numbered orders.

## The game key

Each game has a key pair, made once and kept. The client carries the public half and the server side the private half; at startup the coordinator makes a certificate from it, self-signed with the game key and holding it, and serves HTTPS with it.

- **The key** is an ECDSA P-256 key made with `rcgen` from the system's randomness. Its private half is kept as PKCS#8 in PEM, `game-key.pem`; its public half is its `SubjectPublicKeyInfo` as hex, `game-key.pub`. `GameKey::load_or_make(folder)` reads the key in a folder or makes one there, in a new file its owner alone may read (mode 600, on Unix), so that of two starts at once the first to write keeps its key and the other uses that one; a key file that does not read is an error, never replaced. The packager makes it once and keeps it with the project; the server output holds both halves and `run` reads them from its config's `game-key` folder, and the client output's join file holds the public half. Given no folder, `run` keeps the key in its save folder, and a player can be given the public half by `--game-key`, as hex or the file.
- **The check.** The client accepts a coordinator whose certificate holds exactly the game's public key, whatever name and dates the certificate carries, and checks the TLS 1.3 handshake's signature with that key, so only the holder of the private half can answer. A coordinator with another key is refused in words, `its certificate does not hold this game's key`. There is no mode that trusts anything else: an `https://` address with no game key is refused before anything is sent.
- A certificate given by files replaces the game key's, and a native client given that certificate's public key as its game key trusts it the same way. Checking a public authority's certificate against the system's roots is not built.

The mechanism and its alternative:

| Way | For | Against |
|---|---|---|
| The game key itself is the coordinator's key, pinned by the client (chosen) | Nothing to renew; works on any host name or address, with no name in the certificate; the same check as a game server's hash, with a key in place of a hash, so the certificate can be made anew at every start | The coordinator holds the game key itself; a leaked key needs a new one and both sides rebuilt, as decided |
| The game key as a private authority that signs a certificate for each coordinator | The game key could stay off the coordinator's machine; one key for many coordinators | The coordinator must know the names clients use, so a certificate needs every host name and address; it adds a chain check to what the client trusts |

**Proposed:** pinning the game key itself, ECDSA P-256, the file names, and the hex of the `SubjectPublicKeyInfo` as the public half's form.

## Join codes

A player [taking in friends](roles.md#taking-in-friends) on the local network serves the API with a key of its own, and shows a join code a friend types or pastes into `--join`:

```text
192.168.1.20:51234/k3vq-9xme-2hdp-7wta
```

The address and port of the host's coordinator, a `/`, and the key's fingerprint: the first 80 bits of the SHA-256 of its `SubjectPublicKeyInfo`, as 16 digits of Crockford's base 32 in four groups. `placewright_http::JoinCode` reads and writes it; reading takes either case, with or without hyphens, and `i`, `l` and `o` as `1`, `1` and `0`.

A client given a code trusts the coordinator only if its certificate holds a key with that fingerprint, and checks the handshake's signature with that key, as for a game key (`KeyPin::Fingerprint`). Another key is refused in the same words. Making a key that matches a given fingerprint takes about 2^80 tries, which is out of reach; 80 bits keeps the code short enough to read out. The host's own client pins the whole key. Guests then log in with their guest keys, and the [build id](tickets-and-build-id.md#the-build-id) is checked as for any coordinator.

A friend's client has no game key of the game's own here: a hosted game's key is the host's, made by the host's copy of the game, so a code is all a friend needs. A code from a copy of another game, of the same build, is not told apart: the friend plays the host's place with their own client content.

**Proposed:** the code's form, 80 bits, Crockford's base 32, and a code as the only way a friend learns the key.
