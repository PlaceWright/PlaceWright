# Project folders

Part of the [headless core design](../core-design.md): reading and writing a place or a model that is a folder in Rojo's format. What the folders are for, and what is still to be built on this, is in [the editor and project folders](../editor.md).

`placewright-project` reads a folder into the tree the [place loader](place-loading.md) makes from a file. It is our own reader, made from [Rojo's documentation](https://rojo.space/docs/v7/sync-details/), its change log and what Rojo 7.7.0 is seen to build; its source was not read. It also writes: [a whole tree](#writing-a-tree-as-a-folder) as a new folder, which `placewright-cli import` does, [a change](#writing-a-change-back) back to the file it came from, and [a project as one place file](#writing-a-project-as-a-place-file), which `placewright-cli export` does. Three versions of one of its files are [joined](joining-files.md) after a git merge.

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

Every program of ours that takes a place opens it by this crate, so a folder works wherever a place file does: `check`, `build`, `run`, `tree` and `test`, the player, the server, which `cargo web` starts, the wizard and the editor.

| Function | Gives |
|---|---|
| `open_over(path, world, classes)` | The same, of a project laid over the place file `world`: see [A world in a place file](#a-world-in-a-place-file) |
| `open(path, classes)` | `Opened`: the tree, what kind of file it was in, where each instance came from, the warnings, and the `placeId` a project states. `path` is a place file, a `.project.json`, or a folder with a default one |
| `alone(path)` | For a place played with no pack, what its game has for it: what the place is called, its `world`, the assets folder, and the `placewright.toml`. `Alone::open` opens the place |
| `name_of(path)` | What a place is called: its file's name, or its folder's for a default project, which are all called alike |

- **The game of a place played alone** is that of the nearest `placewright.toml`, beside the place or in a folder above, that lists it. A place in `places/lobby/` so has the game's `assets/`. One that none lists has what is beside it. A `placewright.toml` that is not TOML is warned of.
- **The engine does not know of folders.** `placewright-native` is given an opened tree and the paths (`loose::Around`), and no engine crate depends on this one: `crates/dev/tests/folders_guard.rs` holds that.

## A world in a place file

With `world` beside `file` in `[[places]]`, the project is laid over that place file, as Rojo syncs a project into a place that is open in Studio. `src/over.rs` joins the two files' own instances into one project before they are converted. So a reference may lead from either to the other, one to what is removed is none, and `export` writes the same place that is opened.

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

## The source map

`sourcemap(opened, alone, folder, everything)` writes which file each instance came from, in the form of `rojo sourcemap`: a tree of `name`, `className`, `filePaths` and `children`, with the paths from `folder`. Without `everything` it has only scripts and what they are in. [`placewright-cli sourcemap`](vscode.md#the-source-map) is its command.

- **An instance's paths** are the files that are it: its text before its meta file. A folder is no path, nor is a model file for what is inside it, nor the place file of a `world`.
- **The maps Rojo 7.7.0 makes of the samples** are kept beside them, and ours are the same but where Rojo's map is not of the place that Rojo builds: it gives a name that a meta file changes as it was, names an init file that is not used, and has what `globIgnorePaths` leaves out. `tests/all/sourcemap.rs` lists these.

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

## Writing a tree as a folder

```rust
let dom = placewright_place::read_dom(&bytes)?;
let folder = Folder::of_place(dom, &classes, &Options { name, group_loose_parts: false });
folder.changes(to);                 // the files that would be made or changed
folder.write(to, false)?;           // refused if `to` has anything in it, unless true
folder.notes; folder.loose_parts;   // what to tell the person
```

It starts from the file's own instances and not from our tree, so what the loader drops and Studio needs is kept. The layout is guided by what Rojo's `syncback` is seen to write, and differs where it puts a model in a binary file that we can put in text.

```text
default.project.json      a node for each service, with its properties
src/                      ReplicatedFirst, ReplicatedStorage, ServerScriptService, ServerStorage,
                          StarterGui, StarterPack, StarterPlayer, StarterPlayerScripts and
                          StarterCharacterScripts
world/                    every other service with something in it, and Terrain.rbxm
```

| Instance | Is written as |
|---|---|
| A script | `.server.luau`, `.client.luau`, `.plugin.luau` or `.luau`, with a `.meta.json` for what its name cannot say. A run context other than `Legacy` and `Plugin` is in the meta file |
| One with a script somewhere under it | A folder, with `init.meta.json` or an init script |
| A `Folder` | A folder, unless it is empty, two in it have one name, or more than 200 are in it: then one file |
| `Terrain`, and what has a union in it | `.rbxm` |
| What JSON cannot say, such as a number that is not one, or a model deeper than 100 | `.rbxm`. Scripts in it stay there, with a note |
| Any other, with all that is in it | `.model.json` |

- **The same tree always gives the same bytes.** Fields are in the order name, class, id, properties, attributes, children; properties and attributes by name. A value of up to 100 characters, and any list of numbers, is on one line, so moving a part changes one line.
- **Every value is read back as it is written**, by the reader, and one that would not be the same goes in a `.rbxm`. Numbers are the shortest that read back the same. A shared string is text in base64, which Rojo reads.
- **A default is left out** where it is the default both in the reflection database and in our class data.
- **Types are stated where Rojo needs them.** Rojo stops at a property its own database does not have, unless the value states its type. `writer/newer.txt` lists the saved properties and enum items that ours has and Rojo 7.7.0's has not: found by building a model with each. One that is missing from the list is only written more shortly than that Rojo can read.
- **References** are by id, except within one `.rbxm`, where they are as they were. A reference to the instance at the top of a `.rbxm` is by id too, since Rojo loses it otherwise. The id is the one the instance has from an earlier project, or the `UniqueId` Studio saved, or else a hash of its path.
- **Files are replaced whole:** written beside under an ending no reader knows, then renamed over.

### Names

An instance whose name cannot be a file's, or that an instance before it has, gets another file name. Its real one is the `name` of a small project file:

| | |
|---|---|
| With nothing in it, and no script | `Coin~2.project.json`, which has the whole instance |
| Any other | The folder `Coin~2`, with a `default.project.json` that gives the name and leads by `$path` to the file or folder beside it |

- **Why a project file.** It is the one place Rojo takes a name from for every kind of file, both for a `.rbxl` and for a `.rbxlx`. `properties.Name` in a model or meta file works only for a `.rbxlx`: in a `.rbxl` the instance is called after its file. A `name` at the top of a model file is ignored.
- **Numbers** go by the instances' order, with as many digits for all of one name, so that those of one name stay in order and `FindFirstChild` finds the same one.
- **Names count as the same** if they differ only in case.
- **Changed to `_`** are the characters Windows does not allow, and a dot or space at the end. `_` is put before a name that is empty, begins with a dot, is a device on Windows (`CON`, `COM1.part`), or means something to Rojo (`init`, `default`), and after one such as `Main.server` that a module's file would be misread by. Names are cut at 80 characters.
- **A service** is called in the project file what it is called in the place. Studio saves no name for some, and those are called after their class.

### What a round trip changes

Every fixture place is the same tree when it is imported and read again, and so is the place Rojo builds from the folder. Compared are every instance with its class, name and parent, every property, and every reference, to the same instance. What is not the same, and not compared:

- **Order** among the children of a service or of a folder on disk: it is by file name. Children of one name keep theirs, and in a model's file all do.
- **The attributes** `Rojo_Id` and `Rojo_Target_...`, which are added.
- **Names of services** that the place did not save.
- **Line ends** in scripts, which become `\n`.
- **A reference that is stated to be none**, which is not stated.
- **The sign of a zero** in a rotation by right angles in a `.rbxm`, which has no room for it.

`UniqueId` and `HistoryId` are left out. So is what is at the top of a place and is no service, such as `PluginToolbar`, with a note. The reader of `.rbxlx` files passes over values of the type `AssetContentMap`, which is `Terrain.VoxelGridAssetContentMap`; the loader does too.

## Writing a change back

```rust
let mut changes = Changes::new(&classes);
changes.set(&loaded.sources[&id], "Part", "Anchored", &true.into())?;
changes.refer(&source, "Model", "PrimaryPart", Some((&other, "an-id-if-it-has-none")))?;
changes.rename(&source, "Lighthouse")?;
changes.files();      // what would be written
changes.write()?;     // an error, and nothing written, if a file was changed meanwhile
```

Changes are made in the files' text in memory, one on top of another, and a `Source` stays good through all of them.

- **Where it goes.** To the file that states the property. Where none does: to the project file, for a service or a node that has its class from there; to the instance's model or meta file; or to a new meta file beside a script or in a folder.
- **Only what must change does.** The rest of the text stays, letter for letter: fields nobody knows, their order, comments, tabs, `\r\n`, and a list with a line for each number. A new field goes where `import` would put it. A value that is the same already changes nothing.
- **A property set to its default is taken out**, with `properties` and a meta file if nothing is left in them.
- **A `.rbxm` is written anew.**
- **Refused, with the reason:** a `.jsonc` file, a model in XML, the text of a module made from JSON, TOML or CSV, and, from `Changes` alone, the name of an instance that is called after its file.

## Saving a place

```rust
let mut files = Files::new(path, &mut opened)?;         // none for a place file by itself
let plan = files.plan(&model, &Changed { properties, parents });
plan.problems;                                          // what cannot be saved; the rest is
files.write(&plan)?;                                    // or files.keep(&plan, place, file), for `Recovered`
```

What is to be in the files is worked out from what was in them when the place was opened and from what is different in the place since, and never from an earlier save. So changes that are taken back leave each file as it was, letter for letter, and each `Source` stays good for as long as the place is open.

- **An instance in its place** has its properties and references changed where they are stated, as above.
- **One that is renamed, or moved to another folder,** takes its files along with all that is in them, those of other tools too. Where its name cannot be a file's or is taken there, it is written anew.
- **Any other that is new where it is** is taken out of the files it was in and written as `import` would write it: as a file in its parent's folder, or at the end of the children in a `.model.json` or `.rbxm`. A node of a project file is given a folder, and a service with no node is given one.
- **One that is deleted** takes all that is in its folder along, what is not in the tree too, unless the folder is a git repository. What another place of the tree has by the same file stays, and that is told.
- **A file or folder that a project file names** keeps its name and place: what is renamed or moved there is written anew.
- **What cannot have children becomes what can:** a script with something in it becomes a folder, and a `.model.json` that gets a script does too.
- **An empty folder** that is an instance gets an `init.meta.json`, since git keeps no empty folder.
- **Refused, with the reason:** what is in a file or folder that two places of the tree have, where a change in one is made in the other; a folder for a node whose project file is in a folder of the tree; and what `Changes` refuses. What is refused stays in its files as it was.
- **Files that differ in their ending alone** share one meta file. One of them that needs something in it is written anew under another name.
- **A name that one of the project's own `syncRules` matches** is not looked for: a file or folder that gets one is read as the rule says.
- The order of a folder's children is that of their files' names, so one that was changed by hand is not kept.

Files are written only where they differ from what is there, and none is if something else changed one of them since.

## Writing a project as a place file

```rust
let mut project = placewright_project::alone(path).read(&classes)?;   // over its world; `read(path)` is without
project.write_place(&classes, file)?;   // .rbxl or .rbxlx, by the file's ending; or place_file for the bytes
project.warnings;                       // those of reading, and what the file has no room for
```

It writes the project's own instances and not our tree, as `import` starts from the place's own. A model is refused. The attributes `Rojo_Id` and `Rojo_Target_...` stay, so a place that is exported and imported again keeps its ids.

`placewright-cli export <placewright.toml | .project.json> [--place <id>] [--user <id> | --group <id>] <file>` takes a game's start place unless told another. It writes over what is there, but not over the place file that the place takes its world from. A place with a `world` is written with it: [the two are laid together](#a-world-in-a-place-file) before the tree is made, so what is written is what is opened. From a `placewright.toml`, the paths of the game's own assets become [the ids they have on Roblox](asset-uploads.md#the-ids-in-place-of-the-paths).

- **A property that files do not hold** is written as the one of the same value that they do, with the value the loader gives that: a part's `Position` as its `CFrame`, `Enabled` as `Disabled`, `AssemblyLinearVelocity` as `Velocity`. `src/views.rs` does it, and lays a project over a world by the same rule. Rojo writes the `Position` as it is in a `.rbxlx`, and loses it in a `.rbxl`.
- **With no such other**, as `CurrentCamera` of a `ViewportFrame`, a `.rbxlx` has it as it is, and a `.rbxl` has not, with a warning. The loader tells a part's `CollisionFidelity` by its shape, so that is warned of only where it cannot.
- **A number stated as another type** than the property's is made one of the right type.
- **Any other value of a wrong type** is an error in a `.rbxl`, which has one type for a property, and names the instance. The gate in `12-sound` has such a one, a number for the `NumberRange` `Threshold`, so that place exports as `.rbxlx` alone.
- **In a `.rbxl` all instances of a class have a property that one has.** One the reflection database does not know is zero or empty in the others, as it is when Rojo builds it.

Every fixture place imported and exported, and every sample exported, loads as the tree read from its folder, in order and in both formats, but for what is said here, a reference stated to be none and the sign of a zero. So does a project laid over each of them. That it opens in Studio is [to verify](to-verify.md).

## A game's folder

`placewright_project::game` is for a program that works on [whole projects](../editor.md#opening-a-project), those with a `placewright.toml`, as the editor does.

| Function | Does |
|---|---|
| `look_at(path)` | Tells what a path is of: a `Game` and the place to begin with, a `PlaceFile`, a Rojo project that is `Unlisted` in the game above it, a `Project` of no game, or a `Folder` with none of these |
| `ways(project)` | How a game can be made round a Rojo project, the best first: `Above`, `Moved` into `places/`, or `Beside`. `Way::moves` lists what would be moved, and `Way::make` does it |
| `add(game, project)` | Lists a Rojo project as one more place. Places without an id are given one, as a game of several needs them |
| `import(place, assets, to)`, `begin(to)` | A game in an empty folder, of a place file or of ground and a `SpawnLocation` |
| `bring_in(game, place)` | Writes a place file of the game as a folder in `places/`, and lists that |

- A repository is told by `.git`, a folder or a file, and git is not run. At the top of one only `Beside` is offered: what moves there has to be told to git.
- A move goes through `.placewright-moving` in the same folder, by renaming. If one rename fails, those before it are taken back.
- What fails leaves nothing behind, and a place file is only ever read.

## The samples

`fixtures/projects/` has a folder for each sample, all of our own making, and beside it the place Rojo built from it. The test wants the same tree from both: every instance in order, every property, and every reference to the same instance. After changing a sample, or for a new version of Rojo:

```bash
rojo build fixtures/projects/files -o fixtures/projects/files.rbxlx
```

`two-places` is no sample of the format but a whole game, with a `placewright.toml`, two places and code they share. Tests build every output from it, and a player teleports from one place to the other and back. `stories` is none either: it is the game that the tests of [interface stories](tests-and-stories.md#interface-stories) show.

`code-only` is a game too, whose world is the Baseplate's place file: the tree of the place file, its code added and one property changed.

The sample `nested` is built from `nested/places/main`. None has a binary model, since the repo holds none: a test writes one from the XML.
