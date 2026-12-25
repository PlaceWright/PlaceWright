# The roles

Part of the [headless core design](../core-design.md): the role traits, their ids, the coordinator, its link, the launcher and the player's wiring. The other roles' parts have files of their own; see the [index](../core-design.md#topic-files).

`placewright-roles` holds four of the [roles](../project-overview.md#roles) as traits, the plain data they exchange, and an implementation of each that lives in the caller's process. It also holds [messaging and the memory store](messaging-and-memory-store.md), which stand behind two of the services. The transport is its own crate. A tier is a wiring of the roles made once at startup; code after startup holds a `dyn` role and cannot tell which implementation it has.

The crate is client-safe and depends on nothing. An implementation that needs a file, a thread, a socket or a process lives in a crate that is not client-safe. What those crates share is in `placewright-native`, which is not client-safe either: `worker`, a store's or the user records' thread and the caller's side of it, and `files`, which reads and writes files, makes folders and keeps a secret in a new file. `placewright_roles::hex`, which reads and writes hexadecimal digits, is for every crate.

The traits are synchronous and single-threaded, like the rest of the engine: no method waits, and none needs `Send`. An implementation that crosses a thread or a network does its waiting behind the trait. An answer that takes time is asked for in one call and collected by a later one, as the data store's is. This keeps the interfaces, and the client, free of `tokio`.

## Ids

| Type | Holds | Is |
|---|---|---|
| `GameId` | `u64` | One game: its places and their shared data. Every data key, registry entry and join carries it |
| `PlaceId` | `u64` | One place of a game |
| `UserId` | `i64` | `Player.UserId` |
| `ServerId` | `u64` | One running game server. The coordinator gives them out and never gives one twice |
| `ServerAddress` | `String` | Where a client reaches a game server. Only the launcher that made it and the transport that connects to it read it |

Game, place and server ids are numbers, as `game.GameId` and `game.PlaceId` are on Roblox. A place opened from a file is place 0 of game 0, as an unpublished place is there; a packaged game's are its project file's, which its [pack's index](../packs.md#the-index) holds.

A server also has a `JobId`, a random UUID, and a reserved server a `PrivateServerId`: scripts and teleports name servers by them, and never by `ServerId`.

## Coordinator

```rust
trait Coordinator {
    fn join(&mut self, request: &JoinRequest) -> Result<JoinAnswer, JoinError>;
    fn leave(&mut self, game: GameId, server: ServerId, user: UserId);
    fn asked(&mut self, game: GameId, server: ServerId, number: u64, ask: &ServerAsk);
    fn servers(&self, game: GameId) -> Vec<ServerRecord>;
    fn report(&mut self, report: &ServerReport);
    fn poll(&mut self);
}
```

- A `JoinRequest` is a game, a place and the user's `UserRecord`, as the [identity role](identity.md) gave it. A `JoinAnswer` is the server's id, its address and a [ticket](tickets-and-build-id.md#tickets) for the user's seat there, new with every answer.
- `join` answers, in order: the server of that place the user already has a seat in; the first server of that place with room, where the user gets a seat; a new server, started by a launcher. It fails with `UnknownPlace`, `NoLauncher` (`no machine can host a server of the game yet: try again later`) or `Launch`.
- `leave` is a game server's word that a user has left it. A server that empties is asked to stop and is marked `closing`, and takes no more players, as Roblox closes a server once it is empty. A developer can have a place keep its empty servers instead: `WhenEmpty::Keep`, set per place with `set_when_empty`, leaves the server running for the next players.
- `asked` is something a game server asks: a [teleport](teleports.md) of its players, a reserved server, or where a user is. It is answered through `tell` of the launcher that runs the server.
- `servers` lists one game's `ServerRecord`s: game, place, server, address, the users seated, the most it takes, and `closing`.
- `report` is a launcher's word that a server has exited, and the server is forgotten. Word of a server it does not know changes nothing, so the same exit may be told twice.
- `poll` asks every launcher what has exited, in case one could not say so itself, and forgets a launcher that does not answer, with its servers. It also takes each server's address anew from its launcher's `servers`, since a server can move, as a QUIC server does with each [new certificate](quic-and-webtransport.md#certificates-and-addresses). `join` polls first, so a server that has exited is never given out, and one that has moved is given out where it is now.

`InProcessCoordinator::new(issuer)` holds its launchers directly and signs tickets with the `TicketIssuer` it is given. `add_launcher` gives it one, at any time, as each [agent](server-executable.md#the-agent-command) joins; `add_place` makes a place of a game known, with the most players one server takes. A new server goes to the launcher running the fewest; one that answers `Full` or `Unreachable` is passed over for the next fewest, and the join fails with the last answer only when every launcher has given one. A server id is never given twice, even to a launcher that went quiet while it started the server. **Proposed:** fewest servers as the measure of load, and passing over a full or quiet launcher.

## The coordinator's link

A client does not hold a `Coordinator`: it holds what it may ask of one, through a link that never waits.

```rust
trait CoordinatorLink {
    fn ask_join(&mut self, game: GameId, place: PlaceId);
    fn poll_join(&mut self) -> Option<Joined>; // Result<(JoinAnswer, UserRecord), String>
    fn poll_left(&mut self, game: GameId, server: ServerId, user: UserId) -> bool;
}
```

- `ask_join` hands over a join, with this build's id and the link's login, and returns at once; `poll_join` returns the answers in the order asked, once each has arrived: the server and its ticket and who the login proved, or words for the player.
- `poll_left` is asked once the client's connection to its server has closed: whether the coordinator is done with the user's seat as far as the client can see. The game server tells the coordinator of the leave itself; this is only how long the client waits before it goes.
- `InProcessLink::new(coordinator, identity, login)` holds a coordinator and an identity role in the client's own process. An ask is [`admit`](identity.md)ted at once and its answer kept for the next poll; `poll_left` is true once the server has gone from the coordinator's list, or the user has left it and it is not closing.
- `HttpsCoordinator::new(client, guest key)`, in `placewright-http`, asks a coordinator elsewhere through [its API](http-api.md) on a thread of its own, `placewright-coordinator`: a challenge, then the join with the guest's proof. Its `poll_left` is true at once.

## Launcher

```rust
trait Launcher {
    fn start(&mut self, spec: &ServerSpec) -> Result<ServerAddress, LaunchError>;
    fn stop(&mut self, game: GameId, server: ServerId) -> Result<(), LaunchError>;
    fn tell(&mut self, game: GameId, server: ServerId, number: u64, reply: &ServerReply);
    fn servers(&self) -> Vec<ServerStatus>;
    fn report_to(&mut self, sink: ReportSink);
    fn watch(&mut self);
    fn poll(&mut self) -> Result<Vec<ServerReport>, Unreachable>;
}
```

- A `ServerSpec` is the game, the place, the id the coordinator has given the new server, its `JobId`, its `PrivateServerId` if it is reserved, and the `TicketKey` the server checks tickets with.
- `tell` carries the coordinator's answer to what a server asked, with the number it asked under. A server that is gone hears nothing.
- `servers` lists every server the launcher runs, as a `ServerStatus`: game, place, server, the address it is at now and a state, `Running` or `Stopping`.
- `start` fails with `Full` when the launcher has no room, `Unreachable` when its machine does not answer, or `Failed` with words.
- `stop` asks a server to stop. It stays listed as `Stopping` until it is seen to have exited.
- An exit reaches the coordinator two ways. The launcher calls back: `watch`, its own look at its servers, forgets the ones that have exited and tells each to the sink given by `report_to`, as a `ServerReport`: game, server, and `Stopped` (it was asked to), `Finished` (it ended by itself) or `Failed` with the error. And the coordinator polls, in case the launcher has died: `poll` looks as `watch` does and returns every report not yet returned, or `Unreachable`.
- A launcher in the coordinator's process cannot call it in the middle of the coordinator's own call, so `InProcessCoordinator` gives each launcher a sink that holds the word until that call is over.

A server that still runs but has stopped answering is not told apart from a healthy one yet.

`InProcessLauncher::new(start)` starts a server by calling `start` with the spec; an error is a `LaunchError`, `Failed` with words or `Full` when the launcher has no room for another server, such as no free port. What comes back is a `RunningServer`, which is what a server is to this launcher: its `address`, which may change while it runs, `stop`, and `exited`, which is `None` while it runs. So the caller's wiring says what a server is: a game in the same thread, a thread, a child process.

## What is outside the game

`Web` makes the requests of a game server's scripts and `TextFilter` says how what a player wrote may be shown. Each belongs to one game server, and is asked and then polled, as the stores are. `placewright-web` has both; `WordFilter`, a list of words, is here. See [web services](web-services.md#what-is-outside-the-game).

## The player's wiring

The player's `roles` module is the one place that chooses implementations. `Roles::single_player` builds a `LoopbackNetwork`, whose connector it hands out as a `dyn Connector`, and, on a thread of its own named `coordinator`, a `TicketSigner` with a new key, a `LocalIdentity`, an `InProcessLauncher`, and an `InProcessCoordinator` that signs with that signer and knows every place of the game, each with room for one player. The client's link to them is a `LinkThread`: an ask goes to the thread over a channel and returns at once, the thread asks the `InProcessLink` and polls it every 5 milliseconds, and its answers come back over another channel. So starting the game server, which reads the place before the join is answered, never holds up the window, however large the place. Dropping the `LinkThread` ends its thread, which drops the coordinator and so stops its servers, and waits for that.

The launcher starts each game server on a thread of its own:

1. It listens on the network at `local:` and the server's id, the address the coordinator answers a join with, so a client can connect the moment the join is answered.
2. `host::ServerThread::spawn` starts the thread, named `game server` and the address, with a start function that captures only what is `Send`: the spec, the setup, the listener, the save folder and a channel back to the coordinator. On the thread it reads the place into a tree of its own, from a file or, for the place the spec names, from a [pack](../packs.md#how-a-packaged-game-finds-its-pack) (`PlaceFrom`), so neither is read before the window opens, opens its own `SqliteDataStore` in the save folder, makes a `TicketGate` from the spec's key, starts the [`GameServer`](client-and-server.md) and runs the `--server-script` files. `spawn` returns once the start function has: a server that cannot start, or that panics starting, is an error of `start`, and the join fails with it.
3. The thread then gives the server turns until it is asked to stop: takes what its clients sent, runs the steps its own `Pace` on the machine's clock says are due, tells each client what changed, polls the data store, and sleeps until the next step is due, at least 1 and at most 50 milliseconds.

`ServerThread` is what the launcher holds as a `RunningServer`. `stop` sets a flag the thread reads before every turn. `exited` is `None` while the thread runs; once it has ended it is `Ok` if it was stopped, and `Err` with the panic's message if it panicked, which the launcher reports as `Exit::Failed`. A failed server also marks the run failed, as a script error does. Dropping a `ServerThread` stops it and waits for its thread, so the server's data store is closed before the process goes on.

`host::serve` is that loop, and the [server executable](server-executable.md#the-server-executable) runs it in its main thread.

A server reaches the coordinator through the `NoticeSink` in its [`Door`](client-and-server.md#joining-a-server): a `ServerNotice` such as `Left { game, server, user }`. Here the sink puts the notice on a channel to the coordinator's thread, and `hearing::Hearing`, in `placewright-server`, wraps the `InProcessCoordinator` and hears the channel at the start of every call that can change anything, `poll` among them, as `leave`. The roles hand the client an `InProcessLink` over it, with the `LocalIdentity` and `Login::Local`. The [`run` command](server-executable.md#the-run-command) hears its child processes the same way, and the [`coordinator` command](server-executable.md#the-coordinator-command) its agents' word. `Hearing` holds its coordinator as it was given, a box or the coordinator itself, and `inner` reaches it, so the wiring can give it a launcher later.

`Roles::joining(coordinator, game key, save folder)` is the wiring of a client that joins a coordinator elsewhere, chosen by `--join`, and `Roles::joining_code(code, save folder)` the same for a [join code](http-api.md#join-codes), trusting the key the code's fingerprint names: an `HttpsCoordinator` that trusts the [game key](http-api.md#the-game-key) and logs in as the guest whose key `placewright_store::guest_key` keeps in the save folder, and a `QuicConnector`. No place file is read and no server runs in the process. The save folder is `--save`, or a packaged game's [own folder](../packs.md#how-a-packaged-game-finds-its-pack), or `PlaceWright/<host>_<port>` of the coordinator in the user's application data. **Proposed:** the flags `--join` and `--game-key`, and that default folder until the packager names the game.

### Taking in friends

`Roles::hosting(setup, save folder, ip)` is the wiring of a player that also takes in friends on the local network, chosen by `--host`. It is what the [`run` command](server-executable.md#the-run-command) wires, in the player's process, with each game server on a thread instead of a child process:

- A thread named `coordinator` holds an `InProcessCoordinator` that knows every place of the game, with room for 8 players to a server (`FRIENDS_TO_A_SERVER`) or as many as the place takes, if fewer, wrapped in `Hearing`; a `GuestIdentity` whose records are a `SqliteUserRecords` in the save folder; and the [API](http-api.md), served by `face::Face` (in `placewright-server`'s library, shared with `run`) over HTTPS at `ip` on a port the system chooses. Its loop is `run`'s: answer each request, poll the coordinator every 20 milliseconds.
- Its HTTPS key is a [game key](http-api.md#the-game-key) the player makes and keeps in its save folder, `game-key.pem`, the first time it takes in friends. A player has no game's private key to serve with, and must not: the friends trust this one by the [join code](http-api.md#join-codes).
- Its `InProcessLauncher` starts each game server on a thread as above, listening with a `QuicListener` at `ip` on a port the system chooses, with a certificate made then, and answers joins with `quic://` and that address.
- The player itself then joins through `Roles::joining` as any friend does, logging in as the guest whose key is in its save folder, its `HttpsClient` pinned to the whole key.

`Hosting`, which the player holds, carries the join code; dropping it, once the player's own client has left, stops the API, then the coordinator, whose launcher stops each server, and each [tells its clients](client-and-server.md#joining-a-server) `SHUT_DOWN` with words for the player.

The address friends reach is `--host-address`, or the address the machine would send from to reach beyond its network, asked of the system by connecting a UDP socket to a documentation address, which sends nothing (`local_network_address`). A machine on no network is told so. Both listeners are bound to that address alone, not to every interface.

The first time a player takes in friends on a network address, Windows Firewall asks whether the program may communicate on networks; on a private network the player must allow it, or friends cannot reach it. Nothing here changes the firewall. The tests bind 127.0.0.1, which the firewall does not ask about.

**Proposed:** `--host` and `--host-address`, a menu for it later; 8 players to a server; the key kept in the player's save folder; binding the one address; that the host plays as a guest of its own coordinator. Finding hosts on the network without typing a code is not built.

### After the wiring

Every wiring the player then does the same: asks the link to join the game's start place (game 0, place 0 without a pack), polls until the answer comes (at most 90 seconds, since a coordinator elsewhere may start a server first), connects, [follows its player](teleports.md) to each server it is teleported to, and when the window closes waits on `poll_left`. A refusal ends the run with its words for the player.
