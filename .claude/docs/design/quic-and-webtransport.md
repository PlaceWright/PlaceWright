# QUIC, WebTransport and the browser's side

Part of the [headless core design](../core-design.md): the QUIC transport, WebTransport on the same endpoint, certificates and addresses, and the browser's own WebTransport.

## QUIC

`placewright-quic` is the transport over QUIC, through `quinn`, and a game server's WebTransport for browsers on the same port, through `wtransport` ([below](#webtransport)). It is native only: the browser client reaches the same server through the browser's own WebTransport. **Proposed:** the reliable stream's framing and its four bytes, the datagram limit, the close exchange, the timings, and keeping the `ring` provider; the certificate is marked on its own below.

| Type | Is |
|---|---|
| `QuicListener` | A game server's end, for native clients and browsers. `bind(local socket address, &ServerIdentity, QuicConfig)`, such as `127.0.0.1:0` for a port the system chooses; waits until the endpoint is ready. `address()` is what a client connects to, as of the last accept; `address_for(host)` the same through another host name, for a listener bound to every interface, with the certificate presented now. `renewals()` is told the hash of each new certificate. `accept_quic()` gives the concrete type |
| `QuicConnector` | A native client's end. `connect_quic(address)` returns a connection at once, in `Connecting` |
| `WebTransportClient` | A native client that reaches a server as a browser does, over WebTransport, trusting the hash by a browser's rules. For tests and tools; `connect_web(address)` |
| `QuicConnection` | One end of a connection, native or WebTransport. `Send`. `path_max_datagram()` is what the path took when it opened |
| `ServerIdentity` | A certificate and its private key; `generate()`, `generate_for(lifetime)`, `hash()` |
| `QuicConfig` | The timings and the certificate's lifetime and renewal, below. Tests shorten them |
| `Dialer` | The [relay's](websocket.md#the-relay) end: connections to game servers on a runtime of the caller's, from one endpoint, each a `RelayEnd` with async calls |

**Threads.** Each endpoint has a thread of its own, `placewright-quic`, which owns a current-thread `tokio` runtime and the `quinn` endpoint: one for a listener and every connection it accepts, and one for each client connection. The two clients, native and WebTransport, share all but how they reach the server, in the crate's `client` module. The caller's side never touches `tokio`, as with the [SQLite store](data-store.md#the-sqlite-store). A connection's handle and its tasks share a mutex holding its state and the `Inbox` of what has arrived; `recv` takes from it, which wakes the reading task if it waited for room, and `state` reads the state. A send is checked for size and then put on a channel to the connection's task, which writes it to the stream or sends the datagram. Sends made while connecting wait on that channel until the connection opens. A listener's `bind` is the one call that waits, as a store's `open` does: until the socket is bound and the endpoint made, so a port that cannot be used is an error of `bind`.

**The reliable channel** is one two-way stream, opened by the client, which first writes four bytes, `PWR1`, so the server sees the stream before the client has anything to say. Each message is its length as a `u32`, little-endian, then its bytes. The stream carries messages, not frames, so that any bytes sent arrive as sent, a damaged frame included, as on the loopback. A length over the frame's limit closes the connection with `PROTOCOL`. The server takes no other stream and the client none at all. `placewright_transport::stream` holds the layout, the preamble and `StreamDecoder`, which cuts messages out of whatever pieces arrive, so the native ends and the browser read the stream with the same code.

**The unreliable channel** is QUIC datagrams, one message each. `max_datagram_size()` is `QUIC_MAX_DATAGRAM`, 1100 bytes, fixed, so a message that fits once always fits. On a path of QUIC's smallest packet size, 1200 bytes, `quinn` with its 8-byte connection ids takes a datagram of 1162; the rest is margin for a peer's longer connection ids (up to 20 bytes) and for the session id a WebTransport datagram carries in front. A datagram that cannot be sent is lost, as a datagram may be.

**Accepting.** The server's TLS offers two protocol names. The listener reads which one the client chose as soon as the handshake knows it: `placewright/1` is a native client, and `h3` a browser, whose path goes to `wtransport` ([below](#webtransport)); any other is refused. A native connection is handed out once the handshake is done and the client's stream has arrived with its four bytes; a connection that does not get that far within the connect timeout is closed. Until the protocol is known the endpoint grants every connection a browser's streams, two two-way and three one-way, so a native client is granted more than its one stream; it opens no other, and one it opened would only be left unread. Dropping the listener stops it taking connections and closes those not yet accepted, with code 0; those accepted carry on, and the port is freed when the last is dropped.

**Closing.** A close is a short exchange, so that nothing sent before it is lost: the closing end's state is `Closed` at once; its task finishes its stream after what is queued; the other end, having read everything, finishes its own; and the closing end, having read that, closes the connection with the code and the reason. It waits at most the linger for the other end. An end's state turns to `Closed` only after its stream has been read to the end, so whatever arrived before the close is in the queue first. Dropping a connection closes it with code 0. Dropping the last handle of an endpoint, the listener and its connections or a client's one connection, waits for its closes and the endpoint's last packets, so that a process that exits next has said goodbye: a round trip or two when the other end answers, at most three lingers when it does not. A reason too long for one packet is cut short.

**Timings**, as named constants and the default `QuicConfig`:

| Constant | Value | Is |
|---|---|---|
| `IDLE_TIMEOUT` | 10 s | A connection that hears nothing for this long closes with `TIMED_OUT`. The smaller of the two ends' values holds |
| `KEEP_ALIVE_INTERVAL` | 2 s | How often a connection with nothing to send proves it is alive |
| `CONNECT_TIMEOUT` | 5 s | How long a connect waits for an answer before it closes with `UNREACHABLE`. A server waits as long for a client's stream |
| `CLOSE_LINGER` | 1 s | How long a closing end waits for the other to finish reading |
| `CERTIFICATE_LIFETIME` | 10 days | How long a certificate the listener makes is valid, from an hour before it is made |
| `CERTIFICATE_RENEWAL` | 7 days | How long the listener presents a certificate before it makes the next |

**Limits.** What waits to be read, and when an end is too far behind, is the same [for every transport](transport.md#when-an-end-does-not-keep-up); `QuicConfig::for_players` has a game server's numbers. Of QUIC's own:

- At most 1.25 MB of a connection's streams is under way or unread, all its streams together, so those nobody reads take no more. It is `quinn`'s own window for one stream, enough for 100 Mbit/s over 0.1 seconds. Of datagrams, 256 KiB.
- A listener holds the connections of the server's players and 128 more, or 1,000 where it is told no number of players. When all are held, one that nobody has joined over [gives way](#who-gives-way).
- Once 32 handshakes are under way, a client is first asked to show that its address is its own (QUIC's Retry), which costs it one round trip. Packets with made-up addresses so take no connection. The same is asked when every place is held, so that nobody gives way to a made-up address.
- At most 64 browsers' connections that opened and then granted the server no stream are held; `wtransport` gives no way to close one. While there are 64, no more browsers are taken over UDP, and they come by [WebSocket](websocket.md). **Proposed:** the number.

With all of them full at once, a client can make a server hold about 8 MiB: 2.1 of messages, 4 of one partly come, 0.5 of datagrams, and 1.5 inside `quinn`. **Proposed:** these numbers.

**Connecting to nothing** cannot fail at once over UDP: `connect` returns a connection in `Connecting`, and when nothing answers within the connect timeout it closes with `UNREACHABLE` and a reason naming the address. A host name is looked up on the connection's thread, preferring an IPv4 address; one that cannot be found closes the same way.

**Crypto.** TLS 1.3 through `rustls` with the `ring` provider, as the spikes used. `rustls` marks that provider deprecated because `ring` has no post-quantum key exchange; that needs `aws-lc-rs`, which brings a C build of its own.

### Who gives way

One machine could hold every place kept for those who are joining, and keep all others out. So a full listener refuses nobody while anyone waits: the newcomer is given the place of a connection that **waits**, which is one nobody has joined over yet. Of the networks that hold waiting connections, the newcomer's counted in, it is taken from the one with the most, and there from the one that has waited longest. Its client hears `UNREACHABLE`, "too many are joining this server at once: try again". `placewright_transport::Places` holds the rule. Only when every place is a joined player's is a newcomer refused.

- **It is no limit on an address,** since many honest players may share one. A server full of players behind one address works, and a class that joins at once is let in: an honest client joins within about one round trip of connecting, so it seldom waits long enough to be the oldest. A joined player never gives way.
- **A network** is an IPv4 address, or the /64 of an IPv6 address, which a provider gives one customer whole.
- **An address that is not proven** counts as one network with all others like it, so packets in somebody else's name are not counted as theirs.
- **Players the coordinator carries** all come from its address, and so count as one network. They join as fast as others, and the coordinator [looks after its own places](websocket.md#the-relay) by the players' addresses.
- **What is kept** is of live connections alone, so it is bounded as they are and forgets each with its connection.

### WebTransport

A browser reaches a game server on the same UDP port as a native client, through `wtransport` 0.7 with its `quinn` feature, over the endpoint the listener owns, as [the spike](../spikes.md#webtransport-and-quic-on-one-endpoint) did. A browser's connection is HTTP/3 (`h3`); once `wtransport` has accepted its session, the session is a `QuicConnection` like a native one, and the game server cannot tell them apart.

- **Accepting.** The listener hands the connection's `Connecting` to `wtransport`, which completes the handshake, HTTP/3's settings and the session's request. Every request is accepted, whatever its path and its origin: the [ticket](tickets-and-build-id.md#tickets) is what lets a player in, as it is for a native client. The session's first two-way stream, opened by the browser, must start with `PWR1`. A browser that does not get that far within the connect timeout is dropped, and its connection is closed, unless `wtransport` keeps its own hold on it, as it does of one that grants no stream ([limits](#quic)).
- **The reliable channel** is that stream, laid out byte for byte as the native one, its preamble included. Keeping `PWR1` costs four bytes once and gives one layout and one reader for both; it also tells a stream of ours from anything else a page might open.
- **The unreliable channel** is the session's datagrams. A session's datagram carries the session's id in front, one byte for a connection's first session, so the path takes one byte less than native QUIC's: 1161 at the smallest packet size, above `QUIC_MAX_DATAGRAM`, 1100, which stays the limit for both. Headless Chrome 159 reports a `maxDatagramSize` of 1211 on this machine, and a datagram of 1100 bytes crosses from the page to the server.
- **Closing.** The close exchange is the native one, with one more step: over WebTransport the closing end writes a **close record** last on its stream, before it finishes it: `0xFFFFFFFF` where a length would be, the code as a `u32`, the reason's length as a `u32` and the reason in UTF-8, cut on a character to at most 1024 bytes, as WebTransport's own close carries. A browser learns a code and a reason from a server only this way: WebTransport closes a session with a capsule on the session's request stream, which `wtransport` reads but cannot send, and a browser told of the connection's close instead sees only that it was lost. The server then closes the connection with the code, as natively. A browser that closes its session without a record, as a closing tab does, is heard through `wtransport` with the code and reason of its session's close; one whose stream ends with no record is a close with code 0, as a session's end with none is. HTTP/3's own codes are not ours: one that ends a connection with no record is 0 for `H3_NO_ERROR` and `PROTOCOL` for the rest.
- **Codes.** A close code is a `u32` on both, so every code of the transport and of the game crosses as it is.
- **What it does not check.** The session's path and the page's origin. A server could refuse pages of other origins; nothing needs it while a ticket is what admits.

`wtransport`'s open issues, from the spike: memory a remote peer can make it take during session setup, which the connect timeout bounds in time but not in size; control-stream reads that are not safe to cancel, which the listener never cancels; and unknown HTTP/3 frames that close the connection. **Proposed:** the close record, keeping `PWR1` for browsers, and accepting any path and origin.

### Certificates and addresses

A game server makes a self-signed certificate when it starts (`ServerIdentity::generate`), and its address carries the certificate's SHA-256 hash. A native client accepts exactly the certificate with that hash, whatever name and dates it holds, and still checks the handshake's signature with that certificate's key, so only the holder of the key can answer. There is no mode that trusts any certificate. The certificate is an ECDSA P-256 key valid from an hour before it is made for `CERTIFICATE_LIFETIME`, 10 days, which is what a browser asks of a certificate it is given by hash (`serverCertificateHashes`: ECDSA P-256, valid now, for at most 14 days in all), so the same certificate serves WebTransport. A browser, unlike a native client, also refuses it once its dates have passed.

A QUIC address is `quic://<host>:<port>/sha256:<hash>`: the host a name, an IPv4 address or an IPv6 address in brackets; the port not 0; the hash 64 hexadecimal digits, either case. For example `quic://127.0.0.1:50123/sha256:9f86d0…` (64 digits in full). An address without a hash does not parse. A `?relay=<pass>` after it is the way through [the coordinator](websocket.md#the-relay), and no part of what QUIC reads. This is what a launcher puts in a `ServerAddress`, from `QuicListener::address` or `address_for`. `QuicAddress` and `CertificateHash` are in `placewright_transport::address`, which is client-safe, so the browser client reads the same form.

**One address for both kinds of client. Proposed.** A browser derives what it needs from the same address: the URL `https://<host>:<port>/` (`QuicAddress::webtransport_url`) and the hash's 32 bytes as its `serverCertificateHashes`. The other way, two addresses in the answer, would carry the same host, port and hash twice.

**Renewal.** The listener makes a new certificate every `CERTIFICATE_RENEWAL`, 7 days, and presents it to every connection from then on; a connection already open keeps the one it was made with, whatever its dates, since TLS checks a certificate only in the handshake. The new hash is a new address: `renewals()` tells the `place` command, which writes the [control line](server-executable.md#the-launchers-control-lines) `address` again; the launcher's reader takes it as where that server is now, `RunningServer::address` and the launcher's `servers` give it, and the coordinator takes it at its next `poll`, which every join makes first. So a join is answered with the certificate presented now. A server run by hand writes the new address on standard error. **Proposed:** the 7 days, which leave three before the certificate ends for a clock or a coordinator that is behind.

A client given the old address in the moment around a renewal, between the server making the certificate and the coordinator's next poll (about 20 milliseconds), or holding an answer while it connects, finds the server presenting the new certificate, and its connection closes with `HANDSHAKE_FAILED`; joining again gives the new address. A server presents one certificate at a time, and a client names none in its handshake for the server to choose by, so the old one cannot be kept for a grace period.

The choice and its alternatives:

| Way | For | Against |
|---|---|---|
| Self-signed, hash in the address (chosen) | Nothing to set up; works with no domain name; the coordinator already hands the client the address with the ticket, so the hash travels on a channel the client trusts; browsers accept the same certificate by hash | The address is long. A certificate lives as long as the server process, and a browser refuses one past 14 days |
| A certificate from a public authority, checked against the system's roots | What browsers and clients trust everywhere; the address is a plain host and port | Needs a domain name and renewal; nothing for a developer hosting from home |
| A private authority of the developer's, its certificate given to clients | One trust root for many servers | Clients must be given and keep it; browsers will not take it without installing it on the machine |
| Trust on first use | No hash to carry | The first connection is unprotected; a changed certificate needs a rule for what to do |

What later slices need:

- **Across machines (M6 slice 7).** The listener binds every interface and the launcher writes the address with the host clients reach it by, through `address_for`. The hash way works unchanged across a network. A game server needs no authority's certificate, even where the coordinator has one.
- **Browsers (M7).** A browser needs the page's origin to be secure, and either an authority's certificate for the server's name or, as here, a hash with a certificate of at most 14 days, which renewal keeps current however long the server runs.

## The browser's side

`placewright_transport::web`, built for `wasm32` only, is the browser client's transport: `WebTransportConnector` and the `WebTransportConnection` it gives, behind the same traits, over the browser's own `WebTransport`. Its bindings to the browser's objects are declared in the module with `wasm-bindgen`, so it needs no unstable `web-sys` feature; the browser's promises run with `wasm-bindgen-futures`' `spawn_local`, and what arrives waits in an [`Inbox`](transport.md#when-an-end-does-not-keep-up) for `recv`, and the page reads no more of the stream while that is full. It is not `Send`. The [browser client](browser-client.md) connects through it.

What a browser client does, step by step, as the browser client does it and as a check page does it again in plain JavaScript (`crates/server/tests/browser/check.js`):

1. **Log in and join.** From a page on a secure origin, `POST /v1/join` to the coordinator with a `ToCoordinator::Challenge` [frame](transport.md#the-frame) (`application/octet-stream`), then with a `ToCoordinator::Join` carrying the guest's proof: an Ed25519 signature of `proof_message` with the [guest's key](identity.md). WebCrypto's Ed25519 does it in Chrome 159; the browser client signs in its module. The answer's `Joined` holds the server's `quic://` address and the ticket.
2. **Open the session.** `new WebTransport("https://<host>:<port>/", { serverCertificateHashes: [{ algorithm: "sha-256", value: <the 32 bytes of the address's hash> }] })`, and wait for `ready`. A hash that is not the server's fails `ready` (`Opening handshake failed`), and so does a server that does not answer: the browser does not tell the two apart, and the module closes with `UNREACHABLE` for both, after at most `CONNECT_TIMEOUT_MS`, 5 seconds.
3. **Open the stream.** `createBidirectionalStream()`; write `PWR1`, then each message as its length (`u32`, little-endian) and its bytes. Writes are queued by the stream in order, so none is awaited. Messages sent while connecting are written once the stream is open.
4. **Join the game server.** The first message is `ToServer::Join` with the build id and the ticket; the server answers with the tree and then `LocalPlayer`, as for a native client. The client gives it `LET_IN_LIMIT`, 20 seconds from the join sent; see the browser client's [time limits](browser-client.md#time-limits).
5. **Read.** The stream's chunks go through `StreamDecoder` with close records allowed. Datagrams are `datagrams.readable`, one message each; send them on `datagrams.writable`, at most 1100 bytes. Set `outgoingHighWaterMark` first (64 here): at its own 1 the browser takes the next datagram only once the page hears that the last has gone, which a page busy drawing does later than it sends, so each is later than the one before. At most 2 are with the browser unanswered (`HANDED` in `web.rs`), and one that has waited here for 0.1 seconds is dropped.
6. **Close from the browser.** Write the close record and close the writer (the stream's end), wait until the server's stream ends, at most `CLOSE_LINGER_MS`, 1 second, then `close({ closeCode, reason })` on the session.
7. **Closed by the server.** The server's stream ends after its close record: everything it sent is queued, the state turns `Closed` with the record's code and reason, and the writer is closed in answer. A session that ends with no word on the stream (`closed` rejects) is a lost connection, closed with `TIMED_OUT`.

The checks of [M7 slice 3](../roadmap.md#m7-browser-client-l) are `crates/server/tests/browser.rs`, ignored by default and run by `bash scripts/browser-check.sh`, which first builds the browser client with `scripts/build-web.sh` and a client pack of the engine's assets with `placewright pack`, and names their folders in `PLACEWRIGHT_WEB` and `PLACEWRIGHT_PACK`; it needs Chrome (`PLACEWRIGHT_CHROME` names it if it is not where Chrome usually is) and the WASI SDK. Each starts `run` with `--plain-http` on `127.0.0.1`, which a browser counts as a secure origin, and `--web-root` holding a page, opens the page in headless Chrome with a profile of its own under the target folder, and reads the page's console from Chrome's log.

- **The protocol, in plain JavaScript.** Two guests join with tickets; one's movement reaches the other as datagrams; a datagram of 1100 bytes reaches the server; a join with no ticket is closed with `TICKET_MISSING` and its reason, carried in the close record; a wrong hash is refused.
- **The browser client.** The game server runs the Baseplate fixture in `fixtures/places/01-baseplate`, or the file `BASEPLATE` names, and a small place where neither is there. `client-check.html` holds the client's own page, `index.html`, in a frame, with WebGPU allowed, and the pack in `pack` beside it. It waits until the client has joined and has instances from the server, then until 120 frames later every image the picture names has come from the pack, and until the loading screen has gone; it prints how long after the player was let in the first whole frame was presented, and fails over 3 seconds. It reads the canvas through the page's `snapshot`, checks the picture is not nearly one colour, and calls `leave`. The test writes the picture to `<target>/tmp/browser/client/browser-client.png`: with the Baseplate it shows the sky, the baseplate, the spawn location and the player's own character.

Two more join from a page on a second origin, and see a coordinator that cannot be reached turn into a fault; they are described with the [browser client](browser-client.md#input).

Each passes only if its page finishes and the coordinator's log shows each user given a ticket, let in by the game server (`user <id> joined`) and leaving. `scripts/check.sh` runs neither, so the checks pass on a machine without Chrome; a CI runner would also need Chrome's sandbox to start there.
