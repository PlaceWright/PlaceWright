# Data store

Part of the [headless core design](../core-design.md): the data store role, the SQLite store and the Postgres store.

```rust
trait DataStore {
    fn request(&mut self, request: DataRequest) -> RequestId;
    fn poll(&mut self) -> Vec<(RequestId, DataResult)>;
}

enum DataRequest {
    Get(DataKey),
    Set(DataKey, Write),
    Remove { key, now_ms },
    WriteIf { key, expected: Option<Version>, write: Write },
    GetVersion { key, version, now_ms },
    GetVersionAt { key, at_ms, now_ms },
    RemoveVersion { key, version },
    ListVersions(ListVersions),
    ListKeys(ListKeys),
    ListStores(ListStores),
    Sorted(Sorted),
    // For the admin panel and the engine's own stores.
    ListEntries(ListKeys),
    SortedEntries(Sorted),
    ListKeysOf(ListKeysOf),
}

enum DataReply {
    Got(Option<Entry>),
    Stored(Version, Info),
    Removed(Option<Entry>),
    Versions(Vec<VersionInfo>),
    Keys(Vec<String>),
    Stores(Vec<StoreInfo>),
    Sorted(Vec<(String, i64)>),
    Entries(Vec<(String, Entry)>),
    Found(Vec<FoundKey>),
}

type DataResult = Result<DataReply, DataError>;
```

The store is asked and polled, as a connection is sent on and received from: `request` hands a request over and returns its id at once, before anything is done, and `poll` returns the replies that have arrived since the last call. Neither waits, so a slow store never holds up a frame.

- A `DataKey` is the game id, whether the store is ordered, the store's name, its scope and the key: the last three are the arguments of `GetDataStore` and `GetAsync`. An ordered store and a standard one of the same name share nothing.
- A `Write` is a value, the user ids it is about, metadata, its `rank` in an ordered store, the time, and whether to `keep` what it replaces whatever the hour. Values and metadata are bytes the store does not read. An `Entry` is a value, its `Version` and its `Info`: the user ids, the metadata, and when the key was made and last written.
- **The time comes with the request**, in milliseconds since 1970: a store has no clock of its own, so a test moves it.
- Every write gives a key a version it has never had, even after the key was removed, so a stale version never matches.
- `WriteIf` writes only if the key is still at the `expected` version; `None` expects it absent. The check and the write are one step. Otherwise it fails with `DataError::Conflict`, holding what is there.
- **Older versions.** As Roblox documents them, a write in a new hour of the clock keeps what it replaces as an older version, one in the same hour replaces it, and a removal always keeps it, leaving a mark that the key was deleted. An older version, and the mark, is kept for 30 days from when it was replaced (`kept_until`). An ordered store keeps none, and a removal from one leaves nothing.
- **Lists** give at most `limit` items after a named one, so a page is asked for again from its last item. Keys and stores come in the order of their bytes, sorted entries by rank and then key. `ListKeys` with no scope gives `scope/key` over every scope. Stores and keys are listed of the standard stores or, with `ordered`, of the ordered ones.
- A request that could not be carried out is answered with `DataError::Failed`. Every request gets exactly one reply.
- **Order:** one store carries out its requests in the order they were made, whatever their keys, and `poll` returns the replies in that order. A read made after a write sees it. Two stores on the same data are not ordered with each other; a version check is what keeps them apart.
- A `RequestId` is a number one store gives once. Replies go to whoever polls the store, so a store has one owner, who routes each reply by its id. A script call that yields keeps its id and is resumed when the reply is polled.

**The engine's own stores** are those whose name is longer than the 50 characters a script may give one (`is_engines`): the [orders](purchases.md#orders) and the [history of sales](purchases.md#the-history-of-sales). `ListStores` and `ListKeysOf` leave them out.

### For the admin panel

**Proposed.**

- `ListKeysOf` gives the keys of a game that are about a user, over every store and scope, ordered ones too, in pages: those whose `user_ids` hold the user, and those whose text holds the id as a whole number, so `Player_1042` is of 1042 and not of 104. A `FoundKey` is the key, when it was last written, and whether it was removed and has older versions alone. It reads every key of the game, which no index helps, so it takes longer the more there is; in Postgres it has the 5 seconds of any request.
- `Forget` takes away a key, or every key of a store and scope, with its older versions and no mark left, and `ForgetUser` every entry whose `user_ids` hold that user alone. They are for a [user who was deleted](account-deletion.md#saved-data) and the panel's **Erase**.
- `ListVersions` and `GetVersion` give a key's older versions and what one held.
- `Write::edit(&entry, value, rank, now_ms)` makes a write that keeps the entry's user ids and metadata and, with `keep`, leaves what it replaces as an older version within the same hour too. Sent as a `WriteIf` at the entry's version, it never writes over a newer save. An ordered store keeps none all the same.
- `ListEntries` and `SortedEntries` are `ListKeys` and `Sorted` with each whole entry.

`Update` is what `UpdateAsync` needs, as a state machine over those requests. `Update::start(store, key)` asks for the read. The owner hands the reply to the request `waiting()` names to `step(store, reply, change)`, which returns `None` if it made another request, or the outcome: what the key holds afterwards, or the error. `change` makes the new write from the old entry; returning `None` writes nothing. A write that loses makes the value again from the entry its conflict holds, with no second read, so `change` runs once for the read and once more for each write lost.

`MemoryDataStore` keeps the entries in a map and is gone when it is dropped. It carries a request out at the next `poll`, never inside `request`, so code written against it cannot come to need an answer at once.

`placewright_roles::conformance` holds the checks every data store must pass; `data_store_conformance!(fresh store)` makes a test of each, and `data_store_conformance!(maybe fresh store)` takes an `Option` and passes a test given `None`, saying it was skipped, for a store that needs a server the machine may not have. The roles crate runs them against `MemoryDataStore`; a crate with another store runs them in its tests too. `conformance::Blocking` wraps a store and waits for a reply by polling with a short sleep. It is for tests and tools only: nothing in a game waits for a store.

## The SQLite store

`placewright-store` is not client-safe. `SqliteDataStore::open(file)` opens a store in one SQLite file, making the file and the schema if they are not there; `open_in(folder)` makes the folder and opens `data.sqlite` in it. It touches no other file but those SQLite keeps beside it.

| Table | Columns | Holds |
|---|---|---|
| `records` | `game`, `ordered`, `store`, `scope` and `key`, the primary key; `value` blob, null once removed; `version`, `rank`, `user_ids`, `metadata`, `created_ms`, `updated_ms` | One row for each key that has a value or was removed less than 30 days ago |
| `old_versions` | The same without `rank`, with `version` in the primary key, and `replaced_ms` | The older versions |
| `versions` | `id` 0, `last` integer | The last version given out, to any key |

- A write takes the next number from `versions` in the same transaction, so a version is never given twice, to any key, even after a removal or a restart.
- What is past its 30 days is never given, and is deleted by the first write of each hour, as are sales past their [2 years](purchases.md#the-history-of-sales).
- `Set`, `Remove` and `WriteIf` each run in one `BEGIN IMMEDIATE` transaction, which takes the file's write lock before reading, so another connection cannot write between the version check and the write. A conflict rolls back.
- A game id is kept as the signed 64-bit number with the same bits, since SQLite's integers are signed.
- The schema is a list of steps, and SQLite's `user_version` the number of those a file has had; opening runs the rest. A file from before times were kept has its values count as written when it is first opened. Opening a file with a newer version fails.
- The file is in WAL mode with full sync, and a write waits up to 5 seconds for another connection's.
- Queries are `sqlx::query` with binds, not the macros that need a database at build time. `sqlx` has only `sqlite-bundled` and `runtime-tokio`: SQLite is compiled in, and no system library is needed.

Each store has a thread of its own, `placewright-store`, which owns a current-thread `tokio` runtime and the one connection. `request` puts the request on a channel to it; the thread carries the requests out one at a time and puts each reply on a channel back, which `poll` empties. The store's own side never touches `tokio`, so it works inside a runtime as well as outside one. The caller's side, `RequestWorker` in `placewright_native::worker`, is the same for every store and messaging with a thread of its own, here and in `placewright-netstore`.

- **Opening** is the one call that waits: `open` returns once the thread has opened the file and made the schema, so a file that cannot be used is an error of `open`.
- **A failed query** is a `Failed` reply to that request, and the thread carries on with the next. If the thread itself is gone, every request not yet answered is answered `Failed`.
- **Dropping** the store carries out every request already made, then stops the thread and closes the file. The drop waits for that, so a write asked for just before it is in the file, even if its reply was never polled. At worst that is the busy wait of each queued write.
- `SqliteDataStore` is `Send`. The trait does not require it.

Each game server holds its own `SqliteDataStore`, opened on the game's file in its own thread, and polls it each step; servers of one game are kept apart by the file's write lock and the version check, as two processes would be. Scripts reach it through [`DataStoreService`](store-services.md).

How a request is carried out on the tables, the queries and the hourly removal of what is past its days, is in `placewright-datasql`, which this store and the Postgres store share. It links no database: each store gives it the few steps that differ, as its `Tables`, and keeps its own schema, connection and locks.

## The Postgres store

`placewright-netstore` holds the stores reached over the network: `PostgresDataStore` and `PostgresUserRecords` here, and the [Redis memory store and messaging](messaging-and-memory-store.md). It is a crate of its own, not part of `placewright-store`, so that the player, which links the SQLite store, links no Postgres or Redis client; only the server executable links it. `PostgresDataStore::connect(url)` connects to `postgres://user:password@host:port/database`, makes or updates the schema, and returns once that is done, so a database that cannot be reached is an error of `connect`; `connect_within(url, wait)` takes another limit than `NETWORK_TIMEOUT`. The URL may carry Postgres options, such as `options[search_path]=<schema>` to keep the tables in a schema of their own. It passes the conformance checks unchanged.

| Table | Columns | Holds |
|---|---|---|
| `records`, `old_versions` | As in SQLite, with `user_ids` an array of bigint, and the names in the `"C"` collation, so that they sort by their bytes | As in SQLite |
| `entry_versions` | A sequence | The versions. A sequence never gives a number twice, even to a transaction that is undone, so a version is never given twice, to any key, even after a removal |
| `placewright_schema` | `part` text, `version` integer | How many steps of each part's schema have run: `data` here, `users` for the user records |

- **Migrations:** each part's schema is a list of steps; opening runs the steps the database has not, in one transaction that first takes an advisory lock, so servers that start at once take turns. A database at a step this program does not know is refused. The data store is at step 2.
- **Writes** are one transaction each, which first takes an advisory lock made from the key, so servers that write one key take turns, even when the key has no row yet. The version is then checked, the older version kept and the new one written. So of two checked writes from the same version, on any machines, one wins; the other's `Conflict` holds what the winner wrote.
- What is past its 30 days is deleted by the first write of each hour, as in SQLite.
- A game id is kept as the signed 64-bit number with the same bits, as in SQLite. Text in Postgres cannot hold a zero character, so a store name, scope or key with one is a `Failed` reply.
- `sqlx` has the `postgres` driver added, again without default features or build-time checked macros. It has no TLS: the connection is plain, for a database on a private network.

The store has a thread of its own, `placewright-postgres`, with a current-thread runtime and a pool of at most 2 connections, and carries requests out one at a time in the order made, as the SQLite store does.

- **When the database drops** mid-run, the request in flight is a `Failed` reply; the pool tests a connection before handing it out and makes a new one, so the next request goes through once the database is back. A request waits at most 5 seconds (`NETWORK_TIMEOUT`) for a connection or an answer, so with the database down each fails after that; `request` and `poll` never wait.
- Errors name the database, host and port, never the user or the password.

**Wiring.** The server executable's `place --data-url <url>` opens a `PostgresDataStore` instead of the SQLite file; `PLACEWRIGHT_DATA_URL` in the environment does the same, keeping the password out of the list of processes. `run --data-url` hands it on to the game servers it starts in their environment. **Proposed:** the separate crate, the schema, the pool of 2, the 5-second timeout, the flag and variable names, and no TLS.

