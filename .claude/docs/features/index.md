# Feature list

What a Roblox game can use, and how much of it PlaceWright runs. The most important features are first: a game cannot run without the top of the list, and few games need the bottom.

This is the summary. A feature's detail file lists its properties, methods and events one by one; a feature without one yet links to the design file that describes what is built. [Known gaps](../design/known-gaps.md) lists what is missing across all of them.

| Status | Meaning |
|---|---|
| Built | What games use of it works. Small gaps are in the detail |
| Partial | Some of it works; a game that leans on it will meet gaps |
| Not built | Nothing of it works. Its instances load and replicate as data and do nothing |

When a feature is built or widened, change its row and its detail file in the same change. Add a detail file, named for the feature, when a row's detail outgrows its line.

## Core

Every game needs these.

| Feature | Status | What works, and what is missing | Detail |
|---|---|---|---|
| Place loading | Built | Binary and XML place files load into the tree with every property the class data knows | [place-loading](../design/place-loading.md) |
| Instances | Built | The tree and its signals, creating, copying and finding, attributes, tags and `CollectionService`, pivots, moving and scaling models, services, `BindToClose` and the value objects | [instances](instances.md), [instance-tree](../design/instance-tree.md) |
| Luau scripts | Built | `Script`, `LocalScript` and `ModuleScript` run on the right side, and start and stop as they are added, enabled, disabled and destroyed; `require`, `loadstring`, every library and global, `LogService`, the sandbox and the script timeout. `require` by asset id asks for the module to be in the place | [scripts](scripts.md), [scheduler-and-luau](../design/scheduler-and-luau.md), [client-scripts](../design/client-scripts.md) |
| Task scheduler | Built | `task`, `wait`, deferred and immediate signals, and `RunService`'s step and render signals in Roblox's order; `IsServer`, `IsClient`, `IsStudio` and `IsRunning` | [scheduler-and-luau](../design/scheduler-and-luau.md) |
| Data types | Built | Every documented type a running game meets, with its constructors, methods, operators and text. `Random` is a generator of our own, so a seed's numbers are not Roblox's | [data-types](data-types.md), [values-and-class-data](../design/values-and-class-data.md) |
| Parts | Built | Every kind and shape of part, trusses among them, with every material, `MaterialVariant`, reflectance, surface type, decal and texture, the older meshes, and selection boxes, handles and the other adornments. The materials are our own patterns, not Studio's images. Handles tell of the pointer | [parts](parts.md), [rendering](../design/rendering.md) |
| Physics | Built | Loose parts fall, slide, roll, tumble and bounce close to Studio, and move as welds, constraints and the older movers join and drive them. Characters weigh on what they stand on and push what they meet. Collision groups, conveyors, pushes, air, and every member of a part's mass, assembly and velocity. A mesh collides as its `CollisionFidelity` says, and so does a union | [physics](physics.md) |
| Characters | Built | A `Humanoid` with every state: it walks, jumps, swims, climbs, sits, falls over and gets up, goes where `MoveTo` sends it, heals, dies, shows its name and health, and holds tools. It runs our default rig, or a `StarterCharacter` of R15 or R6. A `ControllerManager` with its controllers and sensors can move it, or any other assembly, instead. It wears accessories, classic clothes, body colours and sizes, by themselves or from a `HumanoidDescription`, and layered clothing is fitted to a body that has its cages | [characters](characters.md) |
| Animation | Built | `Animator`, tracks with weight, speed, priority, fades, markers and keyframe signals; keyframe and curve animations and animation graphs, built by scripts or by asset id from the game's pack; R15 and R6 characters and bones of skinned meshes; seen on every client whichever side plays them. An R15 animation plays on a rig a `HumanoidRigDescription` describes. A face moves where a script gave its poses, not from a mesh file; no root motion, and no parallel callback | [animation](animation.md) |
| Players | Built | Joining, spawn locations, `CharacterAdded` and its kin, death and respawning, the `StarterPlayer` settings, the starter scripts, `StarterGui`, `StarterPack` and `Backpack`, teams, `leaderstats`, `Kick` and `MaxPlayers`. Questions for the platform, such as friends and groups, get the answer of a game that has none. `GetMouse` is with input | [players](players.md) |
| Input | Built | `UserInputService`, `ContextActionService`, the Input Action System, `Mouse` and `HapticService`, for keyboard, mouse, touch and gamepads, with gestures and sensors. No headset | [input](input.md) |
| Camera | Built | Every method and camera type, and the default camera with every mode, first person, shift lock and both ways of dealing with what is in the way. Orthographic cameras and `ViewStretch` are drawn as they are | [camera](camera.md) |
| Replication | Built | What the server makes, changes, moves and destroys reaches every client it should. A client owns its character and the loose parts near it, and what else it changes stays its own, as Roblox designs it | [replication](replication.md) |
| Remote events and functions | Built | `RemoteEvent`, `UnreliableRemoteEvent`, `RemoteFunction`, `BindableEvent` and `BindableFunction` | [remotes](remotes.md) |
| Lighting and sky | Built | Every documented member of `Lighting`, `Atmosphere`, `Sky` and `Clouds`, the three local lights and every post effect, changed as the game runs. How far haze, glare and indoor light go is a guess until compared with Studio | [lighting](lighting.md), [effects](effects.md), [rendering](../design/rendering.md#light-shadow-and-sky) |

## Common

Most games use several of these.

| Feature | Status | What works, and what is missing | Detail |
|---|---|---|---|
| GUI | Built | `ScreenGui`, `SurfaceGui` and `BillboardGui`; frames, text, images, buttons, text boxes, scrolling, every layout, constraint and component, with mouse, keyboard, touch and the selection of a gamepad; `ViewportFrame`, drag detectors, paths, shadows and style sheets with their transitions. A `VideoFrame` and a `VideoPlayer` play | [gui](gui.md) |
| Touch events and spatial queries | Built | `Touched`, `TouchEnded` and `Humanoid.Touched`, `CanTouch` and `CanQuery`, and every query of `Workspace` and a `WorldModel`: rays, sent shapes, overlaps, their params, and the older calls | [physics](physics.md#queries) |
| Welds and constraints | Built | Welds of every kind, attachments, and every constraint: joints with their motors, servos and limits, springs, ropes with winches, rods, and the mover constraints, read and set from scripts, and drawn when `Visible`. The older body movers and motors too | [physics](physics.md#joints-and-constraints), [constraints](../design/constraints.md) |
| Tweens | Built | `TweenService`, `TweenInfo`, `Tween`, every easing style and type but `Vector2int16`, and `GuiObject:TweenPosition` and its like, and `SmoothDamp` | [tweens](tweens.md), [design](../design/tweens.md) |
| Sound | Built | `Sound`, `SoundGroup`, every `SoundEffect` and `SoundService`: heard from where they are by every roll-off mode, with Doppler, reverbs, regions and seeking; the newer audio instances with their wires, effects, curves and analyzers; and the characters' own sounds. The microphone, voice chat and speech are the platform's, and there are none | [sound](sound.md), [design](../design/sound.md) |
| Data stores | Built | `DataStoreService` in full: standard, ordered and global data stores, scopes, versions, metadata and user ids, listing, the cache, request budgets and queues, and the documented errors, in a file or in Postgres | [stores](stores.md), [store-services](../design/store-services.md) |
| Images and textures | Built | Every type Roblox takes, PNG, JPEG, BMP and TGA, and GIF and WebP, wherever an image is shown, by id, by a decal's id, by name or as a thumbnail; our own for the defaults | [assets](assets.md) |
| Meshes and unions | Built | `MeshPart` and `SpecialMesh` draw mesh files of versions 1 to 7, with their image or a whole `SurfaceAppearance`, decals, and bent to where their `Bone`s stand, which animations move. A union is made again from the parts it was made of, drawn and collided with; no real one has been tried yet. Scripts join, cut, sweep and break parts, and make and change meshes with `EditableMesh` and images with [`EditableImage`](parts.md#editableimage). Lesser levels of detail are drawn far away, where the mesh file holds them | [parts](parts.md#meshpart), [meshes](../design/meshes.md), [solid modelling](../design/solid-modelling.md) |
| Asset download | Built | Places, scripts and models are searched for every form of reference; the wizard downloads them with the developer's key, and what they name in turn, or takes files by hand. Images, audio, meshes, animations, fonts, models and videos all go into the packs, a video converted by the developer's own `ffmpeg` where it has to be. In a running game scripts and descriptions take models by asset id: `LoadAsset`, `require` and the rest; what is known of an asset, a bundle or a place is answered from the pack. The download is tested against a stand-in for the real service | [assets](assets.md#types-of-asset), [by id in a game](assets.md#by-id-in-a-running-game) |
| Utility services | Built | `HttpService` with its requests, JSON and secrets, `ReflectionService`, `EncodingService`, `SerializationService`'s values, `ContentProvider`, `Debris`, `RunService`'s bound functions, and `SetCore` with its notifications and the menu's Reset | [services](services.md), [design](../design/web-services.md) |
| Tools | Built | `Tool`, `Backpack`, `StarterPack`, equipping, `Activated`, grips, dropping and picking up, on both sides, and the tool bar with its panel | [players](players.md#tools) |
| Teams and leaderboards | Built | `Teams`, `Team`, `Player.Team`, team spawns, `leaderstats`, and the list of players on the screen | [players](players.md#teams) |
| Click and prompt objects | Built | `ClickDetector`, `ProximityPrompt` with its default card, and `DragDetector` with every style and response, by mouse, touch and gamepad, on the client and the server | [interaction](interaction.md) |
| Highlights | Built | `Highlight` on a part, a mesh or a whole model, by parent or `Adornee`, with every property, changed as the game runs, up to the limit of 255. How overlapping and nested ones look is not yet compared with Studio | [properties](parts.md#highlight), [design](../design/highlight.md) |
| Particles and trails | Built | `ParticleEmitter`, `Beam`, `Trail`, `Fire`, `Smoke`, `Sparkles` and `Explosion`. `Emit` and `Clear` called on a server reach its clients | [effects](effects.md) |
| Chat | Built | `TextChatService`: channels, commands, whispers and teams, the window with its tabs, bar and suggestions, bubbles, and every property of the configurations. Scripts send, hear, change and withhold messages, and the game's text filter reads them | [chat](chat.md) |
| Teleports | Built | `TeleportService` between the places of a game: alone and in groups, to a chosen or a reserved server, with data, an interface on the way and a spawn; `GetJoinData`, `OnTeleport`. Players' own private servers, parties and other experiences are the platform's, and there are none | [members](players.md#teleports), [design](../design/teleports.md) |

## Less common

Some games need one or two of these.

| Feature | Status | What works, and what is missing | Detail |
|---|---|---|---|
| Terrain | Built | A place's terrain is read, shaped as Studio shapes it, collided with and drawn with an image for each material and water that shows its depth and mirrors the sky. Scripts read and write its voxels, and a change collides and crosses to clients chunk by chunk. Parts float and characters swim. Far terrain is drawn with less detail, streamed in or not, and grass grows blades that sway in the wind. Regions are copied and pasted, and the methods from before voxels work in cells | [terrain](terrain.md) |
| Memory stores and messaging | Built | `MemoryStoreService` hash maps, sorted maps and queues, and `MessagingService` topics, with their limits, in one process or through Redis | [stores](stores.md), [store-services](../design/store-services.md) |
| Seats and vehicles | Built | `Seat` and `VehicleSeat`: sitting by touch or script, jumping out, `Occupant`, and the pedals. A `VehicleSeat` turns the hinges it finds and shows its speed. A rider weighs on what it sits in and is solid with it | [characters](characters.md#seats) |
| Avatars | Built | A character is dressed from a `HumanoidDescription`, an outfit, a `StarterHumanoidDescription`, accessories, clothing, body parts, make-up and body colours of the game's own, by asset id too. Layered clothing is [fitted](characters.md#layered-clothing), on the default character as well. When a player first plays, a panel asks how it wants to look, from our own hair, faces and clothes and what the game adds, unless the developer turned that off. A player's Roblox avatar is never fetched | [characters](characters.md#humanoiddescription), [appearance](../design/appearance.md#a-players-own-look) |
| Instance streaming | Built | Each client has what is near it: parts and models come and go with every `ModelStreamingMode`, and scripts hear of it. `ReplicationFocus` and further foci, `RequestStreamAroundAsync`, `PersistentLoaded`, pausing as `StreamingIntegrityMode` says, streaming out by distance or for want of memory, and bare shapes in place of models that show from afar | [streaming](../design/streaming.md) |
| Pathfinding | Built | `PathfindingService` over parts, slopes, steps, trusses and terrain, with jumps, costs, modifiers, links and `Blocked`. Collision groups do not count | [pathfinding](pathfinding.md) |
| Purchases | Built | `MarketplaceService` sells developer products and game passes for real money through a payment provider, PayPal or Google Play: prompts, `ProcessReceipt`, `UserOwnsGamePassAsync` and `GetProductInfo`; and monthly [subscriptions](../design/subscriptions.md), one of which may count as Roblox Premium, through PayPal and, in a hosted game on Android, Google Play. Subscriptions have been tried with neither yet, and PayPal not at all. The single-player game sells through a [relay](../design/purchase-relay.md) the wizard deploys, and keeps what was bought in its save alone. No subscriptions in the single-player game on Android | [platform](platform.md#buying), [purchases](../design/purchases.md) |
| Text filtering and localisation | Built | `TextService` filtering by a built-in word list, with the developer's own words, or through a service of theirs, and its measuring; `LocalizationService`, its tables and translators, the interface in the player's language, and the game's translations from a CSV file. Translating by machine is the platform's | [services](services.md#localisation), [design](../design/localization.md) |
| Material variants | Built | `MaterialVariant` with every map, pattern, glow and its physical properties, on parts and on terrain; `TerrainDetail` by face; `MaterialService`'s overrides; a terrain's own material slots | [parts](parts.md#materialvariant-and-materialservice), [terrain](terrain.md#materials), [the materials place](../materials-place.md) |
| Graphics quality | Built | Levels 1 to 10 and automatic, set in the core menu or with `--quality`, and read by scripts as `UserGameSettings.SavedQualityLevel`. `settings()` is refused to a game's scripts, as Roblox does | [rendering](../design/rendering.md#quality-levels) |
| Touch and gamepad controls | Built | The default controls for touch and for gamepads, on a desktop and in a browser | [input](input.md#the-default-controls) |

## Niche

Few games need these, and some stand on Roblox's own platform.

| Feature | Status | What works, and what is missing | Detail |
|---|---|---|---|
| Platform services | Partial | Badges, groups, friends, `UserService`, `PolicyService` and `AnalyticsService` answer as for a player who has nothing there. Most of `SocialService` and the rest are not built | [platform](platform.md) |
| Parallel Luau | Built | Each `Actor` has its own globals and modules; `task.desynchronize` and `synchronize`, `ConnectParallel`, `RunService`'s parallel bindings, messages between actors, `SharedTable` and its registry, and the thread safety of every member. The parallel phase runs its actors one after another, so it brings no speed. **Proposed:** real threads, as a later step | [scripts](scripts.md#parallel-luau), [design](../design/parallel-luau.md) |
| Viewports and video | Built | `ViewportFrame` is built. `VideoFrame` and `VideoPlayer` play WebM files, the second by wires to displays and to the audio instances; its `VideoSampler` is not built. `EditableMesh` and `EditableImage` are with [parts](parts.md#editablemesh) | [gui](gui.md#viewportframe), [video](gui.md#videoframe), [by wires](gui.md#videoplayer-and-videodisplay) |
| Faces and inverse kinematics | Partial | `IKControl` is built, with joint limits. A face moves where a script gave its poses, not from a mesh file | [animation](animation.md#ikcontrol), [design](../design/rig-and-animation.md#inverse-kinematics) |
| Voice and VR | Not built | Voice chat, `VRService` | [platform](platform.md#virtual-reality-and-voice) |
