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
| Instances | Partial | The tree, properties, `Instance.new`, `Destroy`, the find and list methods, `Changed` and the tree's signals, services. `Clone`, `ClearAllChildren`, looking up the tree, attributes and their signals. No tags or pivots | [instance-tree](../design/instance-tree.md) |
| Luau scripts | Partial | `Script`, `LocalScript` and `ModuleScript` run on the right side, with `require`, the sandbox and the script timeout. A script is never stopped, and one added or enabled later does not start. No parallel Luau | [scheduler-and-luau](../design/scheduler-and-luau.md), [client-scripts](../design/client-scripts.md) |
| Task scheduler | Built | `task`, `wait`, deferred and immediate signals, and `RunService`'s step and render signals in Roblox's order; `IsServer`, `IsClient`, `IsStudio` and `IsRunning` | [scheduler-and-luau](../design/scheduler-and-luau.md) |
| Data types | Partial | `Vector3`, `Vector2`, `CFrame`, `Color3`, `UDim`, `UDim2`, `Enum`, `Region3`, `NumberSequence`, `ColorSequence`, `NumberRange`, `Rect`, `Font`, `TweenInfo` and `BrickColor`. Part of `CFrame`'s methods and of `Color3`'s are missing. No `Random`, `DateTime` or `PhysicalProperties` | [values-and-class-data](../design/values-and-class-data.md), [input-and-camera](../design/input-and-camera.md#value-arithmetic) |
| Parts | Partial | Blocks, balls, cylinders, wedges and corner wedges with colour, transparency, materials of our own and surfaces. A union and a truss are drawn as their boxes; a union and a truss collide as them, and a mesh by its `CollisionFidelity` once a host [hands it over](../design/physics.md#meshes) | [rendering](../design/rendering.md) |
| Physics | Partial | Loose parts fall, slide, roll and bounce close to Studio, and move as welds, constraints and the older movers join and drive them. Collision groups, conveyors, pushes, and every member of a part's mass, assembly and velocity. A mesh collides as its box in play until each host hands its physics the pack's meshes; network ownership of loose parts is not built | [physics](physics.md) |
| Characters | Built | A `Humanoid` with every state: it walks, jumps, swims, climbs, sits, falls over and gets up, goes where `MoveTo` sends it, heals, dies, shows its name and health, and holds tools. It runs our default rig, or a `StarterCharacter` of R15 or R6. It wears accessories, classic clothes, body colours and sizes, by themselves or from a `HumanoidDescription`. | [characters](characters.md) |
| Animation | Built | `Animator`, tracks with weight, speed, priority, fades, markers and keyframe signals; keyframe and curve animations, built by scripts or by asset id from the game's pack; bones of skinned meshes; seen on every client whichever side plays them. No animation graphs or `ValueCurve`, and no face that moves is drawn | [animation](animation.md) |
| Players | Built | Joining, spawn locations, `CharacterAdded` and its kin, death and respawning, the `StarterPlayer` settings, the starter scripts, `StarterGui`, `StarterPack` and `Backpack`, teams and `leaderstats`. Questions for the platform, such as friends and groups, get the answer of a game that has none. `Kick` is with replication, and `GetMouse` with input | [players](players.md) |
| Input | Partial | Keyboard, mouse and typed text through `UserInputService`, with what the interface takes marked, and the default keyboard controls. No touch, gamepad, `ContextActionService`, input actions or `Mouse` object | [input-and-camera](../design/input-and-camera.md) |
| Camera | Partial | The camera's properties and the default follow camera. No screen and world point methods, and only the `Custom` camera type | [input-and-camera](../design/input-and-camera.md) |
| Replication | Partial | The server's tree reaches every client; a client owns its character; other characters are smoothed. No ownership of loose parts, and nothing a client makes reaches the server | [client-and-server](../design/client-and-server.md), [characters-over-the-wire](../design/characters-over-the-wire.md) |
| Remote events and functions | Not built | `RemoteEvent`, `UnreliableRemoteEvent`, `RemoteFunction`, `BindableEvent` and `BindableFunction` | |
| Lighting and sky | Partial | One sun with shadows, ambient light, the sky and its images, `PointLight`, `SpotLight` and `SurfaceLight`, every post effect, clouds, and an atmosphere's density and colour. No older fog, and none of an atmosphere's haze, glare, decay or offset | [rendering](../design/rendering.md), [effects](effects.md) |

## Common

Most games use several of these.

| Feature | Status | What works, and what is missing | Detail |
|---|---|---|---|
| GUI | Partial | `ScreenGui`, `SurfaceGui` and `BillboardGui`; frames, text, images, buttons, text boxes, scrolling, every layout, constraint and component, with mouse and keyboard. No touch or gamepad, `ViewportFrame`, or core interface such as the player list and chat | [gui](gui.md) |
| Touch events and spatial queries | Built | `Touched`, `TouchEnded` and `Humanoid.Touched`, `CanTouch` and `CanQuery`, and every query of `Workspace` and a `WorldModel`: rays, sent shapes, overlaps, their params, and the older calls | [physics](physics.md#queries) |
| Welds and constraints | Built | Welds of every kind, attachments, and every constraint: joints with their motors, servos and limits, springs, ropes with winches, rods, and the mover constraints, read and set from scripts, and drawn when `Visible`. The older body movers and motors too | [physics](physics.md#joints-and-constraints), [constraints](../design/constraints.md) |
| Tweens | Built | `TweenService`, `TweenInfo`, `Tween`, every easing style and type but `Vector2int16`, and `GuiObject:TweenPosition` and its like. No `SmoothDamp` | [tweens](../design/tweens.md) |
| Sound | Partial | A `Sound` plays, loops and stops at its volume, from a WAV file. Not positioned; no `SoundGroup`, effects, MP3 or Ogg, and none of the newer audio API | [sound](../design/sound.md) |
| Data stores | Partial | `DataStoreService` with `GetAsync`, `SetAsync`, `UpdateAsync`, `IncrementAsync` and `RemoveAsync`. No ordered data stores, key listing, versions, metadata or budgets | [store-services](../design/store-services.md) |
| Images and textures | Partial | `Decal`, `Texture` and `Sky` draw the project's own PNG and JPEG images and our placeholders for the defaults. No other type | [rendering](../design/rendering.md#placeholder-images) |
| Meshes and unions | Partial | `MeshPart` and `SpecialMesh` draw mesh files of versions 1 to 7, with their image or a whole `SurfaceAppearance`, and bent to where their `Bone`s stand, which animations move. Meshes collide as boxes and show no decals; no unions | [meshes](../design/meshes.md) |
| Asset download | Partial | Places and scripts are searched for asset ids, those joined to a prefix from a variable, table or module among them; ids can be added by hand; the wizard downloads them with the developer's key or takes files by hand. PNG, JPEG, WAV and mesh files and animations reach the game; other images and sounds and models are kept and not used. Not yet run against the real service | [packager](../packager.md#the-games-own-assets) |
| Utility services | Partial | `Debris:AddItem`. No `HttpService` (JSON, GUIDs, requests), `CollectionService` or `ContentProvider` | [scheduler-and-luau](../design/scheduler-and-luau.md#the-luau-binding) |
| Tools | Partial | `Tool`, `Backpack`, `StarterPack`, equipping, `Activated`, grips, dropping and picking up, on both sides, and our own tool bar. `Equipped` gives no `Mouse`, a server `Script` in a tool does not start when the tool arrives, and there is no tool tip | [players](players.md#tools) |
| Teams and leaderboards | Partial | `Teams`, `Team`, `Player.Team`, team spawns, and `leaderstats` kept and told to every client. The list of players on the screen is not built | [players](players.md#teams) |
| Click and prompt objects | Not built | `ClickDetector`, `ProximityPrompt`, `DragDetector` | |
| Highlights | Built | `Highlight` on a part, a mesh or a whole model, by parent or `Adornee`, with every property, changed as the game runs, up to the limit of 255. How overlapping and nested ones look is not yet compared with Studio | [highlight](../design/highlight.md) |
| Particles and trails | Partial | `ParticleEmitter`, `Beam`, `Trail`, `Fire`, `Smoke`, `Sparkles` and `Explosion`. `Emit` and `Clear` work on the client alone, an explosion leaves terrain as it is | [effects](effects.md) |
| Chat | Not built | `TextChatService`, the chat window, bubble chat | |
| Teleports | Not built | `TeleportService` between places, reserved servers, teleport data. The coordinator's join that it stands on is built | [roles](../design/roles.md) |

## Less common

Some games need one or two of these.

| Feature | Status | What works, and what is missing | Detail |
|---|---|---|---|
| Terrain | Partial | A place's terrain is read, shaped as Studio shapes it, collided with and drawn with an image for each material and water that shows its depth and mirrors the sky. Scripts read and write its voxels, and a change collides and crosses to clients chunk by chunk. Parts float and characters swim. Custom materials draw with their colour image. Far terrain is drawn with less detail, and grass grows blades that sway in the wind | [terrain](terrain.md) |
| Memory stores and messaging | Partial | `MemoryStoreService` hash maps and `MessagingService` topics. No sorted maps, queues or limits | [store-services](../design/store-services.md) |
| Seats and vehicles | Partial | `Seat` and `VehicleSeat`: sitting by touch or script, jumping out, `Occupant`, and the pedals. A `VehicleSeat` turns no motors by itself, and a rider weighs nothing | [characters](characters.md#seats) |
| Avatars | Partial | A character is dressed from a `HumanoidDescription`, a `StarterHumanoidDescription`, accessories, clothing and body colours of the game's own. Models named by asset id do not reach the game yet, and layered clothing is not fitted. Our own choice of look when a player first plays, which the developer can turn off or customise when packaging, is not built; a chosen look can already be given to the server, which wears it at every spawn. A player's Roblox avatar is never fetched | [characters](characters.md), [appearance](../design/appearance.md#a-players-own-look) |
| Instance streaming | Not built | The setting is read; the whole place goes to every client | |
| Pathfinding | Not built | `PathfindingService`. `Humanoid:MoveTo`, which follows a path, is built | |
| Purchases | Not built | `MarketplaceService`: game passes, developer products, `ProcessReceipt`, through a payment provider | |
| Text filtering and localisation | Not built | `TextService` filtering through a moderation hook, `LocalizationService` and its tables | |
| Material variants | Not built | `MaterialService`, `MaterialVariant`, custom terrain materials | |
| Graphics quality | Partial | Levels 1 to 10 and automatic, as `--quality` sets. No settings menu, and scripts cannot read `UserGameSettings.SavedQualityLevel` or `settings().Rendering.QualityLevel` | [rendering](../design/rendering.md#quality-levels) |
| Touch and gamepad controls | Not built | The default touch and gamepad controls and their GUI | |

## Niche

Few games need these, and some stand on Roblox's own platform.

| Feature | Status | What works, and what is missing | Detail |
|---|---|---|---|
| Platform services | Not built | Badges, groups, friends, `SocialService`, `PolicyService`, `AnalyticsService`, `InsertService`, `AssetService` | |
| Parallel Luau | Not built | `Actor`, `task.desynchronize`, `SharedTable` | |
| Viewports and video | Not built | `ViewportFrame`, `VideoFrame`, `EditableImage`, `EditableMesh` | |
| Faces and inverse kinematics | Not built | Face animation, `IKControl` | |
| Voice, VR and haptics | Not built | Voice chat, `VRService`, `HapticService` | |
