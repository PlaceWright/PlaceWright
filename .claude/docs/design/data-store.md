# Data store

Part of the [headless core design](../core-design.md): the data store role and the SQLite store.

```rust
trait DataStore {
    fn request(&mut self, request: DataRequest) -> RequestId;
    fn poll(&mut self) -> Vec<(RequestId, DataResult)>;
}

enum DataRequest {
    Get(DataKey),
    Set(DataKey, Vec<u8>),
    Remove(DataKey),
    WriteIf { key: DataKey, expected: Option<Version>, value: Option<Vec<u8>> },
}

enum DataReply {
    Got(Option<Entry>),
    Stored(Version),
    Removed(Option<Entry>),
    Written(Option<Version>),
}

type DataResult = Result<DataReply, DataError>;
```

The store is asked and polled, as a connection is sent on and received from: `request` hands a request over and returns its id at once, before anything is done, and `poll` returns the replies that have arrived since the last call. Neither waits, so a slow store never holds up a frame.

- A `DataKey` is the game id, the store's name, its scope and the key: the last three are the arguments of `GetDataStore` and `GetAsync`.
- A value is bytes the store does not read. An `Entry` is a value and its `Version`.
- Every write gives a key a version it has never had, even after the key was removed, so a stale version never matches.
- `WriteIf` writes, or removes when the value is `None`, only if the key is still at the `expected` version; `None` expects it absent. The check and the write are one step. Otherwise it fails with `DataError::Conflict`, holding what is there.
- A request that could not be carried out is answered with `DataError::Failed`. Every request gets exactly one reply.
- **Order:** one store carries out its requests in the order they were made, whatever their keys, and `poll` returns the replies in that order. A read made after a write sees it. Two stores on the same data are not ordered with each other; a version check is what keeps them apart.
- A `RequestId` is a number one store gives once. Replies go to whoever polls the store, so a store has one owner, who routes each reply by its id. A script call that yields keeps its id and is resumed when the reply is polled.

`Update` is what `UpdateAsync` needs, as a state machine over those requests. `Update::start(store, key)` asks for the read. The owner hands the reply to the request `waiting()` names to `step(store, reply, change)`, which returns `None` if it made another request, or the outcome: what the key holds afterwards, or the error. `change` makes the new value from the old; returning `None` writes nothing. A write that loses makes the value again from the entry its conflict holds, with no second read, so `change` runs once for the read and once more for each write lost.

`MemoryDataStore` keeps the entries in a map and is gone when it is dropped. It carries a request out at the next `poll`, never inside `request`, so code written against it cannot come to need an answer at once.

`placewright_roles::conformance` holds the checks every data store must pass; `data_store_conformance!(fresh store)` makes a test of each. The roles crate runs them against `MemoryDataStore`; a crate with another store turns on the `conformance` feature for its tests and runs them too. `conformance::Blocking` wraps a store and waits for a reply by polling with a short sleep. It is for tests and tools only: nothing in a game waits for a store.

## The SQLite store

`placewright-store` is not client-safe. `SqliteDataStore::open(file)` opens a store in one SQLite file, making the file and the schema if they are not there; `open_in(folder)` makes the folder and opens `data.sqlite` in it. It touches no other file but those SQLite keeps beside it.

| Table | Columns | Holds |
|---|---|---|
| `entries` | `game` integer, `store` text, `scope` text, `key` text, `value` blob, `version` integer; the first four are the primary key | One row for each key that has a value |
| `versions` | `id` 0, `last` integer | The last version given out, to any key |

- A write takes the next number from `versions` in the same transaction, so a version is never given twice, to any key, even after a removal or a restart.
- `Set`, `Remove` and `WriteIf` each run in one `BEGIN IMMEDIATE` transaction, which takes the file's write lock before reading, so another connection cannot write between the version check and the write. A conflict rolls back.
- A game id is kept as the signed 64-bit number with the same bits, since SQLite's integers are signed.
- The schema's version is SQLite's `user_version`, 1. Opening a file with a newer one fails.
- The file is in WAL mode with full sync, and a write waits up to 5 seconds for another connection's.
- Queries are `sqlx::query` with binds, not the macros that need a database at build time. `sqlx` has only `sqlite-bundled` and `runtime-tokio`: SQLite is compiled in, and no system library is needed.

Each store has a thread of its own, `placewright-store`, which owns a current-thread `tokio` runtime and the one connection. `request` puts the request on a channel to it; the thread carries the requests out one at a time and puts each reply on a channel back, which `poll` empties. The store's own side never touches `tokio`, so it works inside a runtime as well as outside one.

- **Opening** is the one call that waits: `open` returns once the thread has opened the file and made the schema, so a file that cannot be used is an error of `open`.
- **A failed query** is a `Failed` reply to that request, and the thread carries on with the next. If the thread itself is gone, every request not yet answered is answered `Failed`.
- **Dropping** the store carries out every request already made, then stops the thread and closes the file. The drop waits for that, so a write asked for just before it is in the file, even if its reply was never polled. At worst that is the busy wait of each queued write.
- `SqliteDataStore` is `Send`. The trait does not require it.

Each game server holds its own `SqliteDataStore`, opened on the game's file in its own thread, and polls it once a turn; servers of one game are kept apart by the file's write lock and the version check, as two processes would be. Nothing asks it for anything yet.
