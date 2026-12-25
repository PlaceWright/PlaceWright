# Data stores, memory stores and messaging

Every member a script can use of `DataStoreService`, `MemoryStoreService`, `MessagingService` and what they give. How they work is in [design/store-services.md](../design/store-services.md). All of it works in single player and on a server, over a file or Postgres, and in one process or through Redis. A client cannot reach them, as on Roblox.

| Member | State | Notes |
|---|---|---|
| `DataStoreService:GetDataStore`, `GetOrderedDataStore`, `GetGlobalDataStore` | Built | |
| `DataStoreService:ListDataStoresAsync` | Built | |
| `DataStoreService:GetRequestBudgetForRequestType`, `SetRateLimitForRequestType` | Built | |
| `GlobalDataStore:GetAsync`, `SetAsync`, `UpdateAsync`, `IncrementAsync`, `RemoveAsync` | Built | With key info, user ids, metadata and the 4-second cache |
| `GlobalDataStore:BatchGetAsync` | Built | On ordered stores, as documented |
| `GlobalDataStore:OnUpdate` | Built | Deprecated on Roblox |
| `DataStore:ListKeysAsync`, `ListVersionsAsync`, `GetVersionAsync`, `GetVersionAtTimeAsync`, `RemoveVersionAsync` | Built | |
| `OrderedDataStore:GetSortedAsync` | Built | |
| `DataStoreOptions.AllScopes`, `SetExperimentalFeatures` | Built | The second changes nothing: what it chose is all there |
| `DataStoreSetOptions`, `DataStoreIncrementOptions`: `SetMetadata`, `GetMetadata` | Built | |
| `DataStoreGetOptions.UseCache` | Built | |
| `DataStoreKeyInfo`: `CreatedTime`, `UpdatedTime`, `Version`, `GetUserIds`, `GetMetadata` | Built | |
| `DataStoreInfo`, `DataStoreKey`, `DataStoreObjectVersionInfo` | Built | Every property |
| `Pages`: `GetCurrentPage`, `AdvanceToNextPageAsync`, `IsFinished`, and `Cursor` | Built | |
| `MemoryStoreService:GetHashMap`, `GetSortedMap`, `GetQueue` | Built | |
| `MemoryStoreHashMap`: `GetAsync`, `SetAsync`, `UpdateAsync`, `RemoveAsync`, `ListItemsAsync` | Built | |
| `MemoryStoreSortedMap`: `GetAsync`, `SetAsync`, `UpdateAsync`, `RemoveAsync`, `GetRangeAsync`, `GetSizeAsync` | Built | |
| `MemoryStoreQueue`: `AddAsync`, `ReadAsync`, `RemoveAsync`, `GetSizeAsync` | Built | |
| `MessagingService:PublishAsync`, `SubscribeAsync` | Built | |

| Behaviour | State |
|---|---|
| Size limits of names, keys, values, metadata and messages | Built |
| Budgets, queues and throttling of one server, and the throughput of one key | Built |
| Versions kept 30 days, one an hour, and marks of removed keys | Built |
| Limits of a whole game's requests and storage | The platform's: [why](../design/store-services.md#left-to-the-platform) |
| The number of user ids a key may have | No limit; Roblox's is not documented |

## The classes behind them

| Class | State | Notes |
|---|---|---|
| `StandardPages`, `DataStorePages`, `DataStoreKeyPages`, `DataStoreListingPages`, `DataStoreVersionPages`, `MemoryStoreHashMapPages` | Built | What the calls that list give |
| `MemoryStoreService:GetDistributedCounter`, `MemoryStoreDistributedCounter` | Not built | On no public page |
| `QueueService`, `StandardQueue`, `QueueMessage` | Not built | On no public page |
