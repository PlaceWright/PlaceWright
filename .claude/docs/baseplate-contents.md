# The Baseplate: contents and version 1 requirements

This is the version 1 scope: anything not listed here waits for the place ladder. It is the output of [M1](roadmap.md#m1-inspect-the-baseplate-s). It lists what the saved Baseplate contains, what it points at, what it leaves out, and what the runtime must therefore support.

## Section map

1. [Source](#source)
2. [Instances that matter](#instances-that-matter)
3. [Services saved with settings only](#services-saved-with-settings-only)
4. [Instances to ignore](#instances-to-ignore)
5. [Asset references](#asset-references)
6. [What the file does not contain](#what-the-file-does-not-contain)
7. [Version 1 requirements](#version-1-requirements)
8. [Settled points](#settled-points)

## Source

| | |
|---|---|
| Files | `Baseplate.rbxl` and `Baseplate.rbxlx` as Studio saved them. The XML file is in the repo as the fixture `fixtures/places/01-baseplate/Baseplate.rbxlx`, with the baseplate made 100 studs wide so that its edge is a short walk; the binary file is a working copy in `places/01-baseplate/`, which git ignores |
| Saved from | Studio 0.751.0.7511587, the "Baseplate" template, nothing added |
| Read with | The XML file directly, checked against the open place in Studio and against both files loaded with `rbx-dom` |

The XML file holds 85 instances: 56 at the top level and 29 below them. The binary file holds the same 85 plus five empty top-level instances named `FilteredSelection`, which Studio wrote only to that format. Neither has scripts.

Properties are named here as scripts see them. The files store some under other names, which the loader maps: `size` for `Size`, `Color3uint8` for `Color`, `MaxPlayersInternal` for `MaxPlayers`, and `TextureContent`, `SkyboxBackContent`, `SunTextureContent` and the like for the texture properties. The files hold `TimeOfDay`, not `ClockTime`, and enums as bare numbers.

## Instances that matter

These are the instances the runtime must load and act on. Only properties that differ from the class default are listed, plus defaults the runtime depends on (marked *default*).

### Workspace

| Property | Value |
|---|---|
| Gravity | 196.2 (*default*) |
| FallenPartsDestroyHeight | -500 (*default*) |
| CurrentCamera | The Camera below |
| StreamingEnabled | true, with StreamingMinRadius 64, StreamingTargetRadius 1024, StreamOutBehavior Opportunistic, StreamingIntegrityMode PauseOutsideLoadedArea |
| AuthorityMode | Automatic |
| SignalBehavior | Token 2, which the public enum lists as Deferred |
| PlayerCharacterDestroyBehavior, PlayerScriptsUseInputActionSystem | Token 2, which the public enum lists as Enabled |
| CollisionGroupData | One group, `Default` |

### Workspace.Camera (Camera)

The editor's last view, not a gameplay camera. CameraType is Fixed, CameraSubject is empty, FieldOfView is 70 (*default*). The position is wherever the editor camera was at save time.

### Workspace.Baseplate (Part)

| Property | Value |
|---|---|
| Size | 2048, 16, 2048 in the template; 100, 16, 100 in the fixture |
| CFrame | Position 0, -8, 0, no rotation. The top face is at Y = 0 |
| Color | 91, 91, 91 |
| Material | Plastic (*default*) |
| Shape | Block (*default*) |
| Anchored | true |
| Locked | true |
| TopSurface, BottomSurface | Smooth |
| CanCollide, CanTouch, CanQuery, CastShadow | true (*default*) |

### Workspace.Baseplate.Texture (Texture)

| Property | Value |
|---|---|
| Texture | `rbxassetid://6372755229` |
| Face | Top |
| StudsPerTileU, StudsPerTileV | 8 |
| Color3 | 0, 0, 0 |
| Transparency | 0.8 |

The grid is therefore a black tint at 20% strength over the grey part, repeating every 8 studs.

### Workspace.SpawnLocation (SpawnLocation)

| Property | Value |
|---|---|
| Size | 12, 1, 12 |
| CFrame | Position 0, 0.5, 0, no rotation. It sits on the baseplate |
| Color | 163, 162, 165 (*default*) |
| Material | Plastic (*default*) |
| Anchored | true |
| TopSurface, BottomSurface | Smooth |
| Duration | 0 (no forcefield on spawn) |
| Neutral | true (*default*) |
| Enabled | true (*default*) |
| TeamColor | Medium stone grey (*default*) |

### Workspace.SpawnLocation.Decal (Decal)

Texture `rbxasset://textures/SpawnLocation.png`, Face Top. Everything else is default.

### Workspace.Terrain (Terrain)

Present, as it is in every place, and empty: no voxels. It carries the default material colours and water settings, which nothing draws.

### Lighting

| Property | Value |
|---|---|
| Technology | Saved as token 3; the file's attributes mark it as migrated to unified lighting |
| LightingStyle | Soft |
| PrioritizeLightingQuality | true |
| Brightness | 3 |
| Ambient, OutdoorAmbient | 70, 70, 70 |
| ClockTime | 14.5 (TimeOfDay 14:30:00) |
| GeographicLatitude | 0 |
| GlobalShadows | true |
| ShadowSoftness | 0.2 |
| EnvironmentDiffuseScale, EnvironmentSpecularScale | 1 |
| ExposureCompensation | 0 |
| ColorShift_Top, ColorShift_Bottom | 0, 0, 0 |
| FogColor, FogStart, FogEnd | 192, 192, 192; 0; 100000 (no visible fog) |

At this time and latitude Studio reports the sun direction as (-0.558, 0.728, -0.399): the sun is about 47 degrees above the horizon.

### Lighting.Sky (Sky)

| Property | Value |
|---|---|
| SkyboxBk, SkyboxFt, SkyboxLf, SkyboxRt | `rbxassetid://6444884337` (one image for all four sides) |
| SkyboxDn | `rbxassetid://6444884785` |
| SkyboxUp | `rbxassetid://6412503613` |
| SunTextureId | `rbxassetid://6196665106` |
| MoonTextureId | `rbxassetid://6444320592` |
| SunAngularSize | 11 |
| MoonAngularSize | 11 (*default*) |
| StarCount | 3000 (*default*) |
| CelestialBodiesShown | true (*default*) |
| SourceAssetId | 332039975 |

### Lighting effects

| Instance | Class | Non-default properties |
|---|---|---|
| Atmosphere | Atmosphere | Color 199, 199, 199; Decay 106, 112, 125; Density 0.3; Offset 0.25. Glare 0 and Haze 0 are defaults |
| Bloom | BloomEffect | Intensity 1; Threshold 2. Size 24 is default. Enabled |
| SunRays | SunRaysEffect | Intensity 0.01; Spread 0.1. Enabled |
| DepthOfField | DepthOfFieldEffect | FarIntensity 0.1; InFocusRadius 30; **Enabled false** |

### Players

RespawnTime 3, MaxPlayers 30, CharacterAutoLoads true. The first two are the template's values, not the class defaults (5 and 12), so they must be read from the file.

### StarterPlayer

These are the values the character and camera must honour. Several are the template's values and differ from the class defaults (for example CameraMaxZoomDistance, 400 by default, and CharacterUseJumpPower, true by default), so all of them must be read from the file:

| Property | Value |
|---|---|
| CharacterWalkSpeed | 16 |
| CharacterJumpHeight | 7.2, with CharacterUseJumpPower false |
| CharacterMaxSlopeAngle | 89 |
| CameraMinZoomDistance, CameraMaxZoomDistance | 0.5, 128 |
| CameraMode | Classic |
| DevComputerMovementMode, DevComputerCameraMovementMode | UserChoice |
| DevCameraOcclusionMode | Zoom |
| EnableMouseLockOption | true |
| CreateDefaultPlayerModule | true |
| AutoJumpEnabled | true (touch only) |
| LoadCharacterAppearance | true |
| GameSettingsAvatar | Token 1, which the public enum lists as R15 |

It has two empty children: StarterPlayerScripts and StarterCharacterScripts.

### Empty containers

ReplicatedFirst, ReplicatedStorage, ServerScriptService, ServerStorage, StarterGui, StarterPack and Teams are saved with nothing in them and default settings.

## Services saved with settings only

Saved with default settings and no effect on the Baseplate as played. The loader must accept them; nothing has to act on them in version 1.

| Group | Services |
|---|---|
| Chat | TextChatService (ChatVersion TextChatService) with ChatWindowConfiguration, ChatInputBarConfiguration, BubbleChatConfiguration (holding a UIGradient, an ImageLabel, a UICorner and a UIPadding) and ChannelTabsConfiguration; the legacy Chat service |
| Avatar | AvatarSettings with DefaultAvatarRules (AvatarType token 1) and its six rule objects: ability, accessory, animation, body, clothing, collision. All unset |
| Sound and voice | SoundService, VoiceChatService |
| Materials | MaterialService (each material mapped to its own name) |
| Other gameplay services | CollectionService, TweenService, Debris, PhysicsService, ContextActionService, ProximityPromptService, DataStoreService, HttpService (disabled), TeleportService, LocalizationService, InsertService, AssetService, GamePassService, VRService, TouchInputService, TestService |

## Instances to ignore

Studio and engine bookkeeping. The loader skips them.

TimerService, VideoCaptureService, NonReplicatedCSGDictionaryService, CSGDictionaryService, PermissionsService, PlayerEmulatorService, StudioData, CookiesService, Selection, ScriptService, Packages, GuidRegistryService, LuaWebService, ProcessInstancePhysicsService, ServiceVisibilityService, VideoService, LodDataService, UGCAvatarService, VirtualInputManager, VideoScreenCaptureService, SerializationService, AnimationFromVideoCreatorService, `InsertService.InsertionHash`, and the five `FilteredSelection` instances in the binary file.

Four of these services are saved under the name `Instance`, and TeleportService as `Teleport Service`, so the loader finds services by class, never by name.

**One instance is not part of the template:** a `PluginToolbar` named "Fireblade's Plugins" at the top level. An installed Studio plugin put it there and Studio saved it. It carries no data.

On every instance, also ignore `UniqueId`, `HistoryId`, `SourceAssetId`, `Capabilities`, `DefinesCapabilities`, `SerializedOverrides` and empty `Tags` and `AttributesSerialize`.

## Asset references

Every asset id and content path in the file.

| Reference | Used by | What it is | Owner | Replacement |
|---|---|---|---|---|
| `rbxassetid://6372755229` | Baseplate.Texture | The grid texture | Roblox | Original grid texture |
| `rbxasset://textures/SpawnLocation.png` | SpawnLocation.Decal | The spawn symbol, shipped inside Studio | Roblox | Original spawn decal |
| `rbxassetid://6444884337` | Sky, four sides | Sky side image | Roblox | Original sky side |
| `rbxassetid://6444884785` | Sky, down | Sky bottom image | Roblox | Original sky bottom |
| `rbxassetid://6412503613` | Sky, up | Sky top image | Roblox | Original sky top |
| `rbxassetid://6196665106` | Sky, sun | Sun texture | Roblox | Original sun texture |
| `rbxassetid://6444320592` | Sky, moon | Moon texture | Roblox | Original moon texture |
| `rbxasset://fonts/families/BuilderSans.json` and its `.otf` faces (weights 500 and 700) | Chat configuration | Font, shipped inside Studio | Roblox | None in version 1: chat is out of scope |
| Asset 332039975 | Sky.SourceAssetId | Where the Sky instance was inserted from | Roblox | None: a record, not content |

The asset ids are treated as Roblox-owned because they ship in Roblox's own template. None is downloaded or copied.

Two things the file relies on without naming them:

| Implicit content | Used by | Replacement |
|---|---|---|
| The Plastic material's look | Baseplate and SpawnLocation | Our own plastic, with a fine grain worked out in the shader and fitted to how Studio shows it |
| The stars | Sky.StarCount | Generated by our renderer |

## What the file does not contain

The file is a static scene. Everything that makes it playable is added by Roblox at run time. Each item needs a PlaceWright stand-in or a decision to leave it out.

| Added at run time | Version 1 stand-in |
|---|---|
| The player's character: an R15 rig built from the player's avatar | The original default rig, the same for every player |
| The Humanoid: walking, jumping, health, states | The character controller in the engine, with the StarterPlayer values above |
| Control scripts (the default player module, because CreateDefaultPlayerModule is true) | Our default control script in Luau: keyboard and mouse only |
| Camera scripts (same module): follow camera, zoom, occlusion, mouse lock | Our default camera script in Luau: follow, zoom between 0.5 and 128, turn with the mouse |
| The Animate script and the default animations | Our default animation script in Luau with original walk, jump, fall and idle animations |
| Spawning at the SpawnLocation; respawn after 3 seconds; death below Y = -500 | Server-side spawn and respawn logic in the engine |
| The Health script (slow regeneration) | None: nothing on the Baseplate causes damage |
| Character sounds (footsteps, jump, landing) | None |
| The spawn forcefield | None: Duration is 0 |
| Core GUI: menu, chat window, player list, health bar, backpack, emotes | None. The GUI system is rung 4 of the ladder |
| Default chat channels and commands | None |
| Name and health labels over other players | None |
| The loading screen | None |
| Sun, moon and star rendering; sky lighting of the scene | The renderer, from the Sky and Lighting properties |
| Touch and gamepad controls | None: version 1 clients are Windows and browser, keyboard and mouse |

## Version 1 requirements

### Classes to load, hold and replicate

Workspace, Camera, Part, Texture, Decal, SpawnLocation, Terrain (as an empty placeholder), Lighting, Sky, Atmosphere, BloomEffect, SunRaysEffect, DepthOfFieldEffect, Players, StarterPlayer, StarterPlayerScripts, StarterCharacterScripts, ReplicatedFirst, ReplicatedStorage, ServerScriptService, ServerStorage, StarterGui, StarterPack, Teams.

Every other class in the file must load without error and can be held as an inert instance.

### Classes the runtime adds

Player, Model (the character), Humanoid, the rig's parts and joints, the animation classes, and the script classes for our default scripts. The rig is Parts joined by Motor6Ds (**Proposed**; see the [asset brief](asset-brief.md#parts-and-joints)), and the animation classes are Animator, Animation and AnimationTrack.

### Rendering

- Block parts with size, position, colour, and our own Plastic material.
- A tiled texture on one face, with tint and transparency.
- A decal on one face.
- A six-sided skybox, a sun and moon placed from ClockTime and GeographicLatitude, and stars.
- One sun light with soft shadows; ambient light; Brightness 3.
- Atmosphere haze, bloom and sun rays, as best effort. DepthOfField is disabled and needs no work.

### Physics and character

- Gravity 196.2; anchored block colliders; one collision group.
- Walk speed 16, jump height 7.2, slope limit 89 degrees.
- Spawn on the SpawnLocation's top face; respawn 3 seconds after death; death below Y = -500.

### Asset track

Seven original images: grid texture, spawn decal, sky side, sky top, sky bottom, sun, moon. Plus the default rig and the walk, jump, fall and idle animations.

## Settled points

1. **The stray PluginToolbar stays in the file.** The loader skips `PluginToolbar` instances, as it must for any developer's file saved with plugins installed.
2. **Streaming is read, not acted on.** Version 1 loads `StreamingEnabled` and its settings and replicates the whole place to every client.
3. **Lighting.** Sky, sun, shadows and ambient light are required. Atmosphere, bloom and sun rays are best effort.
4. **The rig and its walk, jump, fall and idle animations are made in this repo,** as original work written as data.
