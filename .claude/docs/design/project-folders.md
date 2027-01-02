# Project folders

Part of the [headless core design](../core-design.md): reading a place or a model that is a folder in Rojo's format. What the folders are for, and what is still to be built on this, is in [the editor and project folders](../editor.md).

`placewright-project` reads a folder into the tree the [place loader](place-loading.md) makes from a file. It is our own reader, made from [Rojo's documentation](https://rojo.space/docs/v7/sync-details/), its change log and what Rojo 7.7.0 is seen to build; its source was not read. Nothing here writes a folder.

## The interface

```rust
let project = placewright_project::read(path)?;   // a .project.json, or a folder with a default one
let loaded = project.into_place(&classes)?;       // or into_model
loaded.model                                      // the DataModel
loaded.sources[&id].of("Size")                    // Some(Origin { file, place })
```

- **`Project`** holds the instances as the files state them (`dom`), before they are converted. `is_place` tells a place from a model.
- **`Loaded`** holds the tree, a `Source` for every instance, the warnings, and `files`: every file and folder that was read, and each optional path that was not there. It is what there is to watch.
- **`Problem`** is an error or a warning: the file, the line where it can be told, what is wrong, and what to do. The first error ends the reading.
- **The conversion is the loader's own.** `placewright_place::load_dom` takes a `WeakDom` in place of a file's bytes. What an XML place file gives back otherwise than it was put in is made so first: a part's colour is in bytes, text in attributes is bytes, and terrain has a colour for every material.

## Opening a place

Every program of ours that takes a place opens it by this crate, so a folder works wherever a place file does: `check`, `build`, `run` and `tree`, the player, the server, which `cargo web` starts, the wizard and the editor.

| Function | Gives |
|---|---|
| `open_over(path, world, classes)` | The same, of a project laid over the place file `world`: see [A world in a place file](#a-world-in-a-place-file) |
| `open(path, classes)` | `Opened`: the tree, what kind of file it was in, where each instance came from, the warnings, and the `placeId` a project states. `path` is a place file, a `.project.json`, or a folder with a default one |
| `alone(path)` | For a place played with no pack, what its game has for it: what the place is called, its `world`, the assets folder, and the `placewright.toml`. `Alone::open` opens the place |
| `name_of(path)` | What a place is called: its file's name, or its folder's for a default project, which are all called alike |

- **The game of a place played alone** is that of the nearest `placewright.toml`, beside the place or in a folder above, that lists it. A place in `places/lobby/` so has the game's `assets/`. One that none lists has what is beside it. A `placewright.toml` that is not TOML is warned of.
- **The engine does not know of folders.** `placewright-native` is given an opened tree and the paths (`loose::Around`), and no engine crate depends on this one: `crates/dev/tests/folders_guard.rs` holds that.

## A world in a place file

With `world` beside `file` in `[[places]]`, the project is laid over that place file, as Rojo syncs a project into a place that is open in Studio. `src/over.rs` does it on the two trees before they are converted, so that a reference to what is removed is none.

- **What is one instance.** A service, by its class. Below services, a child of the same name and class under a parent that is itself one; of several alike, the first is the first of theirs, and so on. One of the same name and another class is another instance.
- **What both have** is the place file's, where it stands among its siblings, with each property the project states set over it. `Attributes` and `Tags` are stated whole, so those the project does not name are gone. `Position` leaves the rotation as it is. What only the project has comes after the place file's.
- **What only the place file has** is kept where the instance it is in says `$ignoreUnknownInstances` true, and removed where it says false. Where nothing says it, it is kept only under a node with no `$path`. This is what Rojo 7.7.0 is seen to tell its plugin: a node with a `$path`, and all that is in the folder, script or model there, is false; the root and every node without one is true; `init.meta.json` may state it; and a `$path` to another project takes that one's root's answer.
- **A service and the terrain are never removed**, since Studio lets nobody remove them.
- **A warning** names what is removed under a node of a project file that only has a `$path` and states nothing, since that may take away a world by mistake.
- **`Source`** has the place file as the first origin of each instance that is in it, and the project's after. `Source::keeps` is the answer on what is not known.

Rojo's documentation says nothing of how an instance is matched, and its plugin has not been watched. **To compare it with Studio**, once, with Rojo 7.7.0 and its Studio plugin:

1. Copy `fixtures/places/01-baseplate/Baseplate.rbxlx` out of the repo and open the copy in Studio.
2. In `fixtures/projects/code-only`, run `rojo serve`. In Studio, press Connect in Rojo's plugin and accept the changes.
3. Save the place as `synced.rbxlx`, outside the repo, and disconnect.
4. Run `placewright-cli tree synced.rbxlx --properties > studio.txt` and `placewright-cli tree fixtures/projects/code-only --properties > ours.txt`, and compare the two. Differences that come from Studio having saved the place again show when the untouched copy is saved and compared with the fixture in the same way.
5. For the rules of matching, do it again with a place and a project that have: two folders of one name in both; a `Folder` in the place where the project has a `Model` of that name; something extra in a folder that a `$path` leads to, and in one that a node with no `$path` names; a service renamed in the place; and a part with attributes of its own to which the project gives another.

## Where an instance came from

`Source::origins` lists all that made an instance, each laid over the ones before: for example its folder, the `init.luau` in it, its `init.meta.json`, and the project file's node. `Source::of(property)` gives the one that states a property, by its name for scripts; `Name` and `ClassName` too. Nothing states a class that was inferred from a service's name.

| `Place` | Is |
|---|---|
| `File` | All of the file: a script's text, or a folder |
| `FileName` | The name of the file or folder, or its ending, which says a script's class and `RunContext` |
| `Json(steps)` | A value in a JSON file, by fields and item numbers |
| `JsonName(steps)` | The name of a field, which is an instance's name in a project file |
| `Model(way)` | An instance in a `.rbxm` or `.rbxmx`, or in the place file of a `world`, by child numbers from the top. Its properties are not told apart |

- A reference leads to the attribute that states it.
- `folder` is the folder whose files are the instance's children, and `keeps_unknown` is what its files say of `ignoreUnknownInstances`, or nothing.
- A file has one absolute path, whichever `$path` it is come to by, so that what two nodes or two places share can be told.
- There are no positions in the text, which would be wrong after the first change. A writer finds the place again by its steps.

## What a file becomes

| File | Instance |
|---|---|
| `.server.lua`, `.client.lua`, `.plugin.lua`, `.lua`, and the same with `.luau` | `Script`, `LocalScript`, `Script` with the `Plugin` run context, `ModuleScript`. With `emitLegacyScripts` false, the first two are `Script`s with the `Server` and `Client` run contexts |
| `.model.json` | What it describes. An empty one is nothing |
| `.rbxm`, `.rbxmx` | The one instance at its top, called after the file |
| `.json`, `.toml` | A `ModuleScript` that returns the data, laid out as Rojo lays it out |
| `.csv` | `LocalizationTable` |
| `.txt` | `StringValue` |
| `.project.json` | The project's tree |
| `.meta.json` | Nothing: it is laid over the file or folder beside it |
| A folder | `Folder`; what an init file in it makes; or the project in its `default.project.json`, and then nothing else in it is read |

Every JSON file may have comments and trailing commas, and may end in `.jsonc`. Endings are told by case, and any other file is passed over.

## What Rojo does that its documentation does not say

The reader does as Rojo does in each of these. The samples hold most of them.

- **Order.** A folder's children are in the order of their file names' bytes, folders among files. A node's own children follow those of its `$path`, by name and not in the file's order.
- **One name for several** is kept: `A.luau`, `A.txt` and the folder `A` are three instances, and a node's child is beside one of the same name from its `$path`, never joined with it.
- **Names.** What a tree's field is called wins over a nested project's `name`, which wins over its file's. Without a `name`, `default.project.json` is called after its folder.
- **`$className` with `$path`** is allowed only where the path gives a plain `Folder`, even if both name one class. A service's inferred class gives way to the path's. `StarterPlayerScripts`, `StarterCharacterScripts` and `Terrain` are inferred too, each in its own parent alone. A nested project's root is never inferred.
- **Nested projects** start afresh in `syncRules` and `emitLegacyScripts`, but `globIgnorePaths` add up: the inner project's patterns follow the outer's, each measured from its own folder.
- **Patterns.** `*` matches `/` too, so `*.spec.luau` is as good as `**/*.spec.luau`. The last pattern that matches decides, and `!` takes a file in again, though not one in a folder that is left out. Patterns leave out what is found in a folder: never a `$path` itself, an init file or a meta file.
- **Sync rules.** The first that matches decides. Without a `suffix` the name loses only what follows its last dot. They are not asked about folders, init files or meta files.
- **Init files.** With several in a folder one is used, and the others are nothing: the module before the server script, client script, plugin script and `init.csv`, and `.luau` before `.lua` but for the plugin's.
- **Meta files** beside a `.model.json`, `.rbxm` or `.rbxmx` are not read at all. We warn of one.
- **`attributes`** replace all those stated before, and do not add to them.
- **Ids.** An `id` is read at the top of a `.model.json` and not in its children, which need the attribute `Rojo_Id` instead. That attribute wins over an `id`, and a node's `$id` over the one in the file at its `$path`. An id that two instances have is nobody's. An id that is missing or shared leaves the reference as it was: Rojo says nothing of a missing one, and we warn of both. The attributes stay on the instances.
- **Line ends** become `\n` in scripts alone.
- **Values.** A whole number too large is the largest there is, and a fraction is cut off. `UDim`, `UDim2`, `Rect`, `NumberRange`, the sequences, `BrickColor`, `Faces`, `Axes`, `Ray`, `OptionalCFrame` and `PhysicalProperties` must state their type. `PhysicalProperties` needs `acousticAbsorption`. A `Content` is `{"Content": {"Uri": "..."}}`, and an older content id `{"ContentId": "..."}`.
- **`Name`** as a property renames an instance in meta and model files, and is ignored in a project file.

## Where we differ from Rojo

| | Rojo | We |
|---|---|---|
| Projects or folders that lead back to themselves | Overflows its stack | An error that gives the way round |
| `.yaml` and `.yml` | A `ModuleScript` | Not read, with a warning for each |
| A reference in a model file to the instance at its top | Is lost | Is kept |
| `Texture` stated over a file that has `TextureContent` | Writes both | The later file wins |
| A field a project file may not have | An error | A warning, since newer versions of Rojo add fields. One that begins with `$` in the tree is an error |
| JSON with single quotes, missing commas or hexadecimal numbers | Is read | An error |
| A project file with a byte order mark, or one without a `name` that is not the default | An error | Is read |
| `Init.lua` or `a.Meta.json` on Windows | Counts as `init.lua` and as `a.meta.json`, and is an instance as well | The same on every system: it does not count |

`\` in a path or a pattern is `/` on every system.

## The samples

`fixtures/projects/` has a folder for each sample, all of our own making, and beside it the place Rojo built from it. The test wants the same tree from both: every instance in order, every property, and every reference to the same instance. After changing a sample, or for a new version of Rojo:

```bash
rojo build fixtures/projects/files -o fixtures/projects/files.rbxlx
```

`two-places` is no sample of the format but a whole game, with a `placewright.toml`, two places and code they share. Tests build every output from it, and a player teleports from one place to the other and back.

`code-only` is a game too, whose world is the Baseplate's place file: the tree of the place file, its code added and one property changed.

The sample `nested` is built from `nested/places/main`. None has a binary model, since the repo holds none: a test writes one from the XML.
