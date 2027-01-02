# The WebSocket route

Part of the [headless core design](../core-design.md): how a player whose network, or whose server's proxy, carries no UDP reaches a game server, and how a client chooses its route. The routes over UDP are in [quic-and-webtransport.md](quic-and-webtransport.md).

A client reaches a game server straight over QUIC, or WebTransport in a browser, wherever that gets through. Where it does not, a WebSocket through the coordinator carries the same two channels: it goes to the port the player joined at, so a proxy that carries HTTPS and WebSocket, such as Cloudflare, or a network that blocks UDP, is enough. QUIC is the route the game is tuned for. Everything here but what the owner decided (the route, that it is chosen by itself, [whom a client trusts](http-api.md#whom-a-client-trusts), Locked Down off by default, and [the warning](#telling-the-host)) is **Proposed.**

## The relay

The coordinator carries the player. It opens an ordinary QUIC connection to the game server, holding it to the certificate hash the server was started with, and passes each message across. So a game server has no new listener and cannot tell a carried player from another; an agent on another machine needs nothing new; and the hop between the machines is encrypted and authenticated. `crates/server/src/coordinator/relays.rs` offers and opens relays, and `placewright_websocket::carry` runs one, on the API's thread.

The other ways: a WebSocket listener in each game server would need a TCP port for each and a certificate on every machine, and a proxy would need a name for each; passing raw bytes to such a listener would still need one.

**The pass.** Every answer to a join or a teleport gives the server's address with a pass after it: `quic://<host>:<port>/sha256:<hash>?relay=<32 hex digits>` (`placewright_transport::address`). A client that takes the WebSocket opens `GET /v1/play/<pass>` at the coordinator it asked. So:

- Nobody opens a relay whom the coordinator has not given a seat. A pass is random, good once, for 30 seconds, for one user and one game server.
- A client names no address. The coordinator chose where the relay looks when it made the pass.
- Nothing tells the client an address the host did not give. The QUIC address offered carries [`server-host`](../hosting.md#starting-the-server-by-hand) as ever; the relay looks for a server of `run` on this machine, and for an agent's at its `server-host` and at the address the agent joined from, and says neither to the player. A relay that fails says only that the server cannot be reached; the log has the addresses.
- The log leaves the pass out.

**Limits.** At most 1,000 relays at once and 4 of one user. When all are held, one that nobody has joined over gives way, by [the rule of a listener](quic-and-webtransport.md#who-gives-way); the player's address is the connection's, or what a proxy added to `X-Forwarded-For` where the coordinator serves plain HTTP; a WebSocket message of at most 32 KiB; a client that sends no first message within 10 seconds is closed. A request that is no WebSocket is answered 426, an unknown, used or expired pass 403, one more of a user's or one with every relay a player's 503, and a server out of reach 502. The game server is reached before the WebSocket opens, so one that opens can be played over.

**Origins.** A browser says whose page asks. A page of the coordinator's own origin may, by its `Host` or by a proxy's `X-Forwarded-Host`, and one of [`--allow-origin` or `--page-origin`](http-api.md#pages-from-another-origin); any other is answered 403. A request with no `Origin`, as the native client's, is let through: the pass is what admits.

**Stopping.** The coordinator stops its game servers before its relays, so a carried player hears why the server closed.

A game server uses the address a connection comes from only to choose [who gives way](quic-and-webtransport.md#who-gives-way) among those not yet joined, where every carried player counts as of one network.

## The channels on one socket

`placewright_transport::mux` is the layout and its rules, with no socket and no clock, so the native client, the relay and the browser share it. Each WebSocket message is binary, at most 16 KiB as sent, and holds records:

| Record | Holds |
|---|---|
| Piece | The next bytes of the reliable stream, laid out as [QUIC's](quic-and-webtransport.md#quic) is: the same lengths, the same close record |
| Datagram | One unreliable message |
| Arrived | How many socket messages the sender of this record has taken in all |
| Beat | Nothing: sent after 2 seconds of silence, well inside a proxy's idle limit (Cloudflare's is about 100 seconds), and answered |

An end that hears nothing for 10 seconds closes with `TIMED_OUT`, as over QUIC. These are messages of ours, not WebSocket's pings, which a page can neither send nor see. The WebSocket's own compression is not offered.

**Falling behind.** TCP delivers everything in order, so what is old holds up what is new, and a proxy takes bytes off the sender's hands long before the player has them. So each end bounds what is on its way by what the other says has arrived:

- **A window** of bytes sent and not yet arrived, 64 KiB at first and from 4 KiB to 1 MiB. It grows while what is sent arrives promptly and shrinks once arrivals take over 80 milliseconds longer than the path's own time. Every so often it is let empty, so that the path's own time is measured with no queue in it.
- **Unreliable messages** wait only while the window is full. One that has waited 100 milliseconds is dropped, and past 64 KiB of them the oldest is.
- **Reliable messages** are never dropped, and take turns with the others. A backlog that passes 64 MiB, or that has not moved in 60 seconds, closes the connection.

**A receiver that does not keep up** uses the same window: while it has [enough waiting](transport.md#when-an-end-does-not-keep-up) it says nothing of what arrives, so the sender stops once its window is full, and both go on sending the other way. An end that sends more than the largest window all the same is closed with `PROTOCOL`. One held back for 60 seconds on end closes, by the rule above.

This holds in both directions. The relay takes reliable messages from QUIC only while less than 1 MiB waits for its player, so QUIC's own limits hold the rest back at the game server, and the unreliable messages are dropped at the relay. It holds the player back while 1 MiB waits for the game server. It takes no larger message from a player than the game server does. Over a path carrying a quarter of what is sent, datagrams arrive at most 0.35 seconds old and stay so, and the path is used to about 99%; `crates/transport/src/mux.rs` measures it over simulated paths and `crates/websocket/tests/relay.rs` through a slow, a stalled and a cut TCP proxy.

**The ping.** `Player:GetNetworkPing` is the way from end to end, and a carried connection has two hops. The relay tells each end how long the other hop takes, by a record on the reliable stream (`stream::hop_record`), and each adds it to its own.

## Choosing the route

`placewright_transport::routes::RoutedConnector` holds two connectors behind the `Connector` trait, so nothing above the transport knows there are routes. It gives one connection, which becomes the first of the two that opens:

- QUIC starts at once. If it is not open in 1 second the WebSocket starts too, and the first to open wins. If QUIC fails, the WebSocket starts at once.
- The other is closed. Neither is given a message before one has won, so the ticket goes over the winner alone.
- If both fail, the connection closes with QUIC's reason and the WebSocket's.
- **It remembers** which route won with each coordinator. Where that was the WebSocket, both start at once, and the WebSocket is not taken until QUIC has had 0.3 seconds. So a later join or teleport waits hardly at all, and a firewall that has been opened is noticed at the next join. The native client keeps it in its save folder, as `route-<coordinator>`, and the page in `localStorage`, as `placewright.route`.
- It never changes route in a game. A lost connection is a lost connection, and joining again chooses again.
- A browser with no WebTransport fails that route at once, and plays over the WebSocket.

**To force one,** for finding what is wrong: `--route quic` or `--route websocket` on the player, and `?route=quic` or `?route=websocket` in the page's address. Each client writes which route it took.

A [friend's game](roles.md#taking-in-friends) offers no relay: the player that hosts it serves QUIC alone.

## Telling the host

A game server tells its coordinator of each player let in (`ServerNotice::Joined`), and the coordinator knows which of them it carries. It logs `user <id> joined game server <id> over QUIC`, or `over WebSocket`; WebTransport counts as QUIC.

When at least 3 different players, and three quarters or more of the last 20 to come to a machine, came by WebSocket, it warns that QUIC is not getting through to that machine: that the game is less smooth for them, which UDP ports to open on the firewall and forward on the router (from `--server-ports`, or to set it), and that this is expected behind a proxy. One player on a bad network is no such pattern. It warns at most every 6 hours for each machine, names an agent's machine by its number and host, and says nothing with `--no-quic-warning`. `crates/server/src/coordinator/routes.rs` holds the rule.

## The native client's end

`placewright-websocket` is over `tokio-tungstenite`, with its handshake alone: the TLS is the client's own, made by [`HttpsClient`](http-api.md), so a WebSocket is trusted exactly as the requests are. The relay's end takes over the connection `axum` was served on, through `hyper`'s upgrade. The browser's end, `placewright_transport::web_socket`, is the browser's own `WebSocket`, its bindings declared as [WebTransport's](quic-and-webtransport.md#the-browsers-side) are.

## Checks

- Both ends pass the [conformance checks](transport.md) through a relay (`crates/websocket/tests/conformance.rs`).
- `crates/server/tests/relay.rs` carries players to a server of `run` and to an agent's, over HTTPS, with a public certificate and over plain HTTP, and has a used pass, a made-up one, an address in place of one and pages of other origins refused.
- `crates/player/src/tests/network.rs` joins with UDP that gets through, that is swallowed and that is refused.
- `bash scripts/browser-check.sh` plays in Chrome over the WebSocket, on a page told to and on one with no WebTransport.
- The [public demos](../release.md#the-demos) are behind Cloudflare's proxy. Chrome and the Windows client have each played there over the WebSocket.
