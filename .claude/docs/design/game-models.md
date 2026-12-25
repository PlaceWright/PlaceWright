# Models of a game's own

Part of the [headless core design](../core-design.md): a model by its asset id, from the file the developer supplies to a copy in a game server's tree. **Proposed:** all of it.

## From file to pack

A model file, `.rbxm` or `.rbxmx`, is an asset like any other in [the assets folder](../packager.md#the-files). `placewright_place::ModelFile` reads one into a tree of its own, everything the file has at its top in one folder (`holder`), and the packager then:

1. makes its unions into meshes, which go in the pack beside it;
2. compiles its scripts to bytecode, as [a place's](../packager.md#baking) are; one that does not compile stops the build;
3. writes its tree with `ModelFile::write`, in the frames a baked place is made of, under `placewright://models/<id>` (`placewright_pack::ids::model`), kind `model`.

Only a pack for a server holds the kind, since only a server loads a model; what a client sees of one reaches it by replication. The images, sounds, meshes, animations and other models that a model's properties and scripts name are assets of the project too, so they are listed, downloaded and packed.

A model file is more than a model to what names its id:

| Named as | In the pack |
|---|---|
| A model, or by nothing that tells | The model |
| An animation | [The animation](rig-and-animation.md#a-games-own-animations) in it, under `placewright://assets/<id>`; or, where it holds an `Animation` and no animation itself, the one that names |
| An image, or clothing in a `HumanoidDescription` | The image its `Decal`, `Shirt`, `Pants` or `ShirtGraphic` shows, by an alias: a decal's id is a model's, and its image has another |
| The parts of a union | Nothing: the union's mesh is made of it |

A player or server on a bare place does the same, but for compiling, with each file in the `assets` folder beside it.

## Bringing one to a tree

`placewright_simulation::models` is the way out, for a host that runs a game server. It never waits: a model asked for comes at a later `poll`.

| Call | Does |
|---|---|
| `ModelFeed::new(loader)` | A feed over a [loader](../packs.md#the-loader) of the server's side of the game's pack. `ModelFeed::default()` has no pack, and fails each request |
| `request(id)` | Asks for a model, once however often it is called before it comes |
| `poll(&classes, now)` | Each model asked for that has come since the last call, as `(id, Result<Rc<GameModel>, String>)`. An error is in words for a script: `the asset 9 is not among the game's own models` |
| `get(id)`, `is_waiting()` | One that has come before; whether any is still to come |
| `GameModel::copy_as_model(tree, name)` | A new `Model` with no parent and copies of all the file holds in it, which is what `InsertService:LoadAsset` returns |
| `GameModel::copy_into(tree)` | Copies of what is at the file's top, each with no parent |
| `GameModel::tree()`, `top()` | The model as read, to look at first |

A model that came is kept, so it is read once.

## In a running game

Every host that runs a game server holds a `ModelFeed` and calls `ModelFeed::run(&runtime, now)` each step: the hosted server, the single-player player, the player's in-process server, and the `run` command on a bare place. It hands the runtime what has come and takes what scripts have asked for (`assets/models.rs` in `placewright-script`).

| Asked by | Gets |
|---|---|
| `InsertService:LoadAsset`, `LoadAssetVersion`, `AssetService:LoadAssetAsync` | A new `Model` with a copy of all the asset holds, or an error in the feed's words. On a client an error: a client sees what is replicated |
| `require` of an asset id | What the `ModuleScript` named `MainModule` at the top of the model returns; it runs once |
| `ApplyDescription`, `LoadCharacterWithHumanoidDescription`, `CreateHumanoidModelFromDescription`, `GetCharacterAppearanceAsync` and a spawn | The models a [description](appearance.md#descriptions) names; each waits for them all |

A runtime whose host has no feed fails each request at once. The packager takes the ids given to `LoadAsset` and `require` and those a description holds, so what they ask for is in the pack. The number given to `LoadAssetVersion` is a version's and not an asset's, so it is not taken for one: such a model is [added by hand](../packager.md#ids-added-by-hand).

## What a pack says of assets

What Roblox's platform would tell of an asset, a bundle, an outfit or a user is one list of JSON, `placewright://game/details` of kind `details`, in the packs of both sides. `placewright_native::details` makes it from [the assets folder](../packager.md#what-is-known-of-an-asset), for the packager and for a bare place, and `placewright_simulation::details::DetailFeed` gives it to a runtime once.

| Part | Answers |
|---|---|
| `Assets` | `GetProductInfo`, `GetCreatorAssetID`, `GetAudioMetadataAsync`, and the names in `GetCharacterAppearanceInfoAsync` |
| `Bundles` | `GetBundleDetailsAsync`, `GetAssetIdsForPackage` |
| `Places` | `GetGamePlacesAsync` |
| `Outfits`, `Users`, `Everyone` | `GetHumanoidDescriptionFromOutfitId`, `GetHumanoidDescriptionFromUserId`, and what [a player looks like](appearance.md#a-players-own-look) |
| `Choice` | What players may choose |
