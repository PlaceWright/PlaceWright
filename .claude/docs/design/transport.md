# The transport

Part of the [headless core design](../core-design.md): the transport interface, the frame, the loopback and the checks every transport passes. QUIC and WebTransport are in [quic-and-webtransport.md](quic-and-webtransport.md), and the WebSocket and the choice between them in [websocket.md](websocket.md).

`placewright-transport` carries messages between a client and a game server. It knows nothing of the core.

## The interface

Every call returns at once: a send queues bytes, and the frame loop drains what has arrived. Nothing assumes threads, files, sockets or an async runtime, so QUIC (`quinn`), WebTransport (`wtransport`) and the browser's own WebTransport can sit behind it.

| Trait | Methods |
|---|---|
| `Connection` | `send(channel, &[u8])`, `recv(channel) -> Option<Vec<u8>>`, `state()`, `close(code, reason)`, `max_datagram_size()`, `remote_address()`, `is_closed()` |
| `Listener` | `address()`, `accept() -> Option<Box<dyn Connection>>` |
| `Connector` | `connect(address) -> Result<Box<dyn Connection>, ConnectError>` |
| `MessageConnection` | `send_message(channel, &M)`, `recv_message::<M>(channel) -> Option<Result<M, FrameError>>`; implemented for every `Connection` |

- **Channels:** `Reliable` delivers every message once and in order (a stream). `Unreliable` may lose or reorder and takes at most `max_datagram_size()` bytes (datagrams).
- **State:** `Connecting`, `Open`, or `Closed` with which side closed, a code (0 is normal) and a reason, as QUIC and WebTransport both carry. Once closed, sends fail; messages that arrived before the close can still be received. Dropping a connection closes it.
- **Addresses** are strings the transport parses. A game server's is the `QuicAddress` in `placewright_transport::address`, which native clients and browsers both read; see [certificates and addresses](quic-and-webtransport.md#certificates-and-addresses).
- **Errors:** a connect fails at once only for an address that does not parse (`InvalidAddress`) or, on the loopback, a name nobody listens at (`Refused`); a network transport finds out later and closes the connection. A listen fails with `InvalidAddress`, `AddressInUse` or `Failed` with why.
- **Close codes of the transport's own**, in `placewright_transport::close`, sit at the top of the `u32` range so they never meet an application's codes, which count up from 1: `UNREACHABLE` (nothing answered the connect in time, or it was refused), `HANDSHAKE_FAILED` (a certificate that does not match, or another protocol), `TIMED_OUT` (the other end stopped answering) and `PROTOCOL` (the other end broke the transport's rules). A close the transport makes itself counts as this end's (`Side::Local`), except one the other end's transport made.
- The traits do not require `Send`, because the browser's objects cannot cross threads; the loopback is `Send`.

## The frame

Every message crosses as one frame. A connection carries one message type, usually an enum, whose `Message` impl gives each variant a kind byte and writes and reads its payload through `Writer` and `Reader` (little-endian numbers; a string or byte run is a `u32` length, then the bytes; a `varint` is a number in as few bytes as it takes, seven bits in each).

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | Protocol version, 1 |
| 1 | 1 | Message kind |
| 2 | 4 | Payload length `n`, `u32` little-endian, at most 16 MiB |
| 6 | `n` | Payload |
| 6 + `n` | 4 | CRC-32 (IEEE) of every byte before it, little-endian |

The receiver checks, in order: the length (`Truncated`, `TrailingBytes`, `TooLarge`), the checksum (`Checksum`), the version (`Version`), then the kind and payload (`UnknownKind`, `Payload`, including bytes left over). Each is a `FrameError`; the frame is dropped and the connection carries on. `frame_len` reads a header's length, for cutting frames out of a stream.

The first messages are `Control`: `Hello { build_id }`, `Ping { sequence }`, `Pong { sequence }`, kinds 1 to 3. A game connection does not send `Hello`: its [build id](tickets-and-build-id.md#the-build-id) goes in its `Join`.

## The loopback

`LoopbackNetwork` is one in-process network of named listeners: `listen(name)`, `connector()`, `connect(name)`. Every message crosses as a copy of its encoded bytes, so the two ends share no Rust value and a replication bug shows in single player. A connection opens at once, loses nothing and keeps order on both channels, and refuses a datagram over 1200 bytes. Dropping a listener frees its name and closes the connections it has not accepted.

## When an end does not keep up

An end that sends faster than the other reads must not fill its memory. Each end keeps what has arrived in an `Inbox` (`placewright_transport::inbox`), the same over every transport, which counts each message's bytes and 64 more. **Proposed:** every number here; the rules follow from the channels.

| What waits | At a game server, for each client | At a client | At the [relay](websocket.md#the-relay), each way |
|---|---|---|---|
| Reliable messages before no more is read | 1 MiB | 64 MiB | 1 MiB |
| Datagrams before the oldest is dropped | 512 KiB | 4 MiB | 512 KiB |
| The largest reliable message | 2 MiB (`LARGEST_FROM_CLIENT`) | 16 MiB | as at the end it goes to |

- **Reliable messages are held back and never dropped.** An end whose inbox is full stops reading its stream, so QUIC's flow control, or the WebSocket's [window](websocket.md#the-channels-on-one-socket), leaves the rest with the sender. It reads on as soon as there is room. Roblox documents the same for a client past a remote's rate: the server takes the rest later, in order.
- **Of datagrams the oldest goes,** since they cannot be held back, and a later movement says more than an earlier one.
- **The channels do not hold each other up.** Over QUIC and WebTransport, datagrams, keep-alives, the round trip, a close by this end and everything sent the other way go on while the reliable stream is held. A close by the other end is heard once what came before it has been taken. A WebSocket has one window for both channels.
- **A longer message than is taken** closes the connection with `PROTOCOL` as soon as its length is read. A client never sends one: it refuses a remote's arguments or teleport data over 1 MiB itself.
- **An end that does not read what it is sent** is closed with `TIMED_OUT`, "the connection is too slow for the game", once more than 16 MiB waits for it and the message being sent has waited for 2 minutes. A large place is much at once and a poor path is late, so neither alone counts.
- **On the loopback** nothing can hold a sender back, as what it kept would be in the same memory. Datagrams are dropped as elsewhere, and a connection closes with `TIMED_OUT` once 1 GiB waits at one end.

A game server also shares its turn out. It takes at most 2048 messages and 1 MiB of each channel of a client in a turn, and the rest in the next, in order, so a client that sends without end costs the others little. What a client calls [beyond its rate](remotes.md#what-a-client-may-do-to-the-server) also waits with the client. A connection nobody has joined over in 20 seconds is closed with `JOIN_FAILED`. How many connections there may be is in [quic-and-webtransport.md](quic-and-webtransport.md#who-gives-way).

**What cannot be read.** A message a joined client sends that does not decode is dropped. After more than 32 in a minute the connection is closed with `PROTOCOL`, "the server could not read what this copy of the game sent". Only a client of this very build is let in, and it sends none. **Proposed:** the number.

**Lines of the log a client causes** are a few a minute for each user and kind, and then counted: when the minute is over the log says how many were left out. So nobody fills the log, or uses up [what a game server may write](admin-panel.md#the-log) and so hides the lines of others. `placewright_server::quiet` holds the rule. **Proposed:** every number.

| Lines | Written in a minute |
|---|---|
| A message, remote call or teleport data that cannot be read or is refused; a join | 5 of each for a user |
| A ticket, a refused join, a player who joined or left, at the coordinator | 5 of each for a user; of tickets and refusals also 300 for a network |
| A game server out of reach for a player's WebSocket | 5 for a server |
| An agent that was refused | 5 for a network |
| No port free for a game server | 1 |
| An error of a script | 100 for each line of a script, each cut at 16 KB |

What a game's scripts print or warn of is not limited, as it is the game's own to choose.

An honest client meets none of this. It sends a few messages a frame; a server that stands still for seconds, or in a debugger, has what came meanwhile waiting, the last of the datagrams included, and a client that is held back loses nothing.

## Lag

`Lagging::between(listener, lag, clock)` wraps a listener of any transport, so that what its connections carry takes `lag` longer there and back, half each way and in order, and the round trip it tells the server has it too. It is for [`placewright-cli dev --lag`](dev-runner.md#lag); a hosted game never has it.

## The checks every transport passes

`placewright_transport::conformance` holds them; `transport_conformance!(fresh pair)` makes a test of each, where a `Pair` is a listener and both open ends of one connection it accepted. The transport crate runs them on the loopback; a crate with another transport turns on the `conformance` feature for its tests and runs them too. They wait for a message by polling with a short sleep, which only a test may do.

Every transport: carries messages both ways on both channels as the exact bytes sent; keeps the channels apart; hands over a damaged or truncated frame for the frame layer to reject, and carries on; keeps the order of 1000 reliable messages; carries a 4 MiB reliable message whole and refuses one over the frame's limit; delivers a datagram of exactly `max_datagram_size()` bytes and refuses one byte more with `TooLarge`, where that size is at most the loopback's 1200; delivers everything sent before a close, then the close's code and reason, at the other end, after which sends fail; and closes the other end with code 0 when one end is dropped.
