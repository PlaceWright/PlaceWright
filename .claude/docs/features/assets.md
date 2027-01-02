# Images, textures and other assets

The detail of the Images and textures and the Asset download rows of the [feature list](index.md). How it is built is in [the packager](../packager.md#the-games-own-assets), [packs](../packs.md) and [the renderer](../design/rendering.md).

Each line is Built, Partial or Not built, as in the feature list.

## Types of image

| Type | Status | Note |
|---|---|---|
| PNG, JPEG | Built | Packed as they are |
| BMP, TGA | Built | Packed as a PNG. With PNG and JPEG, the types Roblox takes uploads of |
| GIF, WebP | Built | Packed as a PNG. Of one that moves, the first picture |
| KTX, DDS | Not built | Packed for one kind of graphics card. Uploads take neither; the image it was made from is to be given |

An image has at most 8192 pixels a side; uploads take less than 8000.

## Where an image is drawn

| Use | Status |
|---|---|
| `Decal`, `Texture` | Built |
| `Sky`: its six faces, sun and moon | Built |
| `ImageLabel`, `ImageButton` and its other states, `ScrollingFrame`'s bars, `UIStroke` and every other image of the interface | Built |
| `ParticleEmitter`, `Beam`, `Trail` | Built |
| `MeshPart.TextureID`, `SpecialMesh.TextureId`, every map of a `SurfaceAppearance` | Built |
| `Shirt`, `Pants`, `ShirtGraphic`, faces | Built |
| `MaterialVariant` | Partial: terrain draws the colour image; see [parts](parts.md) |
| `EditableImage` | Built: see [parts](parts.md#editableimage) |

## Ways to name an asset

| Reference | Status | Note |
|---|---|---|
| `rbxassetid://123` | Built | |
| `http://www.roblox.com/asset/?id=123` and any `asset` address on a `roblox.com` host | Built | The same asset as `rbxassetid://123`. A version in it is not read: the newest is fetched |
| `rbxassetid` of a decal, a shirt, trousers or a T-shirt | Built | The image that asset names is shown |
| `rbxasset://` | Built | Our original where there is one: the default sky, the spawn mark, the default face, the death sound, the fonts, `Fire`, `Smoke` and `Sparkles`, and those of [the defaults library](../packager.md#the-defaults-library): the character's and the older sounds, particles, pointers, icons, controller buttons, keys and panels. The project's file goes before any of them. Sheets of several pictures have no original |
| `asset://images/door.png` | Built | The project's own file, [by its path](../design/project-assets.md). Ours and not Roblox's: nothing there knows it |
| `rbxgameasset://Images/Name` | Built | The project's file |
| `rbxthumb://type=Asset` | Built | The asset's own image, or the project's file |
| `rbxthumb://type=GameIcon` | Built | The game's icon, or the project's file |
| `rbxthumb://` of an avatar, a bust, a head shot, an outfit or a look | Built | Our own figure for every person, or the project's file. No player's own avatar is fetched |
| `rbxthumb://` of a badge, a bundle, a font, a pass, a game or a group | Built | The project's file |
| `rbxhttp://`, `rbxtemp://` | Not built | Addresses within Roblox's own site and Studio |
| A number in a property: a `HumanoidDescription`, its accessories, body parts, make-up and emotes, a `CharacterMesh` | Built | The assets are found, downloaded and packed |

What a property holds for Studio alone is passed over: `TexturePack`, a package's link, a script's `LinkedSource`.

## Types of asset

| Asset | Status | Note |
|---|---|---|
| Image | Built | See above |
| Audio: WAV, Ogg Vorbis, MP3 | Built | Packed as they are |
| Audio: FLAC | Built | Packed as a WAV of the same samples |
| Mesh | Built | [Which versions](../design/meshes.md#reading-a-mesh-file) |
| Animation, animation graph | Built | With the animations a graph plays |
| Parts of a union | Built | The union's mesh is made from them |
| Font file, font family | Built | TrueType and OpenType. A family is JSON that lists its faces, each an asset |
| Model, package, accessory, body part, module | Built | In a server's pack with everything it names. Scripts and descriptions take it [by its id](#by-id-in-a-running-game) |
| Decal, clothing | Built | As the image it names |
| `TexturePack` | Not needed | It lists the images of a `SurfaceAppearance`, which the place names one by one |
| Video: WebM of VP8 and Vorbis | Built | Packed as it is, for clients. **Proposed:** [the format](../design/video.md#the-file) |
| Video: MP4, MOV, WebM of VP9 or AV1, and other containers | Built | [Converted](../design/video.md#converting) when the game is built, by the developer's own `ffmpeg`. Without it the video is left out and the report says what to do |
| FBX, glTF | Not needed | What a mesh or a model was imported from. An asset's id stands for what the import made |

## Finding them

| Where | Status |
|---|---|
| Properties, attributes, value objects | Built |
| Scripts: whole references, ids joined to a prefix, numbers given to a call or a property that takes an asset | Built |
| Scripts: `AddEmote`, `SetEmotes`, `GetObjects`, `GetKeyframeSequenceById` and the other calls that load an animation | Built |
| Models in the assets folder, their scripts among them | Built |
| Faces of a font family | Built |
| Ids that only running tells | By hand: reported with the line and why |
| Ids in the avatar settings of the game's page | Not built: no place file holds them. What everyone wears and what players may choose are in the project file, under [`avatar`](../packager.md#the-project-file) |

## By id in a running game

How it is built is in [models of a game's own](../design/game-models.md). All of it is answered from the game's pack; nothing is fetched.

| Member | Status | Note |
|---|---|---|
| `InsertService:LoadAsset`, `LoadAssetVersion` | Built | On the server. A new `Model` with a copy of all the asset holds, its scripts running once it is in the tree. A pack holds one version of an asset, so a version goes by the asset's own id |
| `AssetService:LoadAssetAsync` | Built | The same, with `Sandboxed` set, which is [only kept](../design/known-gaps.md) |
| `InsertService:Insert`, `GetLatestAssetVersionAsync`, `ApproveAssetId`, `ApproveAssetVersionId` | Built | The last two do nothing, as documented |
| `InsertService:GetFreeModels`, `GetFreeDecals`, `GetBaseSets`, `GetUserSets`, `GetCollection` and their kin | Platform | Find nothing |
| `require` of an asset id | Built | The asset's `MainModule`, once for each side that runs it, on the server |
| Accessories, clothing, limbs, make-up and emotes a `HumanoidDescription` names | Built | The call that dresses waits for them |
| Meshes, images, sounds, animations, fonts and videos by id | Built | Wherever a property or a call takes one: `AssetService:CreateMeshPartAsync`, `CreateEditableMeshAsync`, `CreateEditableImageAsync`, `KeyframeSequenceProvider` and the rest |
| `MarketplaceService:GetProductInfo` and its `Async` form, `GetCreatorAssetID` | Built | Of the game's own assets and bundles. The name and type come from the file and `details/<id>.json` [may say more](../packager.md#what-is-known-of-an-asset). A product and a pass come from [the list of what the game sells](../design/purchases.md#what-is-sold) |
| `AssetService:GetBundleDetailsAsync`, `GetAssetIdsForPackage` | Built | From `bundles/<id>.json` |
| `AssetService:GetGamePlacesAsync` | Built | The project's places |
| `AssetService:GetAudioMetadataAsync` | Built | Of the game's own sounds |
| `AssetService:SearchAudioAsync` | Platform | Finds nothing |
| `AssetService:CreatePlaceAsync`, `SavePlaceAsync`, `PromptImportAnimationClipFromVideoAsync` | Platform | Raise an error: there is nowhere to keep one |

## Downloading them

| Feature | Status | Note |
|---|---|---|
| Download by id with the developer's key | Built | Over the documented Open Cloud endpoint, tested against a stand-in for it. It has not been run against the real service |
| What a downloaded file names in its turn | Built | Until nothing is missing |
| Several keys, a cache for all projects, waiting when told to | Built | [Downloading assets](../packager.md#downloading-assets) |
| Files by hand, for an id or for a reference with none | Built | |
| Files with no id downloaded | Not built | No endpoint gives one by its name or its thumbnail |
