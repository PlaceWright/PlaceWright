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
- Every request gets exactly one `Done`, in the order made. The rate and subscription limits are applied by [the services](store-services.md#messagingservice).

`InProcessMessageHub` is the messaging between game servers of one process: each server takes an endpoint, `hub.connect()`, and the hub may be shared between threads. A request is carried out at the endpoint's next poll.

`RedisMessaging` in `placewright-netstore` is the messaging between machines. `connect(url, prefix)` connects to `redis://[:password@]host:port` and returns once it has, so a server that cannot be reached is an error of `connect`; `prefix` starts every channel, `placewright` unless the Redis server is shared.

- A topic is the channel `<prefix>:msg:<game id>:<name>`. The game id is digits ended by a colon, so no name of one game is another game's channel. A message is its `sent_ms`, 8 bytes big-endian, then its bytes.
- Its thread, `placewright-messaging`, holds one connection to publish on and one in subscribe mode, made at the first subscription. When the subscribe connection drops, the thread connects again once a second and subscribes again to every topic it had; what was published meanwhile is lost. A publish whose connection fails is a `Failed`, and the next connects again. Each call waits at most 5 seconds.

## The memory store

```rust
trait MemoryStore {
    fn request(&mut self, request: MemoryRequest) -> RequestId;
    fn poll(&mut self) -> Vec<(RequestId, MemoryResult)>;
}

enum MemoryRequest {
    Get(MemoryKey),
    Set(MemoryKey, MemoryWrite),
    Remove(MemoryKey),
    WriteIf { key, expected: Option<Version>, write: MemoryWrite },
    Range(Range),
    Size(MapName),
    Add { queue, value, priority, expires },
    Read { queue, count, all_or_nothing, hidden_for },
    Finish { queue, id },
    QueueSize { queue, without_hidden },
}
```

It holds the three structures of `MemoryStoreService`: hash maps, sorted maps and queues. A hash map and a sorted map differ only in their `MapKind` and in the sort key an item of a sorted map may have, so the requests of one are those of the other.

- A `MemoryWrite` is a value, a sort key and how long it lasts. `Stored` tells its version and whether the key held a value. Every write gives a version never given before. A checked write that loses is `Conflict`, holding what is there.
- **Order:** items with a number for a sort key come first, then those with text, then those with none, and those with equal sort keys by key. `Position` packs that into bytes that sort the same way, which is how every store orders them. A `Range` is between two bounds, both left out; a bound of a sort key alone is past every item with it.
- **Queues:** the highest priority first, and the oldest of equal ones. `Read` takes up to `count` items and hides them for a while, giving an id; `Finish` removes those items if they are still hidden by that read.
- An expired item reads as absent. An expiry of zero or past `MAX_EXPIRY`, 45 days, is `Failed`.
- One structure holds at most `MAX_ITEMS`, a million, and `MAX_BYTES`, 100 MB of keys and values. A write past either fails with `TooManyItems` or `TooManyBytes`.

`InProcessMemoryHub::new(clock)` is the memory store shared by the game servers of one process, on a clock of milliseconds it is given; each server takes a handle with `connect()`.

`RedisMemoryStore` in `placewright-netstore`, `connect(url, prefix)`, keeps each structure in a few Redis keys that start `<prefix>:mem:<game id>:<kind>:<length of its name>:<its name>:`: a hash of the values, sorted sets of the order and the expiries, and counts. Each request is one Lua script, which Redis runs whole, so a checked write's check and write are one step for any number of servers. A script removes what has expired before it does anything else, and Redis expires the whole structure with its last item. Versions come from the counter `<prefix>:mem:versions`. Its thread, `placewright-memory`, keeps one connection and makes a new one after a failure.

## Conformance

`placewright_roles::conformance::messaging` and `conformance::memory` hold the checks each implementation must pass; `messaging_conformance!(backing, connect)` and `memory_store_conformance!(backing, connect)` make a test of each, where `backing` makes a fresh backing and `connect` an endpoint or handle on it, each a game server. With `maybe`, the backing is an `Option`, as the data store's. A check that a message did not arrive publishes a later one and waits for it.

`placewright-netstore`'s tests take their servers from `PLACEWRIGHT_TEST_POSTGRES` and `PLACEWRIGHT_TEST_REDIS`, and are skipped, saying so, without them. `scripts/db-check.sh` starts throwaway Postgres and Redis containers in Docker on ports of 127.0.0.1 the system picks, with a password made for the run, runs them, and removes the containers.

Scripts reach both through [the store services](store-services.md), which also say which implementation each game server is given.

## Limits of the Redis stores

No TLS (`rediss://`), and no Redis Cluster: the keys of a script must be on one server.

**Proposed:** all of it: the interfaces, the limits as applied, the channel and key forms, the version counter, the 5-second timeout and the one-second reconnect, and the `redis` crate (1.8, BSD-3-Clause, with only `tokio-comp`, so no TLS and no system library) with `futures-util` (MIT or Apache-2.0) for the subscribe stream.
