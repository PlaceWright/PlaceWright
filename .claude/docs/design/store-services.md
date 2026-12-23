# The store services

Part of the [headless core design](../core-design.md): `DataStoreService`, `MemoryStoreService` and `MessagingService` as scripts see them, over the [data store](data-store.md), the [memory store and messaging](messaging-and-memory-store.md).

They follow Roblox's public reference pages for `DataStoreService`, `GlobalDataStore`, `MemoryStoreHashMap` and `MessagingService`, and its guides to data stores, their error codes and limits, and memory stores.

## Where the roles come from

`placewright_script::Stores` holds one handle of each role, the game id and the machine's clock in Unix milliseconds. The host hands it to the runtime with `Runtime::set_stores` before the place's scripts start; `GameServer::start` takes it as an argument, so every game server has one, and dropping the server closes them. The script crate calls only the role traits, so it builds for `wasm32` and holds no tier check.

| Who starts the server | Data store | Memory store and messaging |
|---|---|---|
| The player, alone or taking in friends | `SqliteDataStore` in the save folder | `InProcessMemoryHub` and `InProcessMessageHub` made in `player/src/session/roles.rs`, shared by every game server of the process |
| `placewright-server place` | `SqliteDataStore`, or `PostgresDataStore` with `--data-url` | `RedisMemoryStore` and `RedisMessaging` with `--redis-url` or `PLACEWRIGHT_REDIS_URL`; without one, hubs of its own process, which reach that server alone |

`run` and `agent` hand `--redis-url` to each game server they start in `PLACEWRIGHT_REDIS_URL`, as they hand `--data-url`, never on its command line; the URL is never written to the log. Each of their game servers is a process of its own, so without Redis none hears another's messages or reads another's memory store, and `run` and `agent` warn so when they start. See [the server executable](server-executable.md).

## Calls

Each `...Async` method checks its arguments at once and raises at the call if they are wrong. Otherwise it makes one request of its role and yields the calling thread. At the start of each step the runtime polls the three roles; each reply resumes its thread at that step's first resumption point, with the results, or with an error raised in the thread, which `pcall` catches. A store's failure reads `the data store failed: <why>`, `the memory store failed: <why>` or `the messaging failed: <why>`.

An update, `UpdateAsync` and `IncrementAsync`, reads the key, makes the new value from the old, and writes it only if the key is still at the version read. A write that loses makes the value again from what its conflict holds and writes again, until one is saved or the function returns nil. The transform runs in a thread of its own and may not yield: one that does is closed, and the call fails with `UpdateAsync's transform function cannot yield`. An error in the transform fails the call with its message.

A client cannot reach them, as on Roblox: in a runtime that [follows a server](client-and-server.md), `GetDataStore` raises `DataStore can't be accessed from client`, and `GetHashMap`, `PublishAsync` and `SubscribeAsync` raise `MemoryStoreService must be called from server` or `MessagingService must be called from server`. A runtime given no stores, as the headless `placewright run`, says `... is not available: this game was started with no stores`.

## Values

A value crosses as JSON text, the same for all three: nil, booleans, finite numbers (a whole number below 2^53 written without a fraction), UTF-8 strings, and tables that are either a sequence from 1, an array, or keyed only by strings, a dictionary, nested at most 100 deep. An empty table is an empty array. Anything else is refused in plain words: `Can't store Instance in DataStore.`, `Can't store NaN or infinity in DataStore.`, `Can't store a table with both array and dictionary keys in DataStore.`, and so on, naming `MemoryStore` or `a message` for the other two.

## DataStoreService

`GetDataStore(name, scope)` gives a `DataStore` instance outside the tree, named as the store; the same name and scope give the same instance. The scope is `global` by default. A name, scope or key is 1 to 50 characters: `Key name can't be empty.`, `Key name exceeds the 50 character limit.`, and likewise `DataStore name` and `DataStore scope`. A value is at most 4,194,304 bytes encoded: `Serialized value exceeds 4MB limit.`

| Method | Returns |
|---|---|
| `GetAsync(key)` | The value, or nil |
| `SetAsync(key, value, userIds)` | The new version's id, as a string |
| `UpdateAsync(key, transform)` | The value saved, or nil if the transform returned nil. The transform gets the old value and nil for the key's info |
| `IncrementAsync(key, delta)` | The new value. `delta` is 1 by default and a whole number; the value under the key must be a whole number, or absent, read as 0 |
| `RemoveAsync(key)` | The value removed, or nil |

`SetAsync` needs a value: nil raises `Argument 2 missing or nil`.

## MemoryStoreService

`GetHashMap(name)` gives a `MemoryStoreHashMap` instance outside the tree; the same name gives the same one. A key may not be empty. A value is at most 32 KB encoded (`Value size exceeds limit (32 KB)`), and an expiration is seconds above 0 and at most 3,888,000, 45 days (`expiration must be between 0 and 3,888,000`).

| Method | Returns |
|---|---|
| `GetAsync(key)` | The value, or nil once removed or expired |
| `SetAsync(key, value, expiration)` | Whether the key held a value it replaced. It reads and then writes if unchanged, again on a conflict, so that answer is exact |
| `UpdateAsync(key, transform, expiration)` | The value saved, or nil if the transform returned nil. The transform gets the old value |
| `RemoveAsync(key)` | Nothing |

## MessagingService

`PublishAsync(topic, message)` encodes the message and yields until the messaging has it. `SubscribeAsync(topic, callback)` yields until the subscription is in place and returns an `RBXScriptConnection`. Each message calls each callback of its topic in a thread of its own, at the next resumption point, with `{Data = <message>, Sent = <Unix time in seconds>}`; `Sent` keeps the milliseconds as a fraction. Data another program sent that is not JSON arrives as its text. A topic is 1 to 80 characters and a message at most 1024 bytes encoded, checked by the role: `the message was refused: ...`.

`Disconnect` stops the callback at once, and `Connected` turns false. Callbacks of one topic share one subscription of the role, asked for by each `SubscribeAsync`; once a topic has no callback left and no subscription on its way, the server unsubscribes.

## Left out

- `OrderedDataStore`, `GetOrderedDataStore`, `ListKeysAsync`, `ListDataStoresAsync`, the versions API (`GetVersionAsync`, `ListVersionsAsync`, `RemoveVersionAsync`), and `GetRequestBudgetForRequestType`. Each needs a role request the data store does not have.
- `DataStoreKeyInfo` and metadata: `GetAsync`, `UpdateAsync` and `RemoveAsync` give no second result, a transform's second argument is nil, and the user ids and metadata a transform returns are dropped. `SetAsync`'s user ids are accepted and not kept.
- `DataStoreOptions`, `DataStoreSetOptions` and `DataStoreIncrementOptions` are refused with `... are not supported`; `GetAsync`'s options are ignored.
- Request budgets, rate limits and throttling, and the subscription limits of `MessagingService`.
- The memory store's sorted maps and queues, `GetSortedMap`, `GetQueue`, `ListItemsAsync`, and a hash map key's length limit, which Roblox's pages do not state.
- Ending a script's subscriptions when the script stops: scripts are never stopped here.

**Proposed:** all of it: JSON as the encoding and its rules, returning nil when a transform cancels, the version id as the decimal string of the role's version, `SetAsync` of a hash map as a checked write, the words of the client's error for `MessagingService` (the pages give none) and of every error not quoted from Roblox's pages, `Sent` with a fraction, refusing the options instances, and the 100-deep limit.
