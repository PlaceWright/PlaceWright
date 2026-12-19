# Messaging and the memory store

Part of the [headless core design](../core-design.md): what `MessagingService` and `MemoryStoreService` stand on, in one process and in Redis.

Both are roles in `placewright-roles`, asked and polled as the [data store](data-store.md) is: a request returns its `RequestId` at once, and a later `poll` hands out what happened. Neither waits, so a slow server never holds up a frame. Every game server of a game shares them; the game id is part of every topic and key, so one game never hears or reads another's.

## Messaging

```rust
trait Messaging {
    fn request(&mut self, request: MessagingRequest) -> RequestId;
    fn poll(&mut self) -> Vec<MessagingEvent>;
}

enum MessagingRequest {
    Publish { topic: Topic, data: Vec<u8>, sent_ms: u64 },
    Subscribe(Topic),
    Unsubscribe(Topic),
}

enum MessagingEvent {
    Done(RequestId, Result<(), MessagingError>),
    Message(Message), // its topic, data and sent_ms
}
```

It follows Roblox's public documentation of `MessagingService`: servers of the same experience talk in real time by topic; `PublishAsync` sends a message to every subscriber of the topic and yields until the backend has it; `SubscribeAsync` yields until the subscription is registered, and its callback gets `Data` and `Sent`, the Unix time the message was sent; "delivery is best effort and not guaranteed".

- A `Topic` is the game id and a name of 1 to 80 characters. A message is at most 1024 bytes, which the messaging does not read: the Luau side chooses the encoding, as Roblox's 1 kB counts its own. A request over either limit is `MessagingError::Refused`, from `check_request`, which every implementation calls.
- `Publish` is done once the message is handed on. It reaches every subscription in place when it is published, the publisher's own included. `Subscribe` is done once the subscription is in place; subscribing twice is one subscription. No message of a topic is handed out after its `Unsubscribe` is done.
- **Nothing is kept.** A message published while a server is not subscribed, or while its connection is down, is lost, as Roblox's best-effort delivery allows. One publisher's messages on one topic arrive in the order sent.
- Every request gets exactly one `Done`, in the order made. The rate and subscription limits Roblox lists are not applied.

`InProcessMessageHub` is the messaging between game servers of one process: each server takes an endpoint, `hub.connect()`, and the hub may be shared between threads. A request is carried out at the endpoint's next poll.

`RedisMessaging` in `placewright-netstore` is the messaging between machines. `connect(url, prefix)` connects to `redis://[:password@]host:port` and returns once it has, so a server that cannot be reached is an error of `connect`; `prefix` starts every channel, `placewright` unless the Redis server is shared.

- A topic is the channel `<prefix>:msg:<game id>:<name>`. The game id is digits ended by a colon, so no name of one game is another game's channel. A message is its `sent_ms`, 8 bytes big-endian, then its bytes.
- Its thread, `placewright-messaging`, holds one connection to publish on and one in subscribe mode, made at the first subscription. When the subscribe connection drops, the thread connects again once a second and subscribes again to every topic it had; what was published meanwhile is lost. A publish whose connection fails is a `Failed`, and the next connects again. Each call waits at most 5 seconds.

## The memory store

```rust
trait MemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId;
    fn poll(&mut self) -> Vec<(RequestId, DataResult)>;
}

enum MemoryRequest {
    Get(MemoryKey),
    Set { key: MemoryKey, value: Vec<u8>, expires: Duration },
    Remove(MemoryKey),
    WriteIf { key: MemoryKey, expected: Option<Version>, value: Option<(Vec<u8>, Duration)> },
}
```

Only `MemoryStoreHashMap` is covered, as Roblox documents it: `GetAsync`, `SetAsync` with an expiration in seconds of at most 45 days after which the item is removed, `RemoveAsync`, and `UpdateAsync`, whose new value is saved only if the key was not updated meanwhile, by another game server for one. A `MemoryKey` is the game id, the map's name and the key. The replies and errors are the data store's: `Got`, `Stored`, `Removed` and `Written`, `Conflict` holding what is there, and `Failed`; every write gives a version never given before. An expired key reads as absent, and a checked write expecting `None` finds it so. An expiry of zero or past `MAX_EXPIRY`, 45 days, is `Failed`.

`InProcessMemoryHub::new(clock)` is the memory store shared by the game servers of one process, on a clock of milliseconds it is given; each server takes a handle with `connect()`.

`RedisMemoryStore` in `placewright-netstore`, `connect(url, prefix)`, keeps each key as the Redis hash `<prefix>:mem:<game id>:<length of the map's name>:<map's name>:<key>`, holding the value `v` and its version `n`, and Redis expires it. Versions come from the counter `<prefix>:mem:versions`. Each write is a Lua script, which Redis runs whole, so a checked write's check and write are one step for any number of servers. Its thread, `placewright-memory`, keeps one connection and makes a new one after a failure.

## Conformance

`placewright_roles::conformance::messaging` and `conformance::memory` hold the checks each implementation must pass; `messaging_conformance!(backing, connect)` and `memory_store_conformance!(backing, connect)` make a test of each, where `backing` makes a fresh backing and `connect` an endpoint or handle on it, each a game server. With `maybe`, the backing is an `Option`, as the data store's. A check that a message did not arrive publishes a later one and waits for it.

`placewright-netstore`'s tests take their servers from `PLACEWRIGHT_TEST_POSTGRES` and `PLACEWRIGHT_TEST_REDIS`, and are skipped, saying so, without them. `scripts/db-check.sh` starts throwaway Postgres and Redis containers in Docker on ports of 127.0.0.1 the system picks, with a password made for the run, runs them, and removes the containers.

## Not built yet

- `MessagingService:PublishAsync` and `SubscribeAsync` in Luau. They need the script crate to take a `Messaging` from the game server, `GetService` to give `MessagingService`, the two yielding calls resumed from the poll as the scheduler resumes `WaitForChild`, a connection object whose `Disconnect` unsubscribes once a topic's last callback goes, a JSON encoding of the Luau value for `Data`, and the game server's wiring, which nothing hands a messaging yet.
- The memory store in Luau, its sorted maps and queues, `ListItemsAsync`, and an `Update` state machine like the data store's.
- Wiring Redis into the server executable, and messaging between the game servers of one machine, which run as separate processes: the in-process hub reaches only the servers of one process.
- Roblox's rate, size and memory quotas, beyond the topic and message limits.
- TLS to Redis (`rediss://`) and Redis Cluster: the scripts' two keys must be on one server.

**Proposed:** all of it: the interfaces, the limits as applied, the channel and key forms, the version counter, the 5-second timeout and the one-second reconnect, and the `redis` crate (1.8, BSD-3-Clause, with only `tokio-comp`, so no TLS and no system library) with `futures-util` (MIT or Apache-2.0) for the subscribe stream.
