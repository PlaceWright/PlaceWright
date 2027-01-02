# Client and server

Part of the [headless core design](../core-design.md): which side does what, the replication messages, joining, leaving and a frame of both sides. Characters across the boundary are in [characters-over-the-wire.md](characters-over-the-wire.md).

A game server and a client each have their own `DataModel`, class data, Luau state, scheduler and physics world, in one process as in two. They share nothing: a `GameServer` is made from a tree, a `Listener` and a `Door`, a `Client` from a `Connection`, and whatever one knows of the other arrived as a message of bytes. `placewright-replication` holds the messages and both ends of them; the `server` module of `placewright-server` holds `GameServer`, and `placewright-client` holds `Client`, which the native player and the [browser client](browser-client.md) both run. The simulation each side steps and the step counter, `Pace`, are in `placewright-simulation`, which both link, with the reading and writing of [a character's tracks](characters-over-the-wire.md) as messages carry them (`tracks`); `placewright-server` re-exports them as its `simulation` and `pace` modules. The player runs the server on a [thread of its own](roles.md#the-players-wiring), which compiles only while the two share no tree and no runtime.

What is told to clients and the order of a frame follow Roblox and are decided; the messages themselves are **Proposed**, since the next slices add to them and reshape them. The server does not search its tree for changes: it reads the tree's [journal](instance-tree.md#the-instance-tree).

## Which side does what

| | Game server | Client |
|---|---|---|
| Tree at the start | The place, loaded from its file, and the [default scripts](client-scripts.md#the-default-scripts) | The root, the `Workspace` its runtime makes for the `workspace` global, and its own `Camera` in it |
| `Workspace.CurrentCamera` | The place's own, which no client is told of | Its own, made when the client is; nothing of it is sent |
| Scripts | Every `Script` that [starts with the place](scheduler-and-luau.md#setting-a-property-from-a-script) | [Client scripts](client-scripts.md), the default control, camera and animation scripts among them |
| Players and characters | Makes and destroys them, chooses the spawn, respawns | Receives them, and fires their signals on its copy |
| `Players.LocalPlayer` | Nil | The `Player` the server named |
| Characters it moves | Those that are no player's and no client [owns](characters-over-the-wire.md#loose-parts). A player's it [follows](characters-over-the-wire.md#the-character-across-the-wire), and may move by [correction](characters-over-the-wire.md#the-character-across-the-wire) | Its own player's, and those that are no player's which it [owns](characters-over-the-wire.md#loose-parts). [Other players'](characters-over-the-wire.md#other-players-characters) it draws where the server says they were |
| Physics | Its own world, which moves every unanchored part no client [owns](characters-over-the-wire.md#loose-parts) | Its own world, which moves the unanchored parts it [owns](characters-over-the-wire.md#loose-parts) and those [its scripts made](characters-over-the-wire.md#what-a-clients-scripts-make), and holds the others where the server puts them |
| Health and death | Decides: `Health`, the fall below `FallenPartsDestroyHeight`, death | [Watches its copy](players.md#health-and-death) |
| Animation | Plays on each player's character the tracks its client says play | Plays on its copy |
| Input, the camera, drawing | None | All of it |

This is as on Roblox, from its public documentation: a `Script` runs on the server and a `LocalScript` on the client, `LocalPlayer` is nil on the server, and a player's client simulates that player's character ([character ownership](../project-overview.md#character-ownership)).

## The messages

A connection carries `ToClient` one way and `ToServer` the other, each a [frame](transport.md#the-frame). Every message is on the reliable channel but what moves, unreliable events and pings, which go as datagrams.

| Message | Kind | Channel | Holds |
|---|---|---|---|
| `ToClient::Changes` | 1 | Reliable | Whether it is the last of its list, and up to 1024 changes |
| `ToClient::LocalPlayer` | 2 | Reliable | The `Player` that is the client's own, and the server's `JobId`, game, place and `PrivateServerId`, and whether the player was teleported here |
| `ToClient::Correct` | 3 | Reliable | A correction number, the root part of the client's character and the `CFrame` to put it at |
| `ToClient::Moved` | 4 | Unreliable; reliable at rest | Where [another player's character](characters-over-the-wire.md#other-players-characters) is: a sequence number, the server's time, the root part, its `CFrame` and velocity, and whether it is at rest: 91 bytes as a frame |
| `ToClient::States` | 5 | Reliable | Another player's `Humanoid` and the states it entered, in order (at most 64) |
| `ToClient::Animation` | 6 | Reliable | Another player's `Animator` and its tracks, as `ToServer::Animation` holds them |
| `ToClient::Terrain` | 7 | Reliable | A `Terrain` and chunks of its grid that changed, as `SmoothGrid` lays out a grid, or the gists of [chunks out of range](#terrain-out-of-range); see [the terrain](#the-terrain) |
| `ToClient::Remote` | 8 | Reliable; unreliable for an `UnreliableRemoteEvent` | An event, an invocation or an answer: see [remotes](remotes.md) |
| `ToClient::Ping` | 9 | Reliable | The client's round trip in seconds and the time on the server, once a second |
| `ToClient::Own` | 10 | Reliable | A group of [loose parts](characters-over-the-wire.md#loose-parts) the client simulates: its number, an epoch and the parts |
| `ToClient::Disown` | 11 | Reliable | The number of a group it no longer simulates |
| `ToClient::Clock` | 12 | Reliable | The server's time of the list of changes that comes next, sent before one that holds a `CFrame` or a velocity |
| `ToClient::Teleport` | 14 | Reliable | What becomes of the player's [teleport](teleports.md): a state, the server to leave for, or why it stays |
| `ToClient::Effect` | 15 | Reliable | An effect, and what a script of the server asked of it: an `Emit` with its count, a `Clear` or a `SetTextureOffset` |
| `ToClient::Areas` | 17 | Reliable | In a place that [streams](streaming.md): up to 256 points and how far round each everything has come |
| `ToClient::StreamedAround` | 18 | Reliable | The number of a request whose place has come |
| `ToClient::PersistentLoaded` | 19 | Reliable | Nothing: the persistent models have come |
| `ToClient::Distant` | 20 | Reliable | A model and up to 64 parts [drawn in its place](streaming.md#models-seen-from-afar): name, `CFrame`, size, colour and shape |
| `ToServer::Join` | 1 | Reliable | The client's [build id](tickets-and-build-id.md#the-build-id), then the [ticket](tickets-and-build-id.md#tickets)'s bytes, empty for none, then the data of a [teleport](teleports.md#data), empty for none, then the locale of [the player's machine](localization.md#the-players-language). Who is joining is what the ticket says. The build id is first and stays first |
| `ToServer::Moved` | 2 | Unreliable; reliable at rest | A sequence number, the last correction taken, the root part, its `CFrame` and velocity, and the `Humanoid`'s `MoveDirection`: 98 bytes as a frame |
| `ToServer::Humanoid` | 3 | Reliable | The `Humanoid`, the states it entered since the last, in order (at most 64), its `FloorMaterial` and whether it jumped |
| `ToServer::Animation` | 4 | Reliable | The `Animator` and, for each track that plays or fades out (at most 64): a key, the `AnimationId`, whether it plays and loops, its priority, time, speed, weight, the weight it fades to and how fast |
| `ToServer::Remote` | 5 | As `ToClient::Remote` | The same |
| `ToServer::Parts` | 6 | Unreliable; reliable at rest | A sequence number and up to 12 bodies the client simulates: the epoch, the root part, its `CFrame` and both velocities |
| `ToServer::Sound` | 7 | Reliable | A `Sound` a script of the client played or stopped, and whether from its start; sent only with `SoundService.RespectFilteringEnabled` off |
| `ToServer::Ask` | 8 | Reliable | What the player [asks for its character](characters-over-the-wire.md), such as a tool in its hand, and every other [word](#words): a number for what, the instance it is about, if any, numbers and texts |
| `ToServer::StreamAround` | 11 | Reliable | A number and the point a script asked to have streamed |
| `ToServer::Paused` | 12 | Reliable | Whether the client's game stands still |
| `ToServer::LowMemory` | 13 | Reliable | Whether the client is short of memory |

A change is one of:

| Change | Holds | The client |
|---|---|---|
| `Service` | A wire name and a class | Finds its service of that class, or makes it |
| `Create` | A wire name and a class | Makes an instance with no parent |
| `Set` | A wire name, a property and a value | Sets the property, whatever its tags. `Name` is a property here |
| `Parent` | Two wire names | Puts the first under the second |
| `Remove` | A wire name | Destroys the instance and everything under it |
| `StreamOut` | A wire name | Takes the instance out of its tree and [keeps it aside](streaming.md#going-out-and-coming-back) |
| `Own` | Two wire names, a class and a name | Takes the first to be [its own copy](client-scripts.md#what-a-server-script-changes-in-it), the child of the second of that class and name, which it puts there if it has yet to |

- An instance crosses as a **wire name**, a `NetId`: a number the server gives out once and never again. It crosses as a `varint`, one to three bytes for most. An `InstanceId` never crosses. The client's `Mirror` keeps which of its instances stands for each name.
- A **property** is one byte for each of those told most often, its place in `OFTEN` (`message.rs`), whose order is part of the format; any other is a zero and its name.
- A **value** is a tag byte and its fields, little-endian. Every variant of [`Value`](values-and-class-data.md#values) has one. A reference to an instance the client was not told of crosses as a reference to none, and is [told again](#what-a-client-is-told) once the client has the instance.
- An **`Other`** crosses as its type name and bytes that the replication crate does not read. The host gives the sending end a coder and the receiving end its reverse; the player gives `placewright_classdata::wire`, which knows the `rbx_types` value inside. A value the coder turns down is not told, and the rest of the instance still is.

| `Other` | Types |
|---|---|
| Cross | `Attributes`, `Axes`, `BrickColor` (`TeamColor`), `Faces`, `MaterialColors`, `OptionalCFrame`, `Ray`, `Region3`, `Region3int16`, `SecurityCapabilities`, `Tags`, `UniqueId`, `Vector2int16`, `Vector3int16`; and, held undecoded because the class data does not know the property, `BinaryString`, `Bool`, `Enum`, `Float32`, `Float64`, `Int32`, `Int64`, `SharedString`, `String` |
| Do not cross | `Ref` held undecoded, which names an instance of the file it came from; `NetAssetRef`; `AssetContentMap`; and any other type held undecoded because the class data does not know the property: the vectors, colours, `CFrame`, `Content`, `ContentId`, `EnumItem`, `Font`, the ranges and sequences, `PhysicalProperties`, `Rect`, `UDim`, `UDim2` |

- A list of changes is cut into messages of at most 1024. The client applies none of a list until its last message has arrived, and then all of it before any script runs.

## What a client is told

`Replicator::attach(&mut DataModel)` turns the tree's [journal](instance-tree.md#the-instance-tree) on. Once a turn the host calls `gather(&mut DataModel, views)`, which takes the journal and notes in each client's `ClientView` the instances that moved and the properties that were set, each once however often it changed; then `changes(&DataModel, &mut ClientView)` for each client, which turns that client's notes into changes by reading the tree as it is. So a change is told however it was made, with a signal or quietly, and one undone within the turn is not told. A view remembers, for each instance its client has, the wire name and the parent it was told; it does not remember values. A client that has been told nothing is given everything by a walk, once.

- **Told:** every service but `ServerScriptService` and `ServerStorage`, with everything under it and every property that is explicitly set, the hidden ones too. Roblox replicates neither of those two services. The `Terrain` is among them: its `SmoothGrid` crosses whole, as the server's [live grid](terrain.md#the-live-grid) is then, and its `MaterialColors` through the coder for values the core does not decode, so a client draws the terrain the server holds. After that only [the chunks that change](#the-terrain) cross.
- **Not told:** the `Source` of a `Script`, unless its `RunContext` is Client, because a client does not run it.
- **Not told:** a `Camera` that is a child of `Workspace`, anything under it, and `Workspace.CurrentCamera`. Each client has its own; Roblox's reference pages label the class and the property "Not Replicated". A `Camera` anywhere else, as in a `ViewportFrame`, is told.
- **Told to one client:** a `PlayerGui`, `PlayerScripts` or `Backpack` that is a child of a `Player`, and everything under it, go to that player's client alone. Roblox's reference pages label `PlayerGui` "Player Replicated" and `PlayerScripts` "Not Replicated". For `Backpack` they show it reached from a server script and from its owner's client and say nothing of other clients, so it is kept from them as the other two are.
- **Not told:** what the host's skip test names, and everything under it. The player's server gives `defaults::is_default`, so no [default script](client-scripts.md#the-default-scripts) crosses, but for [what a script of the server changed](client-scripts.md#what-a-server-script-changes-in-it) in the animation script of the client's own character.
- **Not told to its owner:** the `CFrame` and `AssemblyLinearVelocity` of a part under the character of the client's own player, once the part has been made, while its `Humanoid` is not dead. That client moves it; a move the server makes reaches it as a [correction](characters-over-the-wire.md#the-character-across-the-wire). Once it is dead, the parts its broken joints let go are the server's and are told.
- **Not told to its owner:** the `CFrame` and velocities of a [loose part](characters-over-the-wire.md#loose-parts) the client simulates, but for what the server itself did to them.
- **Not told:** a joint's `Transform`. Each side poses its joints from the tracks it plays.
- **Told once, not each turn:** where a part of a [welded body](characters-over-the-wire.md#loose-parts) is, but for its root part; and nothing of a body that has hardly moved, nor of a [push](characters-over-the-wire.md#loose-parts) on it that has hardly changed.
- **Not told as changes:** the `CFrame` and `AssemblyLinearVelocity` of any part of a player's living character once the part has been made, and its `Humanoid`'s `State`. Each other client is sent them as [a stream](characters-over-the-wire.md#other-players-characters) instead.

- **Told by distance:** what is under `Workspace` in a place that [streams](streaming.md).

An instance that comes into what a client is told of is made there with all it holds, as at joining; one that leaves it is removed there. That covers a move to or from `ServerStorage`, into or out of another player's `Backpack`, and a destruction.

The changes of one call are in this order:

1. Every new instance is made, and every one the client has of its own is named.
2. The new instances get their properties.
3. New instances go under their new parents, so a new subtree is whole before it is attached, in whatever order the server built it.
4. New subtrees go under parents the client already has, and instances that moved are moved. One that moved gets its changed properties just before it goes, so it arrives as it is there.
5. The other instances the client already has get their changed properties.
6. Instances that are gone are removed: one `Remove` for the top of each subtree that left, or one `StreamOut` if it is only out of range.

So when a client hears that its `Player.Character` changed, the new character is whole and in `Workspace`, and the old one is still there. Roblox promises less: there an instance can arrive before its children, which is why its client scripts wait with `WaitForChild`.

Where [events are heard at once](instance-tree.md#deferred-and-immediate) the client's scripts hear each change as it is applied, with those after it still to come: a new folder is heard of, with its attributes and still empty, then the changed properties of a part that moves into it, while the part is where it was, and then the move. This is the order a client was observed to hear in Studio. Where they are deferred the whole list is applied first.

**References.** A property that refers to an instance the client lacks is told as a reference to none, and the view notes it. When the client is given that instance, the property is told again in the same list, though nothing set it.

## Words

What an engine part on one side tells its other half, as a click on a detector or a line of chat, is a `Word` of `placewright_core::word`: a number for what, an instance, up to 64 numbers and 8 texts of 8192 bytes. `say` leaves it with the `Player`, the host carries it, and `take_heard` gives it to whoever its kind is for: kinds under 32 are what a player asks for its character, from 32 the [interaction](interaction.md)'s and from 64 the [chat](chat.md)'s. A client's goes as `ToServer::Ask`. A server's goes to that player's client among the changes, after those made before it, as a set of a property that no `Player` has, so what it is about is there when it is heard. At most 256 of a player wait.

## The terrain

A write to a running place's terrain changes its [live grid](terrain.md#the-live-grid) and leaves `SmoothGrid` as it was, so the property is not what a client is told after joining. `placewright_replication::terrain` carries the grid instead:

- Wherever `SmoothGrid` is told, as at joining, its value is the live grid's bytes, made again only after a change; while nothing has been written to the grid since the property was set, the property's own bytes. The replicator reads each new value of the property once to tell. A new value set on the server crosses that way too, in that turn's changes. In a place that [streams](#streaming-the-terrain), only the chunks near the client cross so. A `Terrain` with no `SmoothGrid`, as a place saved with no land has, is told the grid all the same, so what its scripts build reaches the clients.
- Once a turn, after `gather`, the host calls `Replicator::terrain`, which reads the chunks changed since its last look; then, for each client that has been given the tree, after its changes, `Replicator::terrain_for`, which gives the `ToClient::Terrain` messages that client is sent. A chunk's bytes replace it whole, and an empty chunk's take it out.
- In a place that does not stream, every client is sent the same: the chunks changed, oldest change first. One record of what was sent serves every client, and a client that joins needs nothing but the tree.
- A turn sends a client at most `TERRAIN_BYTES_PER_TURN`, 32 KiB of chunks, and at least one chunk; the rest waits for the next turn. A chunk changed again while it waits is sent once, as it is when sent. A message holds at most `TERRAIN_BYTES_PER_MESSAGE`, 8 KiB, unless it holds one chunk alone. **Proposed:** both numbers.
- A new value of `SmoothGrid` sends nothing as chunks: the grid crosses with it, the chunks that waited included.
- The client brings the live grid of its own `Terrain` up to date with its `SmoothGrid` and puts the chunks in, through `Mirror::apply_terrain`; its drawing and physics follow the grid's record of what changed, so a chunk taken out loses its mesh and its colliders. A message for an instance that is not a terrain it has, or with bytes that do not read, changes nothing.

One voxel written in [the terrain place](../terrain-place.md), whose grid is 141,356 bytes, crosses as 664 bytes on the wire; a box of 10 voxels a side across a chunk's corner, as 3,647.

### Streaming the terrain

With `Workspace.StreamingEnabled` on, each client holds only the terrain near it, and only [the instances](streaming.md) near it. `Streaming::of` reads the workspace each turn:

- A client's **focus** is its `Player.ReplicationFocus` if that is set, else its character: the instance's `CFrame`, or for a model its `PrimaryPart`'s, or with none its `HumanoidRootPart`'s. The parts given with `AddReplicationFocus` and the points asked for with `RequestStreamAroundAsync` are foci too: [streaming](streaming.md#around-what) says how long.
- A chunk is **in range** when its nearest point is within `StreamingTargetRadius` (1024 studs by default) of a focus.
- The **snapshot** tells `SmoothGrid` as the chunks within `StreamingMinRadius` (64 studs by default) of the focus, or the whole grid's bytes when those are all it has. The rest of the range follows as chunks, nearest the focus first, under the per-turn cap, so the client stands on terrain from its first frame. A view with no player, as a pack's [snapshot](../packs.md), is told the whole grid.
- When a focus moves into another chunk, the chunks that came into range and that the client lacks, or holds as they were before a change, are queued; the queue is sorted nearest first again. A chunk changed on the server is queued only for the clients it is in range of.
- **Streaming out** follows `StreamOutBehavior`. Under `Opportunistic`, chunks the client holds beyond the target radius are sent as empty, farthest first, in what the turn's cap has left, and it drops their meshes and colliders. Under `LowMemory` and `Default` the client keeps them: they go only while the client says that it is [short of memory](streaming.md#each-turn), those beyond the radius it then has. A kept chunk that changes while out of range is not sent; it is sent as it is when the client comes into range of it again.
- **Cost.** The server keeps, for each chunk changed since the terrain was followed, the revision of its last change, and for each client the chunks it holds with the revision each was sent at, a queue, and its foci: about 40 bytes a chunk held. A turn costs, for each client, a look at its focus and a test of each chunk changed that turn against it; a focus moving into another chunk costs a look at each chunk place within the target radius of it, 17³ at 1024 studs, not at the terrain. For 100 clients on a terrain of 10,000 chunks at the default radii, about 230 chunks are in range of each on flat ground, so about 10 KB a client and 1 MB in all; under `LowMemory` a client that has crossed the whole terrain holds all 10,000, about 400 KB.

On a generated terrain of 32 by 32 chunks, rolling ground a chunk deep, a client that joins at its middle is sent 4,817,565 bytes with streaming off and 1,218,375 with it on: 1,058,723 for the 224 chunks within 1024 studs, at most 32 KiB of chunks a turn, and the rest for the gists of the others.

### Terrain out of range

Roblox's streaming guide says that terrain stays visible where it is not streamed in. A client is told the [gist](terrain.md#terrain-not-held) of each chunk it does not hold, under 300 bytes each, and draws it from that.

- Gists are `ToClient::Terrain` messages whose bytes start with `0xFA`; `Mirror::apply_terrain` puts them in the live grid's `Far`.
- They are sent nearest first, at most `FAR_BYTES_PER_TURN`, 4 KiB, a turn, beside the turn's chunks. **Proposed:** the number, and that a gist is of voxels 8 times as wide.
- Once a client is somewhere it is told the gists of all that is out of its range, and later that of a chunk it is about to drop. One it was told is told again when the chunk changes, wherever the client is by then. The server makes each gist once for every client. A chunk the client holds is drawn from what it holds.

## What a client fires

The signals of players are not part of the tree, so the client fires them as it applies changes, through `placewright_players::remote`:

- A `Player` arriving under `Players` fires `PlayerAdded(player)`; one about to be removed fires `PlayerRemoving(player, Enum.PlayerExitReason.Unknown)`.
- A `Player` whose `Character` changed fires `CharacterRemoving(old)` if it had one that still exists, then `CharacterAdded(new)` and `CharacterAppearanceLoaded(new)`. For a `Player` that arrived in the same list these fire after the resumption point that runs the listeners of `PlayerAdded`, so a listener that connects to `CharacterAdded` there hears of the first character, as on Roblox.
- `ToClient::LocalPlayer` sets `Players.LocalPlayer` and what `game` tells of the server.

Every other signal is the tree's own: applying a change queues `ChildAdded`, `Changed` and the rest as any change does. Once everything that arrived is applied, `Runtime::deliver()` runs one resumption point.

## What a client's word may change

A client's own changes to its copy stay on the client, as on Roblox. What it says of its own character is taken, each part checked by the `ClientView` of its connection; see [the character across the wire](characters-over-the-wire.md#the-character-across-the-wire). So is what it says of the [loose parts](characters-over-the-wire.md#loose-parts) it owns, and what its scripts say through [remotes](remotes.md). With `SoundService.RespectFilteringEnabled` off, so is that it played or stopped a `Sound`. A word about anything else is dropped. What a client said is not told back to it; any other client is told it.

## Joining a server

1. The client connects and sends `Join` with its build id, the ticket the coordinator answered its join with, the language its machine is set to, and the platform it runs on, which [how its player may pay](purchases.md#who-a-player-pays-through) goes by.
2. A build id that is not the server's closes the connection with `BUILD_MISMATCH` and the [words for the player](tickets-and-build-id.md#the-build-id). So does a first message the server cannot read, as a `Join` of an older layout, or a frame of another protocol version: a client of the same build never sends one. After a client has joined, a message that does not read is dropped, as before.
3. The server's `Door` holds its `TicketGate`. A ticket it refuses closes the connection with the refusal's code and a reason the player can read. A good one gives the seat: the user id, `Name` and `DisplayName` the coordinator signed.
4. A user is in a server once, as on Roblox, where an account that joins from a second device takes the first one's place. If the seat's user already has a connection here, such as a second window on one machine, which is the same guest, that connection is closed with `JOINED_ELSEWHERE` and its player removed. The coordinator is not told of a leave, since the user still has the seat. **Proposed.**
5. The server [adds the player](players.md#joining), which spawns its character, and [gives it](client-scripts.md#the-starter-containers) the settings of `StarterPlayer` and the starter scripts.
6. The server sends that client everything it is told, the new `Player` and character included, and then `LocalPlayer`. The clients already there hear of the new player in the same turn.
7. The client applies it, sets `Players.LocalPlayer` and [starts its scripts](client-scripts.md#starting-a-client).

The player reads its connection until `LocalPlayer` has arrived, and fails if it has not after 600 tries 5 milliseconds apart. A connection the server closes before that fails the run with `the game server refused the join:`, the reason and the code; one closed later, with `the game server closed the connection`. A close with `BUILD_MISMATCH` fails it with the reason alone, the same words the coordinator gives, and so does one with `SHUT_DOWN`, `JOINED_ELSEWHERE`, `KICKED` or `FULL`.

| Close code | Name in `placewright_replication::close` | Why |
|---|---|---|
| 0 | | A normal close |
| 1 | `JOIN_FAILED` | The ticket was good but the player could not be added |
| 2 | `TICKET_MISSING` | The join carried no ticket |
| 3 | `TICKET_MALFORMED` | The ticket cannot be read |
| 4 | `TICKET_ALTERED` | Its signature does not match: it was changed, or another key made it |
| 5 | `TICKET_EXPIRED` | Its time is up |
| 6 | `TICKET_ELSEWHERE` | It is for another game, place or server |
| 7 | `TICKET_USED` | It has already admitted a connection |
| 8 | `BUILD_MISMATCH` | The client is of another build, or its join could not be read |
| 9 | `SHUT_DOWN` | The server stopped: a `GameServer` that is dropped closes every connection with it and `the game has ended: its server shut down, or the player hosting it left`. **Proposed:** the words |
| 10 | `JOINED_ELSEWHERE` | The user joined this server again from elsewhere, which took this connection's place: `You joined this game again from another window or device, so this one was disconnected. Join again here to play from this one instead.` **Proposed:** the words |
| 11 | `KICKED` | A script [disconnected the player](remotes.md#disconnecting-a-player): the script's words, or `The game disconnected you.` **Proposed:** our words |
| 12 | `FULL` | The server has as many players as `Players.MaxPlayers`: `the server is full`. The coordinator seats no more, so only one that comes past it meets this. **Proposed:** the words |

## Leaving

When a client's connection closes, its server removes that player and, if a ticket had let it in, tells the coordinator through its `Door` that the user has left. A connection its transport reports closed because the peer stopped answering is the same. The other clients are told the `Player` and its character are gone, and fire `PlayerRemoving`; the server plays on for whoever remains. The coordinator frees the seat and, as on Roblox, has the launcher stop a server that is now empty; the launcher's next look sees the thread end and reports it.

When the window closes, the player drops the client, which closes its connection, and polls the coordinator, 5 milliseconds apart, until the coordinator has heard that the user left and the server it was alone in has stopped and been reported. Then it drops the roles. It waits for at most a minute (`LEAVE_TIME`), twice what a server has for what the game [does at its close](instance-tree.md): a game that saves may use all of that, and before it comes what a server takes to hear of the leave, which one begun for a teleport does only once its place is loaded. A server that is not done by then fails the run with `the game server had not finished 60 seconds after the player left`.

## One frame of both sides

The server's turn is on its own thread, as the [wiring](roles.md#the-players-wiring) gives it. Before each frame the host calls `Client::build_terrain(more)`, which builds the [body of the terrain](physics.md#terrain) it has been sent so far for as long as `more`, the host's budget on its own clock, says so: a large terrain takes seconds to build, so it is spread over frames, and made on other threads where the host gave `Client::set_pack` a runner. From the first call the body is the host's to build, and until it has first been built whole the client runs no steps (`Client::holds_steps`): the world stands still under the loading screen rather than a character falling through ground not yet there. That is for terrain the server sent (`Client::ground_sent`); terrain that only the game's own scripts build on the client holds nothing, since they need the steps to build it. A host that never calls it has its steps build the body, as a game server's do. The host meshes the terrain for its renderer under the same budget, with `TerrainCache::read_within`, so a frame's work spread over frames is building the body, meshing, images, and readying the picture on the device ([`Renderer::prepare`](rendering.md#the-renderers-start)); they take turns at the budget ([how](loading-screen.md#work-spread-over-frames)). The native player gives 30 ms a frame under the loading screen and 4 ms once the world is shown; the browser 30 ms and 8 ms. The world a client joins comes whole, thousands of instances, and is applied over frames, 20 ms of each (`JOINING_A_FRAME`), before any of the client's scripts run. **Proposed:** the budgets, and holding the steps. A frame of the client:

1. The client takes what arrived and applies it, with a resumption point.
2. The client runs its steps that are due, none while it holds them. [What scripts are told of each, and what once](scheduler-and-luau.md#a-frame-owed-several-steps).
3. The client [says what its character did](characters-over-the-wire.md#the-character-across-the-wire), then where the loose parts it owns are, then what its scripts fired. What they fire in the render step goes after that step.
4. The client shows whatever moved in its last step part of the way through it, by the share of a step that has passed since, which the host says with `Client::set_into_next` from its `Pace`. So everything is seen to move evenly, a step behind, whatever the display's rate. Several steps that one frame ran are gone through as one. It is one rule, whoever moved it: physics, a script, a tween, an animation or a weld (`between.rs`).
   - The tree [notes where things were](instance-tree.md#the-instance-tree) as the step moves them: every `CFrame`, of a part, an attachment or a camera, and the `Transform` of a `Bone`.
   - A part that others are joined to leads, and each of those is shown between the two places it had as seen from the part that holds it (`Physics::held`), so what is held together stays together. The anchored parts of one `Model` that turned as one are shown so too, each at its place on the first of them: a script that calls `PivotTo` in the render step takes the parts along as it finds them there.
   - What went more than 20 studs in the step was put somewhere and is shown where it is, with whatever went the same way. So is what came into `Workspace` in the step.
   - An anchored part that the server's word moves, and what is joined to it, is shown between steps as if the next step had moved it, though it is [there at once](characters-over-the-wire.md#loose-parts).
   - What else the server's word moves is not shown between steps: it has its [place for each frame](characters-over-the-wire.md#other-players-characters). What is joined to it goes there with it as the word is taken, and what is welded to a character is shown where it is held, whatever the server said of it since the step.
   - It all goes back at the start of the next frame, before anything else runs, so steps, queries in them and what the server is told have the true places, and no event fires. What the render step moved or turned meanwhile keeps that change on top of its true place, but a camera and an anchored part stay where that put them, until a step or the server's word moves them again: a script that walks an anchored creature in the render step has it exactly where it says, as on Roblox.
5. The client's [render step](input-and-camera.md#one-frame), and the picture. `Client::dying` is the flash at the death of the client's own character: from 0 to 1 over the 0.1 seconds after its `Humanoid` dies, and back to 0 over the next 0.5. The host [lays a red over the picture](rendering.md#the-scene) by it.
6. The client [plays its sounds](sound.md#the-outputs): what its runtime asked of them since the last frame goes to the host's output.

Each side counts its own steps from the real clock. What either side sends reaches the other at its next turn or frame.

## What is left for the next slices

Nothing of the game is shared: the two sides are on different threads and have no `Rc` in common. What the process shares is its wiring, the channel that carries the server's word to the coordinator, and standard output.

What is left, for the next slices of [M5](../roadmap.md#m5-all-roles-in-process-l) and after:

1. **A respawned character on its own client starts about 5 studs high** and drops, after a death by `Health`. The others see it come down.
2. **The server knows only the clips it was given.** The developer's own clips beside a place and from `--animation` are given to the client alone, so the server plays the bundled clip under the same id, or an empty track.
3. **`Humanoid:MoveTo` and `Sit` do nothing,** on either side; see the [gaps](known-gaps.md).
4. **A reference to an instance that left and came back** points, on the client, at the copy that was removed until the property is set again. Only a reference told as none is told again by itself.
5. **Only movement is a datagram.** Changes are all reliable, and so is the server's word of the loose parts another side owns.
6. **Nothing times out at the door.** A seat the coordinator gave for a ticket that is never used stays taken, and a connection that never sends `Join` stays open.
7. **A gap in the stream is crossed at once.** When no datagram arrives for longer than the delay and the extrapolation together, another player's character holds still and then catches up in a step or two: about a stud, with three in ten lost.
8. **The server does not cull.** Every client is sent every other character, however far.
