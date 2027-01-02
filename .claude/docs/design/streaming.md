# Instance streaming

Part of the [headless core design](../core-design.md): which of a place's instances each client has, with `Workspace.StreamingEnabled` on. Terrain is streamed beside them, as [client and server](client-and-server.md#streaming-the-terrain) says. It follows Roblox's guide to streaming and what Studio was seen to do.

| File | Holds |
|---|---|
| `placewright_replication`, `server_end/units.rs` | What comes and goes as one, and where it is |
| `server_end/foci.rs` | The points a client is streamed around |
| `server_end/streaming.rs` | What a client is to have each turn, and what it is told of it |
| `server_end/distant.rs` | What stands for models a client does not have |
| `client_end/client.rs` | `Mirror`: putting an instance aside and bringing it back |
| `placewright_client`, `streaming.rs` | Pausing, letting go, requests, low memory |
| `placewright_script`, `world/streaming.rs` | What scripts call and hear |

## What streams

Only what is under `Workspace` streams, and of that only parts, and models that say so. A folder, a value or a script outside such a thing is told to every client at once.

- A **part** is a unit with what is under it. A part under a far part brings the outer one when it is near itself; a far part under a near one does not come with it.
- `ModelStreamingMode`: an **Atomic** model is one unit, near when any part of it is; one with no part is told at once. A **Persistent** one is told to every client whatever the distance; inside an atomic model it makes the whole of that persistent. A **PersistentPerPlayer** one is persistent for the players `AddPersistentPlayer` gave it and atomic for the others. A **Default** or **Nonatomic** model is told at once, and its parts come one by one; with `Workspace.ModelStreamingBehavior` `Improved` it comes with the first of its parts and goes with the last.
- A **player's character** is always with its own player, and is atomic to the others.
- What a joint or a constraint joins comes and goes together, unless an anchored part is among it.
- A **distance** is from a focus to the nearest point of the nearest part.

## Around what

A client's foci are its `Player.ReplicationFocus`, or else its character; the parts given with `AddReplicationFocus`; and the points asked for with `RequestStreamAroundAsync`, each until 5 seconds after it has come. With `PredictiveStreamingMode` `Enabled`, the spawns a player may appear at next while it has no character, and a place a script has just moved something of it to, are foci too. A player with none keeps its last; one that never had one is streamed nothing but what every client has.

## Each turn

The host calls `Replicator::stream` after `gather` and before `changes`, and `streamed` after the terrain.

1. The first list holds what is within `StreamingMinRadius` and the client's character. The persistent models are in the next, and then `Workspace.PersistentLoaded` fires on the server, and on the client once its scripts have started.
2. What is within `StreamingTargetRadius` follows, nearest first, at most 256 instances a turn.
3. Under `StreamOutBehavior` `Opportunistic`, what is 32 studs beyond the target radius goes out. Under `LowMemory` and `Default` it does when the client says that it is short of memory: its radius then shrinks by a quarter every few seconds, never under the least. The player asks the system every 2 seconds and is short with less than 512 MB free; a page is with 3 GB taken. What a client [simulates](characters-over-the-wire.md#loose-parts) stays until it does not.
4. `ToClient::Areas` tells how far round each focus everything has come. [Parts of the client's own](characters-over-the-wire.md#what-a-clients-scripts-make) stand still beyond that.

**Proposed:** those numbers, that a client is looked at five times a second or when a focus jumps 32 studs, and the units of joined parts.

## Going out and coming back

`Change::StreamOut` takes an instance and what is under it out of the client's tree: its `Parent` is nil and `ChildRemoved` and its kin fire. The `Mirror` keeps it aside under its name. When it comes back it is the same instance: what the client did to its properties is undone, what a client's script put under it is still there, and a reference to it held all along.

One that no script holds or listens to, that runs no script and holds nothing of the client's own is let go of after 10 seconds (**Proposed**), and is made anew if it comes back; what refers to it is then told again.

## Standing still

`Workspace.StreamingIntegrityMode` says when a client's game stands still, by the areas it was last told and 16 studs more (**Proposed**), for the word is a moment old:

| Mode | Stands still |
|---|---|
| `MinimumRadiusPause` | All the client simulates, while not everything within `StreamingMinRadius` of the focus has come |
| `PauseOutsideLoadedArea` | The player's character, while any corner of its box is outside every area |
| `Disabled`, `Default` | Nothing. **Proposed** for `Default`, which Roblox says may change |

`Player.GameplayPaused` is then true on the client, which tells the server. The player reads "Gameplay paused" unless `GuiService:SetGameplayPausedNotificationEnabled(false)`: a `ScreenGui` in the client's own `CoreGui` whose look is ours.

## Models seen from afar

A model whose `LevelOfDetail` is `StreamingMesh` or `SLIM`, and with `Workspace.EnableSLIMAvatars` every character, is drawn where the client does not have it: `ToClient::Distant` gives up to 64 of its largest parts, each as its bare shape in its colour, and again within a second of a change. No script sees them and nothing meets them. A part's own takes its place when it comes. Roblox draws one coarse mesh round the model for the first and a composite with images for the second; that both are bare shapes here is **Proposed**. `Automatic` and `Disabled` show nothing.

## Not acted on

`StreamingAdaptiveRadius`, `FrustumStreaming` and `MeshStreamingAndImprovedLods` have no public description of what they do. They are kept as properties.
