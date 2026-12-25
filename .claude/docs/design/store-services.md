# The store services

Part of the [headless core design](../core-design.md): `DataStoreService`, `MemoryStoreService` and `MessagingService` as scripts see them, over the [data store](data-store.md), the [memory store and messaging](messaging-and-memory-store.md).

They follow Roblox's public reference pages for these services and their classes, its guides to data stores, memory stores and messaging, and what Studio was seen to do.

## Where the roles come from

`placewright_script::Stores` holds one handle of each role, the game id and the machine's clock in Unix milliseconds. The host hands it to the runtime with `Runtime::set_stores` before the place's scripts start; `GameServer::start` takes it as an argument, so every game server has one, and dropping the server closes them. The script crate calls only the role traits, so it builds for `wasm32` and holds no tier check.

| Who starts the server | Data store | Memory store and messaging |
|---|---|---|
| The player, alone or taking in friends | `SqliteDataStore` in the save folder | `InProcessMemoryHub` and `InProcessMessageHub` made in `player/src/session/roles.rs`, shared by every game server of the process |
| `placewright-server place` | `SqliteDataStore`, or `PostgresDataStore` with `--data-url` | `RedisMemoryStore` and `RedisMessaging` with `--redis-url` or `PLACEWRIGHT_REDIS_URL`; without one, hubs of its own process, which reach that server alone |

`run` and `agent` hand `--redis-url` to each game server they start in `PLACEWRIGHT_REDIS_URL`, as they hand `--data-url`, never on its command line; the URL is never written to the log. Each of their game servers is a process of its own, so without Redis none hears another's messages or reads another's memory store, and `run` and `agent` warn so when they start. See [the server executable](server-executable.md).

## Calls

Each `...Async` method checks its arguments at once and raises at the call if they are wrong. Otherwise it makes one request of its role and yields the calling thread. At the start of each step the runtime polls the three roles; each reply resumes its thread at that step's first resumption point, with the results, or with an error raised in the thread, which `pcall` catches. A data store's failure reads `the data store failed: <why>`, a memory store's `InternalError: <why>` and messaging's `the messaging failed: <why>`. What is to happen with a reply is a function kept with the request's id (`Then`).

An update, `UpdateAsync` and `IncrementAsync`, reads the key, makes the new value from the old, and writes it only if the key is still at the version read. A write that loses makes the value again from what its conflict holds and writes again, until one is saved or the function returns nil. The transform runs in a thread of its own and may not yield: one that does is closed, and the call fails with `UpdateAsync's transform function cannot yield`. An error in the transform fails the call with its message.

A client cannot reach them, as on Roblox: in a runtime that [follows a server](client-and-server.md), opening a data store raises `DataStore can't be accessed from client`, and the others `MemoryStoreService can only be executed by game server` and `MessagingService can only be executed by game server`. A runtime given no stores, as the headless `placewright run`, says `... is not available: this game was started with no stores`.

Their methods, and those of the other services, are lists of class, name and function in `runtime/services.rs`, which picks the function by the class a method is called on. The instances they give are outside the tree. A store is the same instance each time it is opened. Key infos, pages and what is on them are **loose**: each is freed once no script holds it, which is looked for each time their number has doubled.

## Values

A value crosses as JSON text, the same for all three, written and read by `values/json.rs`: nil, booleans, numbers, UTF-8 strings, buffers and tables. A table whose length is not zero is an array and may have nothing but the numbers up to that length; any other is keyed by strings, or by whole numbers, which become strings. Tables nest at most 400 deep. An empty table is an empty array. Infinity, what is not a number and buffers are objects marked as such, `{"m":null,"t":"buffer","base64":"..."}`, the form Studio's `JSONEncode` was seen to give them. Anything else is refused.

## DataStoreService

`GetDataStore(name, scope, options)`, `GetOrderedDataStore(name, scope)` and `GetGlobalDataStore()`. The scope is `global` by default. With `AllScopes` set in the options the scope must be `""`, and a key is its scope and its name, `scope/key`. A name, scope or key is 1 to 50 characters. The global data store has no name and the scope `u`, and is not listed.

| Method | Returns |
|---|---|
| `GetAsync(key, options)` | The value and a `DataStoreKeyInfo`, or nil twice |
| `SetAsync(key, value, userIds, options)` | The new version's id, a string; nil for an ordered store |
| `UpdateAsync(key, transform)` | The value saved and its key info, or nil if the transform returned nil. The transform gets the value and the key info, and returns the value, the user ids and the metadata |
| `IncrementAsync(key, delta, userIds, options)` | The new value |
| `RemoveAsync(key)` | The value removed and its key info, or nil twice |
| `BatchGetAsync(keys)` | Of an ordered store: `{key = {value = n}}` for the keys of up to 100 that have a value |
| `GetSortedAsync(ascending, pageSize, min, max)` | Of an ordered store: `DataStorePages` of `{key, value}`, both ends included |
| `ListKeysAsync(prefix, pageSize, cursor, excludeDeleted)` | `DataStoreKeyPages` |
| `ListVersionsAsync(key, direction, minDate, maxDate, pageSize)` | `DataStoreVersionPages` |
| `GetVersionAsync(key, version)`, `GetVersionAtTimeAsync(key, time)` | As `GetAsync` |
| `RemoveVersionAsync(key, version)` | Nothing |
| `OnUpdate(key, function)` | A connection. The function is called with each new value: at once for a write by this server, and within a minute for another's |

- **What a write does not give is not kept:** user ids and metadata are cleared by a write without them.
- **Ordered stores** hold whole numbers and give no key info.
- **The cache.** A `GetAsync` within 4 seconds of a read or write of the key through the same data store gives the same again, unless `UseCache` is false.
- **Pages** are asked for one entry longer than they are, which tells whether another follows. The sizes are 32 stores, 50 keys, 1024 versions and 50 sorted entries unless the script gives one. `Cursor` is the last name on the page, and empty on the last page.
- **Errors** start with the codes Roblox's guide lists, such as `105: Serialized value exceeds 4MB limit.`

**Budgets.** Each type of `DataStoreRequestType` has a budget for each server, filled at Roblox's rates for the server and each player in it, up to one minute's worth. A new server starts with a hundred minutes' worth, as Studio was seen to. An older type tells the least of the newer ones it stands for. `UpdateAsync` takes from reading and writing; a batch, one for each key. `SetRateLimitForRequestType` sets the rates within the ranges Studio gives. A request that finds its budget empty waits, in one of four queues of 30: writes and removals, the same for ordered stores, reads, and ordered reads and sorted lists. The output warns of each, and one more is refused with its code. A request never passes an earlier one of its key. Lists and versions do not wait: they are refused at once. One key may be read for 25 MB and written for 4 MB a minute; what finds no room waits in its queue.

## MemoryStoreService

`GetHashMap(name)`, `GetSortedMap(name)` and `GetQueue(name, invisibilityTimeout)`. A key or sort key is 1 to 128 characters, a value at most 32 KB encoded, and an expiration above 0 and at most 3,888,000 seconds, 45 days.

| Class | Methods |
|---|---|
| Hash map | `GetAsync`, `SetAsync`, `UpdateAsync`, `RemoveAsync`, `ListItemsAsync(count)`, which gives `MemoryStoreHashMapPages` of `{key, value}` |
| Sorted map | The first four, with a sort key beside each value, `GetRangeAsync(direction, count, lower, upper)` and `GetSizeAsync` |
| Queue | `AddAsync(value, expiration, priority)`, `ReadAsync(count, allOrNothing, waitTimeout)`, `RemoveAsync(id)` and `GetSizeAsync(excludeInvisible)` |

`SetAsync` returns whether it replaced a value. A read of an empty queue looks again every 2 seconds until its time is up, or for ever without one; then it gives an empty table and nil.

An error starts with the status Roblox's guide names: `InvalidRequest`, `ItemValueSizeTooLarge`, `DataStructureItemsOverLimit`, `DataStructureMemoryOverLimit`, `DataUpdateConflict`, after 20 tries of an update, `InternalError`, and `TotalRequestsOverLimit`. That last is for a server that used up its request units: 1000 a minute and 120 for each player, where a list or a read costs one for each item, and an update two.

## MessagingService

`PublishAsync(topic, message)` encodes the message and yields until the messaging has it. `SubscribeAsync(topic, callback)` yields until the subscription is in place and returns an `RBXScriptConnection`. Each message calls each callback of its topic in a thread of its own, at the next resumption point, with `{Data = <message>, Sent = <Unix time in seconds>}`; `Sent` keeps the milliseconds as a fraction. Data another program sent that is not JSON arrives as its text. A topic is 1 to 80 characters and a message at most 1024 bytes encoded, checked by the role: `the message was refused: ...`.

`Disconnect` stops the callback at once, and `Connected` turns false; a script that is stopped is disconnected. Callbacks of one topic share one subscription of the role; once a topic has no callback left and no subscription on its way, the server unsubscribes.

A server may send 600 messages a minute and 240 more for each player, hold 20 subscriptions and 8 for each player, and subscribe 240 times a minute; past those a call fails. It hears 120 messages a minute on a topic and 600 in all, which is one server's part of Roblox's limits for a whole game; more are lost.

## Left to the platform

- The request limits and the storage limit of a whole game, and the memory size of its memory stores: on Roblox they share out Roblox's machines. A self-hosted game has the developer's own, so the database decides.
- The limits for each partition of a memory store, which the guide gives as estimates, and the stores' dashboards.
- A buffer in the compressed form Studio gives when it is shorter, `zbase64`, is not read. We never write it.

**Proposed:** the rules that Roblox's pages do not give: returning nil when a transform cancels, the version id as the decimal string of the role's version, the words of every error not quoted from the pages or Studio, `Sent` with a fraction, the 20 tries, and each server's part of the limits of a whole game.
