# Teleports

Part of the [headless core design](../core-design.md): how players move between the places of a game, what crosses, and what scripts see of it. How each place gets its id is in [the packager](../packager.md).

## The way of a teleport

1. A script of the server calls `TeleportAsync` or its like; or a script of a client calls `Teleport`, which its client sends the server as a `TeleportWish`, always for its own player.
2. The server puts a `ServerAsk::Teleport` to the coordinator through its [`Door`](client-and-server.md#joining-a-server) as a `ServerNotice::Asked`, with a number, and goes on running.
3. The coordinator picks the server, starting one if it must, gives each player a seat there and answers with a `Teleported`: the server's `JobId` and, for each player, its address and a [ticket](tickets-and-build-id.md#tickets). The answer reaches the server through the launcher that runs it (`Launcher::tell`).
4. The server tells each player's client `TeleportWord::Go`: the answer, the teleport data and an interface to show on the way.
5. The client hands its host a `Departure`. The host drops the client, which closes the connection, so the first server hears the player leave and fires `PlayerRemoving`; it makes another client on a connection to the new server and joins with the ticket.
6. The new server admits the ticket and has the player's `GetJoinData` ready before `PlayerAdded` fires.

It is the same in every tier: only the wiring says how a server's ask reaches the coordinator, which is a channel in one process, [control lines](server-executable.md#the-launchers-control-lines) to a child process and the [agents' paths](http-api.md#agents) across machines. A server started by hand has no coordinator, and every teleport from it fails with `Failure`.

A client that has not gone 30 seconds after it was told to, when its ticket is no longer good, stays: its seat is given back and its teleport fails with `Failure`.

## Which server

| Asked for | Goes to |
|---|---|
| Nothing more | A public server of the place with room for everyone, or a new one |
| `ServerInstanceId`, `TeleportToPlaceInstance` | The running public server of that `JobId`; `GameEnded` if there is none, `GameFull` without room |
| `ShouldReserveServer` | A new reserved server |
| `ReservedServerAccessCode`, `ReservedServerId`, `TeleportToPrivateServer` | That reserved server, started if it is not running |
| `VipServerId` | Nowhere: `GameNotFound`, since a game here has no private servers of players |

- **A game of one place** goes to that place whatever id is named. In any other game an id that is no place of the game is `GameNotFound`.
- Players teleported together arrive in one server or not at all. At most 50 go at once.
- A **reserved server** is a place, an access code and a `PrivateServerId`, both random. Nobody joins it but by teleport. It stops when it empties and starts again when the code is used. The coordinator keeps the codes for as long as it runs.

## Data

The data of a teleport is plain values, encoded as a [remote's arguments](remotes.md) are; an instance is left out with an error in the output. It goes with the client from one server to the next. The ticket holds its SHA-256, so data a client has changed or left out is dropped, with a warning, and the player arrives with none. Where the player came from, with whom and by whose script is in the ticket too: the coordinator says it, never the client. **Proposed:** at most 1 MiB.

`Player:GetJoinData()` gives `SourceGameId`, `SourcePlaceId`, `TeleportData`, `Members` for a group, and `ReservedServerAccessCode`, only of a teleport that a script of a server asked for: a client's own data is not to be trusted, as Roblox documents. The client reads its data with `GetLocalPlayerTeleportData` either way.

## What scripts see

- `TeleportAsync` yields until the coordinator has answered, and gives a `TeleportAsyncResult` when it was given `TeleportOptions`.
- A refusal is told by `TeleportInitFailed` on the server and on the player's client, with options to try again; the client's do not hold a reserved server's code. `ReserveServerAsync`, `GetPlayerPlaceInstanceAsync` and `TeleportPartyAsync` raise it instead. Wrong arguments always raise.
- `Player.OnTeleport` fires on both sides: `RequestedFromServer`, `Started`, `InProgress` for a server's teleport; `Started`, `WaitingForServer`, `InProgress` for a client's own; `Failed` when it fails.
- A player on the way already is `IsTeleporting`. `Flooded` is never given.
- `SetTeleportGui` and the methods' own GUI argument give an interface that arrives with the client: it lies under `CoreGui`, over the world, from the start of the scripts of `ReplicatedFirst` until the world can be seen, unless a script takes it. While one server is left and the next is joined, the [loading screen](loading-screen.md) shows. `LocalPlayerArrivedFromTeleport` fires after the scripts of `ReplicatedFirst` start and before `game.Loaded`.
- `SetTeleportSetting` keeps values on the client from place to place, until the game is closed.
- A named spawn (`TeleportToSpawnByName`) is used if it is enabled and open to the player's team.
- `SocialService`'s parties are the platform's: `PartyId` is empty and a party has nobody in it. `PromptExperienceDetailsAsync` raises.

## Where the code is

| Crate | Holds |
|---|---|
| `placewright-roles` | `coordinator/teleport.rs`: `Teleport`, `ServerAsk`, `ServerReply`, `Arrival`, and the in-process coordinator's side |
| `placewright-login` | `servers.rs`: an ask and an answer as one word of text |
| `placewright-replication` | `teleport.rs`: `ServerFacts`, `TeleportWord`, `TeleportWish` and the data's bytes |
| `placewright-script` | `teleport/`: the methods, options, events and what a client takes along |
| `placewright-server` | `game/teleports.rs`: the game server's side |
| `placewright-client` | `teleports.rs`: `Departure` and joining from one |

The tests are `crates/script/tests/all/teleports.rs`, `crates/player/src/tests/teleports.rs` (alone, with friends, and with server processes), `crates/player/tests/all/packaged.rs` (a packaged game) and one of the [browser checks](browser-client.md).

**Proposed:** the 1 MiB, the 30 seconds, the loading screen between the two servers, and a coordinator that forgets its reserved servers when it stops.
