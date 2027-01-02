# Replication

What crosses between the server and its clients. In Roblox's client–server model a change a client makes to its own tree stays on that client: that is the design and not a gap. A client reaches the server through [remotes](remotes.md), its character and what it simulates. How it works is in [client-and-server](../design/client-and-server.md) and [characters-over-the-wire](../design/characters-over-the-wire.md).

## From the server to clients

| What | State | Notes |
|---|---|---|
| Instances made, changed, moved and destroyed at run time | Built | In order, once a turn; a new subtree arrives whole |
| Properties, attributes, value objects, references between instances | Built | |
| `ServerStorage`, `ServerScriptService` | Built | Never told; what moves there is removed from clients |
| `ReplicatedStorage`, `ReplicatedFirst`, `Lighting`, `StarterGui`, `StarterPack`, `StarterPlayer` and the rest | Built | Told to every client |
| `PlayerGui`, `PlayerScripts`, `Backpack` | Built | Told to their player's client alone |
| Terrain | Built | Changed chunks; streamed by distance if the place streams |
| Streaming of instances by distance | Built | [Streaming](../design/streaming.md) |

## From a client to the server

| What | State | Notes |
|---|---|---|
| Its character's movement and `Humanoid` state | Built | Checked against speed limits of our own |
| The animations its character plays | Built | |
| Remotes | Built | See [remotes](remotes.md) |
| The loose parts it simulates | Built | See below |
| Anything else it changes | Stays on the client | As on Roblox |
| Sounds, with `SoundService.RespectFilteringEnabled` off | Built | `Play`, `Stop`, `Pause` and `Resume`; with it on, the default, they stay on the client |

## Network ownership

| Member | State | Notes |
|---|---|---|
| `BasePart:SetNetworkOwner` | Built | For the whole mechanism; the errors for a client, an anchored part and one outside `Workspace` |
| `BasePart:GetNetworkOwner` | Built | A part of a character, or welded to one, gives its player |
| `BasePart:SetNetworkOwnershipAuto`, `GetNetworkOwnershipAuto` | Built | |
| `BasePart:CanSetNetworkOwnership` | Built | With the reason |
| Ownership by nearness | Built | Within 40 studs of a living character. **Proposed:** the numbers |
| A `Humanoid` that is no player's | Built | Given by nearness and by `SetNetworkOwner` as any part, with what it sits in; the server's once it is dead |
| A push, a velocity or an older mover from a script | Built | On the side that simulates the part; a server's `ApplyImpulse` also on what is a player's only for being near |
| Parts a client's own scripts make | Built | That client simulates them, and no other side hears of them. See [how they meet the rest](../design/characters-over-the-wire.md#what-a-clients-scripts-make) |
| Parts another side moves | Built | Shown a tenth of a second in the past, between one word of the server and the next. **Proposed:** the delay |

## The session

| Member | State | Notes |
|---|---|---|
| `Player:Kick` | Built | The message is shown on the client |
| `Players.PlayerRemoving` | Built | On every way out, with its `PlayerExitReason` |
| `Player:GetNetworkPing` | Built | 0 in single player, where nothing crosses a network |
| `DataModel:IsLoaded`, `Loaded` | Built | The tree arrives whole, before any client script runs; see [loading](../design/remotes.md#loading) |
| `ReplicatedFirst:RemoveDefaultLoadingScreen` | Built | |
| `DataModel:BindToClose` | Built | The players are still there; see [the end of a game](../design/instance-tree.md#the-end-of-a-game) |

## The classes behind them

`NetworkPeer`, `NetworkReplicator`, `ClientReplicator`, `ServerReplicator` and `NetworkMarker` are what Roblox's own connection is made of. None is made here, so a script finds none.
