# Remotes, and how a player is disconnected

Part of the [headless core design](../core-design.md): `RemoteEvent`, `UnreliableRemoteEvent`, `RemoteFunction`, `BindableEvent` and `BindableFunction`; `Player:Kick`, `GetNetworkPing`, `game.Loaded` and the default loading screen. Each member's state is in [features/remotes.md](../features/remotes.md).

## Where each part is

| Part | Where |
|---|---|
| What a remote carries: `Argument`, `RemoteMessage`, `RemoteTarget` | `placewright_core::remote` |
| The methods, signals and callbacks, copying arguments, what waits | `placewright-script`, `remote/` |
| The bytes | `placewright_replication`, `messages/remote.rs` |
| The server's end: rate, size, which instances a client may name | `placewright-server`, `game/remotes.rs` |
| The client's end | `placewright-client`, `remotes.rs` |

The script runtime sends nothing. What scripts fire waits in an outbox for `Runtime::take_remotes`, and the host hands in what came from the other side with `Runtime::receive_remote(message, from)`, where `from` is the player on a server and none on a client. A host says it does this with `Runtime::carry_remotes`. A runtime whose host has not said so and that has a local player, as the headless command's can, plays both sides and hands each message to itself at the next resumption point. No code asks which tier it runs in.

A client in play spends at most `RECEIVING_A_FRAME` (4 ms) of a frame on what the server sent, so that a game that fires thousands of remotes at once does not hold one frame up for them all. Its scripts hear the calls `CALLS_AT_ONCE` (64) at a time, and what is left when the time is up is taken in the next frame, in the same order. Each frame in a row that leaves some gives the next as long again, so the client catches up. Until the player is let in, and once the connection has closed, everything is taken at once.

## Arguments

Every remote and bindable copies what it is given (`remote/carry.rs`):

- A table with something at 1 is a list: what it holds from there on, and nothing under any other key. Any other table keeps every key, as text. An instance as a key becomes `<Instance> (Name)`.
- Metatables are lost. A table that holds itself is the error `tables cannot be cyclic`. A table met twice becomes two.
- Across a remote, a function, a thread, a signal and a `TweenInfo` become nil. So does an instance the receiver does not have: on a client, one the server never told it of; on the server, one the client made. A `buffer`, an enum and `Enum` itself cross.
- A [mesh or an image the server made](solid-modelling.md#meshes-and-images-the-running-game-makes) that an argument names is sent before the remote, an answer to `InvokeServer` included, unless the client has it. An unreliable event may overtake it, and then names what is not there yet.
- **Nothing a client makes is taken by the server.** No message carries such a file from a client, and content that names one the server does not hold, or an `EditableMesh` or `EditableImage`, arrives as `Content.none`. Roblox documents no way for a client to give the server one.
- Through a bindable, functions and everything else pass as they are.
- Each listener is given tables of its own.
- At most 64 tables inside each other and 262,144 values in one call. **Proposed:** both.

What arrives is checked again as it is decoded: the same limits hold, and an enum item the class data does not have becomes nil.

## Events

- An event nothing listens to waits. At the first `Connect`, `Once` or `Wait`, what waits is delivered at the next resumption point, one event at a time for as long as something listens, so a loop of `Wait` hears each. At most 256 events and about 4 MiB wait on one remote for each client, and 1024 and 8 MiB on all remotes together; more are dropped, and the output says so once for each remote, in the words Roblox uses. What waits goes with the player who sent it. **Proposed:** the numbers.
- An unreliable event does not wait: with no listener it is dropped, and said once. It goes as a datagram. One whose arguments take more than 1000 bytes is not sent, and the output says by how much, as Roblox documents.
- `OnServerEvent` can be used on the server alone and `OnClientEvent` on a client alone; `FireServer`, `FireClient` and `FireAllClients` likewise.

**Order.** Each turn the server sends a client the changes to its tree, then what it is told of terrain and characters, and then what was fired, in the order it was fired. So an event finds the tree as it was at the end of the turn it was fired in, or later. Reliable events and invocations keep their order among themselves.

## Functions

- `InvokeServer` and `InvokeClient` yield until the other side answers, for as long as that takes. An invocation waits for its callback to be set, under the same limits as an event.
- A callback for the other side runs in a thread of its own and may yield. An error in it is reported where it ran and raised in the script that invoked it, with its message.
- At most 2048 callbacks, and 8 MiB of arguments, run for one client at a time. One more invocation is answered with the error "too many calls of InvokeServer wait for an answer", and the output says once that a callback may never return. Roblox documents no limit here. An error is better than a queue, since callbacks that never return would never empty one, and a script that waits for good says nothing of why. 2048 is four seconds of the most a client may call, so a slow data store or a shop that waits for a choice stays far below it. They are counted by user, so one who leaves and comes again begins no new count. **Proposed:** the numbers.
- A callback that runs when its player leaves runs on, since it may be saving what they did; its answer goes nowhere.
- `InvokeClient` to a client that never answers waits until the player leaves, as Roblox documents. How many of those a server makes is the game's own to choose.
- A player who leaves ends every `InvokeClient` that waits for that player with an error. A side that lacks the `RemoteFunction` answers with one.
- `BindableFunction:Invoke` runs the callback in the invoking thread itself, so its error and its waiting are the invoker's own.
- A callback can be set and not read, as on Roblox.

## What a client may do to the server

A client's word is untrusted. The server decides, for each client:

| Limit | What is past it |
|---|---|
| 500 `RemoteEvent` and 500 `RemoteFunction` calls a second, as Roblox documents | Waits its turn, in order |
| 500 `UnreliableRemoteEvent` events a second, as Roblox documents | Is dropped |
| 1 MiB of arguments a call. **Proposed** | Is dropped |
| 4096 calls or 8 MiB waiting their turn. **Proposed** | Waits with the client: nothing more it sends in order is read until there is room. An unreliable event is dropped |
| 16 MiB of what it was sent and has not read. **Proposed** | Its invocations wait, as their answers would only add to it |

What is dropped for being too much is said once in the server's output with the user's id, and an invocation that is dropped is answered with an error. A client names only instances it was told of. An answer to a call the server did not make to that client is dropped.

## Disconnecting a player

- **`Player:Kick(message)`** on the server closes the connection with `KICKED` and the message, after everything sent before it. A message over 500 bytes is replaced by `The game disconnected you.`, which is also what is said for none. The client shows it as it shows any [lost connection](loading-screen.md). A player kicked in `PlayerAdded` is told nothing of the place. On a client only the local player can be kicked, which closes its own connection and shows its message.
- **`Players.PlayerRemoving(player, reason)`** fires on every way out: a closed or lost connection, a kick, the same user joining from elsewhere, and the server stopping. Its listeners run before the `Player` and its character are destroyed, so they find `leaderstats` and the rest under it. `reason` is `CreatorKick` for a kick by a script and `Unknown` otherwise.
- **A server that stops** runs what its scripts [bound to the end](instance-tree.md#the-end-of-a-game) while those who play still play. Nobody else is let in. Then the players leave.
- **`Player:GetNetworkPing()`** is the connection's round trip in seconds. The server reads it from QUIC once a second and tells the client its own; in one process it is 0. On a client only the local player may be asked.

## Loading

A client is given the whole tree at once, so its scripts start with everything there. Those of `ReplicatedFirst` start first; then `game:IsLoaded()` turns true and `game.Loaded` fires; then the others start. On a server `IsLoaded` is always true.

`ReplicatedFirst:RemoveDefaultLoadingScreen()` takes [our loading screen](loading-screen.md) away as soon as the renderer can draw. It also goes 5 seconds after the player was let in if there is anything in `ReplicatedFirst`; Roblox documents a few seconds. **Proposed:** the 5.
