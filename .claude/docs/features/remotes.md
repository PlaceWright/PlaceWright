# Remote events and functions

Every member of the remotes and bindables, as scripts see it. How they work is in [design/remotes.md](../design/remotes.md). Every row works in single player, between processes and in the browser.

| Member | State | Notes |
|---|---|---|
| `RemoteEvent:FireServer` | Built | From a client; the server's listeners get the player first |
| `RemoteEvent:FireClient`, `FireAllClients` | Built | From the server |
| `RemoteEvent.OnServerEvent`, `OnClientEvent` | Built | Events wait for a first listener |
| `UnreliableRemoteEvent`, the same members | Built | Datagrams; not sent past 1000 bytes; dropped with no listener |
| `RemoteFunction:InvokeServer`, `InvokeClient` | Built | Yield; errors cross back; a player who leaves ends the wait |
| `RemoteFunction.OnServerInvoke`, `OnClientInvoke` | Built | May yield |
| `BindableEvent:Fire`, `Event` | Built | |
| `BindableFunction:Invoke`, `OnInvoke` | Built | |

| Behaviour | State |
|---|---|
| Lists, tables with text keys, mixed tables, lost metatables, cyclic tables refused | Built |
| Functions, threads and instances the other side lacks become nil | Built |
| `buffer`, enums, enum items and every value type but `TweenInfo` cross | Built |
| Order against changes to the tree | Built |
| 500 requests a second for each client and kind | Built |
| Limits of our own on what a client may send, and on the callbacks that run for it | Built, **Proposed** |

## The classes behind them

`BaseRemoteEvent` is what a `RemoteEvent` and an `UnreliableRemoteEvent` are, for `IsA`.
